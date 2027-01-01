//! Sheets in the desktop app: the core's drawing of a sheet (its title block, its views at their
//! scales, its schedules and notes) made at paper density once per change, and scaled as the view
//! zooms, so lettering and line weights keep to the paper. Click a view to select it, drag it (or
//! a note) to move it, double-click it to open it; the Text tool writes on the paper. Properties
//! shows the sheet's parameters when nothing is selected.

use std::sync::Arc;

use egui::{
    Color32, ColorImage, PointerButton, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, TextureHandle, TextureId, TextureOptions, Ui, vec2,
};
use openarchistudio_core::geom::P2;
use openarchistudio_core::model::{Element, Id, Model};
use openarchistudio_core::render::{Drawing, Prim, View};
use openarchistudio_core::schedule;
use openarchistudio_core::sheet::{self, DENSITY};
use serde_json::json;

use crate::browser::{BrowserDrag, DragPlace};
use crate::canvas::contours::{Board, NODE, Shows};
use crate::canvas::{Place, SNAP, STICK, click_modifiers, paint};
use crate::lang::tf;
use crate::style::pal;
use crate::{BimApp, SCHEDULES, Sheet, Status, Tool};

mod ink;
#[cfg(test)]
mod rename;

/// The sheet on screen, between frames: its drawing and the pictures in it, and a view being
/// dragged from a screen position at the initial zoom.
#[derive(Default)]
pub struct Papers {
    vectors: crate::retained::Sheet,
    drawn: Option<(Arc<Model>, Id, Arc<Drawing>)>,
    sources: Sources,
    linked: Option<Id>,
    plans: Option<Arc<sheet::PlacedPlans>>,
    worker: Option<crate::view_worker::Latest<PaperJob, PaperOutput>>,
    previous: Option<Previous>,
    reusable: bool,
    ink: Option<ink::Frame>,
    pending: Option<PaperKey>,
    error: Option<String>,
    pub(crate) orbit_of: Option<Id>,
    pictures: Vec<TextureHandle>,
    drag: Option<(Pos2, f64)>,
    /// The rebar detail on screen between frames: drawn once a change, as a sheet is.
    pub(crate) detail: Option<(Arc<Model>, Id, Arc<Drawing>)>,
}

type PaperKey = (Arc<Model>, Id);
type Plans = Option<Arc<sheet::PlacedPlans>>;
#[derive(Clone, Default, PartialEq)]
enum Sources {
    #[default]
    Disabled,
    Local(Option<std::path::PathBuf>),
}
// Produce one representation on the page worker. Preparing both the CPU
// triangles and the GPU triangles nearly doubled the wait for dense sheets.
enum Capture {
    Cpu(ink::Request),
    Card {
        pipeline: Arc<crate::retained::Pipeline>,
        look: crate::retained::Look,
        selected: Vec<Id>,
        mouse: Option<(f32, f32)>,
        reach: f32,
        reuse: Option<Box<crate::retained::Reuse>>,
    },
}

enum Prepared {
    Cpu(ink::Frame),
    Card(crate::retained::Made),
}

type PaperJob = (PaperKey, Option<Capture>, Plans, Sources);
type PaperOutput = (Arc<Model>, Id, Option<Arc<Drawing>>, Plans, Option<Prepared>, bool, bool);
fn render_paper(((m, id), request, previous, sources): PaperJob, cancel: &crate::view_worker::Cancel) -> Option<PaperOutput> {
    if cancel.cancelled() {
        return None;
    }
    let mut phase = crate::bench::phases();
    let (page, linked) = match sources {
        Sources::Local(project) if m.sheet(id).is_some() => m.drawing_images([m.guid(id)], project.as_deref(), &|| cancel.cancelled()),
        _ => (Arc::clone(&m), false),
    };
    if cancel.cancelled() {
        return None;
    }
    phase("sheet images");
    let (drawing, plans) = match m.elements.get(id) {
        Some(Element::View3D(v)) if v.document.is_some() => {
            (sheet::draw_view(&m, id, v.graphics.scale.unwrap_or(100.)).map(Arc::new), None)
        }
        _ => match sheet::preview(&page, id, if linked { None } else { previous }) {
            Some((drawing, plans)) => (Some(drawing), Some(plans)),
            None => (None, None),
        },
    };
    phase(if plans.as_ref().is_some_and(|p| p.reused() > 0) { "compose sheet with kept plans" } else { "compose sheet" });
    let ink = match (&drawing, request) {
        (Some(d), Some(Capture::Cpu(request))) if !cancel.cancelled() && d.prims.len() >= 128 => {
            request.prepare(d, cancel).map(Prepared::Cpu)
        }
        (Some(d), Some(Capture::Card { pipeline, look, selected, mouse, reach, reuse })) if !cancel.cancelled() => {
            let hovered = mouse.and_then(|q| d.pick_all_kept(q, reach).first().copied());
            let cancelled = || cancel.cancelled();
            match reuse {
                Some(old) => old.make(&pipeline, Arc::clone(d), look, &selected, hovered, &cancelled),
                None => crate::retained::make(&pipeline, Arc::clone(d), look, &selected, hovered, &cancelled),
            }
            .map(Prepared::Card)
        }
        _ => None,
    };
    phase("retain sheet");
    (!cancel.cancelled()).then(|| {
        let reusable = !linked && drawing.as_deref().is_some_and(worth_keeping);
        (m, id, drawing, plans, ink, reusable, linked)
    })
}

#[test]
fn external_image_paper_refreshes_on_activation_but_not_without_file_access() {
    use openarchistudio_core::engine::Session;
    let dir = crate::tests::local_image_dir();
    let file = dir.path().join("photo.png");
    let write = |width, height| {
        let view = View { angle: 0., scale: 1., cx: 0., cy: 0., width, height };
        std::fs::write(&file, openarchistudio_core::render::png(&Drawing::new(view)).unwrap()).unwrap();
    };
    write(20, 10);
    let mut s = Session::new();
    let sheet = s.execute("sheet", &json!({})).unwrap()["id"].as_u64().unwrap();
    s.execute("image", &json!({"sheet":sheet,"path":file,"at":[100,100],"width":40,"link":true})).unwrap();
    let model = Arc::clone(&s.model);
    let render = |sources| {
        let (_, _, drawing, _, _, _, linked) =
            render_paper(((Arc::clone(&model), sheet), None, None, sources), &Default::default()).unwrap();
        let drawing = drawing.unwrap();
        let sizes: Vec<_> = drawing
            .prims
            .iter()
            .filter_map(|p| match p {
                Prim::Image { width, height, .. } => Some((*width, *height)),
                _ => None,
            })
            .collect();
        assert!(!sizes.is_empty());
        (drawing, sizes, linked)
    };
    let (page, initial, linked) = render(Sources::Local(None));
    assert!(linked);
    let mut papers = Papers { drawn: Some((Arc::clone(&model), sheet, page)), linked: Some(sheet), ..Default::default() };
    write(10, 20);
    assert!(papers.shows(&model, sheet));
    papers.activate_page(sheet);
    assert!(!papers.shows(&model, sheet));
    assert_ne!(render(Sources::Local(None)).1, initial);
    assert_eq!(render(Sources::Disabled).1, initial);
}

/// Architects often alternate two layouts. Keep one previous drawing and its
/// textures together, but never pin a document revision by keeping a page.
struct Previous {
    model: std::sync::Weak<Model>,
    id: Id,
    drawing: Arc<Drawing>,
    plans: Plans,
    ink: Option<ink::Frame>,
    vectors: Option<crate::retained::Made>,
    pictures: Vec<TextureHandle>,
}

// Screen-space meshes have a separate limit in ink. Estimate vectors, the
// spatial index and both CPU and GPU copies of the raster data on the worker.
pub(crate) fn worth_keeping(d: &Drawing) -> bool {
    fn cost(p: &Prim) -> usize {
        match p {
            Prim::Text { fallback, .. } => 512 + fallback.capacity() * size_of::<Prim>() + fallback.iter().map(cost).sum::<usize>(),
            Prim::Line { pts, dash, .. } => 8 * pts.capacity() + dash.as_ref().map_or(0, |d| 4 * d.capacity()),
            Prim::Image { rgba, .. } => 3 * rgba.capacity(),
            Prim::Fill { rings, .. } => 24 * rings.capacity() + rings.iter().map(|r| r.capacity() * 8).sum::<usize>(),
        }
    }
    const LIMIT: usize = 128 << 20;
    let mut total = (size_of::<Prim>() + 128) * d.prims.capacity();
    for p in &d.prims {
        total += cost(p);
        if total > LIMIT {
            return false;
        }
    }
    total <= LIMIT
}

impl Papers {
    /// Only a new activation invalidates a finished linked page. Zoom and
    /// hover keep the same drawing, and no refresh changes the undo history.
    pub(crate) fn activate_page(&mut self, id: Id) {
        if self.linked == Some(id) && self.drawn.as_ref().is_some_and(|(_, shown, _)| *shown == id) {
            self.drawn = None;
            self.plans = None;
            self.vectors = Default::default();
            self.ink = None;
            self.pictures.clear();
            self.linked = None;
        }
        if self.pending.as_ref().is_some_and(|(_, waiting)| *waiting == id) {
            self.pending = None;
        }
    }

    fn image_sources(&mut self, sources: Sources) {
        if self.sources != sources {
            // Save As can rebase a relative link even without a model edit.
            self.sources = sources;
            self.drawn = None;
            self.previous = None;
            self.plans = None;
            self.vectors = Default::default();
            self.ink = None;
            self.pictures.clear();
            self.linked = None;
            self.pending = None;
            self.worker = None;
        }
    }

    fn replace_page(
        &mut self,
        model: &Arc<Model>,
        id: Id,
        (drawing, plans): (Arc<Drawing>, Plans),
        ink: Option<ink::Frame>,
        pictures: Vec<TextureHandle>,
        reusable: bool,
    ) {
        let old = self.drawn.replace((Arc::clone(model), id, drawing));
        let plans = std::mem::replace(&mut self.plans, plans);
        let mut old_vectors = std::mem::take(&mut self.vectors);
        let ink = std::mem::replace(&mut self.ink, ink);
        let pictures = std::mem::replace(&mut self.pictures, pictures);
        let eligible = std::mem::replace(&mut self.reusable, reusable);
        self.previous = old.and_then(|(prior, id, drawing)| {
            (eligible
                && prior.clouds.is_empty()
                && model.clouds.is_empty()
                && old_vectors.reuse().is_none_or(|r| r.small())
                && (cfg!(test) || openarchistudio_core::memory::free().is_some_and(|b| b >= 1 << 30)))
            .then(|| Previous { model: Arc::downgrade(&prior), id, drawing, plans, ink, vectors: old_vectors.take_frame(), pictures })
        });
    }

    fn recall(&mut self, model: &Arc<Model>, id: Id) {
        if let Some(page) = &self.previous {
            if page.model.strong_count() == 0 {
                self.previous = None;
            } else if page.model.ptr_eq(&Arc::downgrade(model))
                && page.id == id
                && let Some(page) = self.previous.take()
            {
                self.replace_page(model, id, (page.drawing, page.plans), page.ink, page.pictures, true);
                if let Some(made) = page.vectors {
                    self.vectors.adopt(made);
                }
                self.error = None;
            }
        }
    }

    pub(crate) fn busy(&self) -> bool {
        self.vectors.busy() || self.worker.as_ref().is_some_and(|w| w.busy())
    }
    pub(crate) fn owners(&self, m: &Arc<Model>, id: Id) -> Option<Arc<Drawing>> {
        self.drawn.as_ref().filter(|(active, key, _)| *key == id && Arc::ptr_eq(m, active)).map(|(_, _, d)| Arc::clone(d))
    }

    pub(crate) fn shows(&self, m: &Arc<Model>, id: Id) -> bool {
        self.drawn.as_ref().is_some_and(|(active, key, _)| *key == id && Arc::ptr_eq(m, active))
    }
    fn request(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        model: &Arc<Model>,
        id: Id,
        capture: impl FnOnce(&crate::retained::Sheet) -> Option<Capture>,
    ) -> Option<Arc<Drawing>> {
        self.recall(model, id);
        if self.shows(model, id) {
            // Returning to a cached frame can supersede an unfinished request.
            if self.pending.take().is_some() {
                self.worker = None;
            }
            return self.drawn.as_ref().map(|(_, _, d)| Arc::clone(d));
        }
        let done = if cfg!(test) {
            render_paper(((Arc::clone(model), id), capture(&self.vectors), self.plans.clone(), self.sources.clone()), &Default::default())
        } else {
            let wake = ui.ctx().clone();
            let worker = self.worker.get_or_insert_with(|| crate::view_worker::Latest::new(render_paper, move || wake.request_repaint()));
            if !self.pending.as_ref().is_some_and(|(m, key)| *key == id && Arc::ptr_eq(m, model)) {
                self.error = None;
                self.pending = Some((Arc::clone(model), id));
                worker.request(((Arc::clone(model), id), capture(&self.vectors), self.plans.clone(), self.sources.clone()));
            }
            if let Some(error) = worker.start().err().or_else(|| worker.take_error()) {
                self.error = Some(error);
            }
            worker.take()
        };
        if let Some((m, key, drawing, plans, ink, reusable, linked)) = done
            && key == id
            && Arc::ptr_eq(&m, model)
        {
            if let Some(d) = drawing {
                self.pending = None;
                let pictures: Vec<TextureHandle> = d
                    .prims
                    .iter()
                    .filter_map(|p| match p {
                        Prim::Image { width, height, rgba, .. } => {
                            let pixels = ColorImage::from_rgba_unmultiplied([*width as usize, *height as usize], rgba);
                            Some(ui.ctx().load_texture("sheet picture", pixels, TextureOptions::LINEAR))
                        }
                        _ => None,
                    })
                    .collect();
                let (ink, vectors) = match ink {
                    Some(Prepared::Cpu(frame)) => (frame.bind(&pictures), None),
                    Some(Prepared::Card(made)) => (None, Some(made)),
                    None => (None, None),
                };
                self.replace_page(&m, key, (Arc::clone(&d), plans), ink, pictures, reusable);
                if let Some(made) = vectors {
                    self.vectors.adopt(made);
                }
                self.linked = linked.then_some(key);
                return Some(d);
            }
            self.error = Some(crate::lang::t("Error").into());
        }
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0., pal().desk);
        if self.error.is_none() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        p.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            self.error.as_deref().unwrap_or_else(|| crate::lang::t("Drawing…")),
            egui::FontId::proportional(14.),
            pal().muted,
        );
        None
    }
}

impl BimApp {
    pub(crate) fn vector_document(&self) -> Option<Id> {
        let id = self.active_3d()?;
        (self.paper.orbit_of != Some(id) && matches!(self.session.model.elements.get(id),Some(Element::View3D(v)) if v.document.is_some()))
            .then_some(id)
    }
    // A placed document and its navigator entry open on the same projection.
    // Orbit remains available for changing the camera or measuring in 3D.
    pub(crate) fn document_or_orbit(&mut self, ui: &mut Ui) {
        use crate::lang::t;
        let Some(id) =
            self.active_3d().filter(|&key| matches!(self.session.model.elements.get(key),Some(Element::View3D(v)) if v.document.is_some()))
        else {
            self.view3d(ui);
            return;
        };
        let mut orbit = self.paper.orbit_of == Some(id);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut orbit, false, t("3D Document"));
            ui.selectable_value(&mut orbit, true, t("3D View"));
            ui.separator();
            if ui.button(t(openarchistudio_i18n::msg!("3D Document Settings"))).clicked() {
                self.edit_source_view(self.session.model.guid(id));
            }
        });
        self.paper.orbit_of = orbit.then_some(id);
        if orbit {
            self.view3d(ui);
            return;
        }
        let model = Arc::clone(&self.session.model);
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        response.context_menu(|ui| {
            if ui.button(t(openarchistudio_i18n::msg!("3D Document Settings"))).clicked() {
                self.edit_source_view(model.guid(id));
                ui.close();
            }
            if ui.button(t(openarchistudio_i18n::msg!("Duplicate 3D Document"))).clicked() {
                self.duplicate_view_of(id, "detailing");
                ui.close();
            }
            if ui.button(t(openarchistudio_i18n::msg!("Rebuild from model"))).clicked() {
                self.paper.drawn = None;
                self.paper.plans = None;
                self.paper.previous = None;
                self.paper.vectors = Default::default();
                self.paper.ink = None;
                self.paper.worker = None;
                self.paper.pending = None;
                ui.close();
            }
            if ui.button(t(openarchistudio_i18n::msg!("Open source 3D view"))).clicked() {
                self.paper.orbit_of = Some(id);
                ui.close();
            }
        });
        let Some(d) = self.paper.request(ui, rect, &model, id, |_| None) else { return };
        let size = P2(f64::from(d.view.width) / DENSITY, f64::from(d.view.height) / DENSITY);
        let fit = |width, height| {
            let room = |n: u32, mm: f64| (f64::from(n) - 48.).max(1.) / mm.max(1.);
            View { width, height, scale: room(width, size.0).min(room(height, size.1)), angle: 0., cx: size.0 / 2., cy: size.1 / 2. }
        };
        let Some((view, local)) = self.canvas.navigate(ui, &response, rect, id, fit) else { return };
        let (x, y) = view.px(P2(0., size.1));
        let at = Place { origin: rect.min + vec2(x, y), k: (view.scale / DENSITY) as f32, paper: true, hide: None };
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0., Color32::WHITE);
        let hovered = local.and_then(|(u, v)| d.pick_all_kept(((u - x) / at.k, (v - y) / at.k), STICK / at.k).first().copied());
        let kept = self
            .card
            .canvas()
            .is_some_and(|pipeline| self.paper.vectors.paint(ui.ctx(), &pipeline, &p, at, &d, &self.selection, hovered, self.thin, &[]));
        if !kept {
            paint(&p, at, &d, &self.selection, hovered, self.thin, &[]);
        }
        self.dimension_numbers(ui, &model, rect, &d, at);
        // The document's own lines and regions by their nodes and edges, with the action panel, in the drawing's own terms.
        let mut reshaping = false;
        // The page is in paper mm; what is drawn on it is in the model's, at the document's scale.
        let own = match model.elements.get(id) {
            Some(Element::View3D(v)) => sheet::framing(&model, id, v.graphics.scale.unwrap_or(100.)),
            _ => None,
        };
        let own = own.map(|own| {
            let scale = own.scale * f64::from(at.k);
            let off =
                |from: f32, side: u32, all: f32| (f64::from(all) / 2. - f64::from(from) - f64::from(at.k) * f64::from(side) / 2.) / scale;
            let cx = own.cx + off(x, own.width, view.width as f32);
            View { scale, cx, cy: own.cy - off(y, own.height, view.height as f32), ..view }
        });
        if let Some(view) = own {
            let board = Board { key: id, rect, shows: Shows::Drawing { view, step: 1. } };
            let ready = self.tool == Tool::Modify && !self.passive;
            reshaping = self.contour_controls(ui, &response, &board, &[], hovered, ready);
            reshaping = self.text_width_drag(ui, &response, &board, ready && !reshaping) || reshaping;
            self.paint_contour(&p, &board);
            self.paint_text_width(&p, &board);
        }
        let mods = click_modifiers(ui);
        if let (Some(transfer), Some((u, v))) = (self.transfer_keys(ui.input(|i| i.modifiers)), local) {
            self.ac.transfer.cursor(ui, rect.min + vec2(u, v), transfer, &self.session.model, hovered, crate::transfer::Hit::Area);
        }
        if let (Tool::DetailLine(path), Some(own)) = (&self.tool, own)
            && !self.transfers_over_tool(mods)
        {
            if let Some((u, v)) = local {
                let cursor = rect.min + vec2(u, v);
                if let Some(last) = path.last() {
                    let from = rect.min + egui::Vec2::from(own.px(*last));
                    p.line_segment([from, cursor], Stroke::new(1.4, ui.visuals().selection.stroke.color));
                }
                if response.clicked() {
                    self.place_detail_line(id, own.mm((u, v)));
                }
            }
        } else if response.clicked() && !self.over_dimension_control && !reshaping {
            self.pick_up(hovered.into_iter().collect(), mods);
        }
        self.nav_bar(ui, rect, id);
    }
}

impl BimApp {
    /// Sheet `id`, filling `ui`.
    pub(crate) fn paper_view(&mut self, ui: &mut Ui, id: Id) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::CLICK | Sense::DRAG);
        let model = Arc::clone(&self.session.model);
        let Some(size) = model.sheet(id).and_then(|s| s.paper()) else { return };
        // The whole paper, 24 points clear of the edges.
        let fit = |w: u32, h: u32| {
            let room = |px: u32, mm: f64| (f64::from(px) - 48.0).max(1.0) / mm;
            View { angle: 0.0, scale: room(w, size.0).min(room(h, size.1)), cx: size.0 / 2.0, cy: size.1 / 2.0, width: w, height: h }
        };
        let Some((view, local)) = self.canvas.navigate(ui, &response, rect, id, fit) else { return };
        // Title block corners take a schedule's own corners, as object snap does in a plan.
        let snap = self.snaps_now().endpoint;
        // A view or a schedule dragged out of the Project Browser and let go over the paper: `place` makes the
        // viewport where the pointer is, as the command would; any other release here changes nothing.
        if let Some(drag) = response.dnd_release_payload::<BrowserDrag>() {
            if let Some(place) = drag.place.clone()
                && let Some(q) = ui.input(|i| i.pointer.latest_pos()).filter(|q| rect.contains(*q))
            {
                let p = view.mm((q.x - rect.min.x, q.y - rect.min.y));
                if (0.0..=size.0).contains(&p.0) && (0.0..=size.1).contains(&p.1) {
                    let (at, _) = place_target(&model, id, &place, p, view.scale, snap);
                    self.drop_on_sheet(id, place, at);
                }
            }
            // The model changed (or this was a release elsewhere): the next frame draws the sheet afresh.
            return;
        }
        // Where the pointer is on the paper, for the others in a Co-Work session.
        self.cowork_seen.pointer = local.map(|q| (id, view.mm(q)));
        let writing = self.writing();
        let writing_here = self.writing_in(id);
        // The drawing's pixels on screen: the paper's top left corner, k screen px a drawing px.
        let at = Place {
            origin: rect.min + vec2(view.px(P2(0.0, size.1)).0, view.px(P2(0.0, size.1)).1),
            k: (view.scale / DENSITY) as f32,
            paper: true,
            hide: writing,
        };
        let drawn = |q: Pos2| ((q.x - at.origin.x) / at.k, (q.y - at.origin.y) / at.k);
        // The worker has finished this drawing. Hover, drag and click can
        // share its spatial index for the lifetime of the immutable page.
        let modify = self.tool == Tool::Modify;
        let mods = click_modifiers(ui);
        let transfer = self.transfer_keys(mods);
        let sources = if self.drawings_available() { Sources::Local(self.session.path.clone()) } else { Sources::Disabled };
        let papers = &mut self.paper;
        papers.image_sources(sources);
        let mouse = local.map(|(x, y)| rect.min + vec2(x, y)).filter(|_| (modify || transfer.is_some()) && papers.drag.is_none());
        let p = ui.painter_at(rect);
        let screen = ink::Screen::new(ui.ctx(), &p, at, self.thin);
        let pipeline = self.card.canvas();
        let ctx = ui.ctx().clone();
        let Some(d) = papers.request(ui, rect, &model, id, |vectors| {
            let mouse = mouse.map(drawn);
            if let Some(pipeline) = &pipeline {
                let look = crate::retained::Look::now(&ctx, &p, at.origin, at.hide, self.thin).paper(at.k);
                Some(Capture::Card {
                    pipeline: Arc::clone(pipeline),
                    look,
                    selected: self.selection.clone(),
                    mouse,
                    reach: STICK / at.k,
                    reuse: vectors.reuse().map(Box::new),
                })
            } else {
                screen.capture(&self.selection, mouse).map(Capture::Cpu)
            }
        }) else {
            return;
        };
        let pick = |q: Pos2| d.pick_all_kept(drawn(q), STICK / at.k).first().copied();
        let hovered = mouse.and_then(pick);
        // What is selected by the corners and the middle of its frame: a click there takes it, and the next one puts it down.
        let nodes: Vec<(Id, Pos2)> = if modify && !writing_here {
            let on_screen = |q: P2| rect.min + vec2(view.px(q).0, view.px(q).1);
            let taken = self.selection.iter().take(32).flat_map(|&it| taken_by(&model, id, &d, it).into_iter().map(move |q| (it, q)));
            taken.map(|(it, q)| (it, on_screen(q))).collect()
        } else {
            Vec::new()
        };
        self.canvas.note_grips(nodes.iter().map(|(_, q)| *q));
        let board = Board { key: id, rect, shows: Shows::Drawing { view, step: 0.5 } };
        let widening = self.text_width_drag(ui, &response, &board, modify && !self.passive && self.paper.drag.is_none());
        let by_node = |q: Pos2| nodes.iter().find(|(_, at)| at.distance(q) <= NODE as f32).map(|(id, _)| *id);
        // A view dragged moves by the paper between where it was pressed and where it's let go.
        if response.drag_started_by(PointerButton::Primary)
            && modify
            && !widening
            && let Some(o) = ui.input(|i| i.pointer.press_origin())
            && let Some(vp) = by_node(o).or_else(|| pick(o)).filter(|v| {
                matches!(
                    model.elements.get(v),
                    Some(Element::Viewport(_) | Element::Image(_) | Element::Text(_) | Element::Annotation(_) | Element::Table(_))
                )
            })
        {
            self.paper.drag = Some((o, view.scale));
            self.grab(vp);
        }
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let now = pointer.map(|q| view.mm((q.x - rect.min.x, q.y - rect.min.y)));
        // Selecting a viewport can move the canvas when its contextual controls appear.
        // Measure the pointer delta in one coordinate system throughout the drag.
        let by = self.paper.drag.zip(pointer).map(|((from, scale), to)| {
            let delta = to - from;
            P2((f64::from(delta.x) / scale).round(), (-f64::from(delta.y) / scale).round())
        });
        p.rect_filled(rect, 0.0, pal().desk);
        let sheet_rect = Rect::from_two_pos(at.origin, rect.min + vec2(view.px(P2(size.0, 0.0)).0, view.px(P2(size.0, 0.0)).1));
        p.rect(sheet_rect, 0.0, Color32::WHITE, Stroke::new(1.0, pal().border), StrokeKind::Outside);
        let pictures: Vec<TextureId> = self.paper.pictures.iter().map(TextureHandle::id).collect();
        let kept = pipeline.is_some_and(|pipeline| {
            self.paper.vectors.paint(ui.ctx(), &pipeline, &p, at, &d, &self.selection, hovered, self.thin, &pictures)
        });
        if !kept {
            if let Some(frame) = &self.paper.ink
                && frame.matches(&screen, &self.selection, hovered)
                && p.opacity() == 1.
            {
                frame.paint(&p);
            } else {
                paint(&p, at, &d, &self.selection, hovered, self.thin, &pictures);
            }
        }
        if let Some(s) = openarchistudio_core::browser::layouts::settings(&model, id) {
            let [left, bottom, right, top] = s.area(size);
            let xy = |x: f64, y: f64| {
                let (a, b) = view.px(P2(x, y));
                rect.min + vec2(a, b)
            };
            let pen = Stroke::new(1., Color32::from_rgba_unmultiplied(57, 114, 169, 130));
            let (cols, rows) = if s.grid { (s.columns, s.rows) } else { (1, 1) };
            for i in 0..=cols {
                let x = left + (right - left) * f64::from(i) / f64::from(cols);
                p.extend(Shape::dashed_line(&[xy(x, bottom), xy(x, top)], pen, 5., 4.));
            }
            for i in 0..=rows {
                let y = bottom + (top - bottom) * f64::from(i) / f64::from(rows);
                p.extend(Shape::dashed_line(&[xy(left, y), xy(right, y)], pen, 5., 4.));
            }
        }
        crate::cowork::paint_plan(&p, &self.cowork, &self.cowork_seen, &model, ("sheet", id), rect, &view, (&d, at));
        // A view or a schedule being dragged: the frame it would take at the pointer, a schedule at its own size, snapped
        // by its corners to the sheet border's or the title block's when one is near.
        if let Some(drag) = egui::DragAndDrop::payload::<BrowserDrag>(ui.ctx())
            && let Some(place) = drag.place.as_ref()
            && let Some(q) = now.filter(|q| (0.0..=size.0).contains(&q.0) && (0.0..=size.1).contains(&q.1))
            && let Some(sz) = place_size(&model, id, place)
        {
            let (at, snapped) = place_target(&model, id, place, q, view.scale, snap);
            let frame =
                Rect::from_center_size(rect.min + vec2(view.px(at).0, view.px(at).1), vec2(sz.0 as f32, sz.1 as f32) * (view.scale as f32));
            p.rect_stroke(frame, 0.0, Stroke::new(1.0, pal().accent), StrokeKind::Middle);
            if let Some(corner) = snapped {
                let at = rect.min + vec2(view.px(corner).0, view.px(corner).1);
                p.rect_stroke(Rect::from_center_size(at, vec2(7.0, 7.0)), 0.0, Stroke::new(1.5, pal().accent), StrokeKind::Middle);
            }
        }
        // Rotate on a sheet: its centre and two clicks, or the Options Bar's angle.
        if matches!(self.tool, Tool::Rotate { .. }) {
            self.paper.drag = None;
            self.paper_rotate(ui, &response, &p, &model, id, &view, rect);
            self.nav_bar(ui, rect, id);
            return;
        }
        // While a note is written here, the pointer is its editor's.
        if writing_here {
            self.paper.drag = None;
            self.note_canvas(ui, &response, &p, at, &d);
            self.nav_bar(ui, rect, id);
            return;
        }
        // The sheet's own lines and regions by their nodes and edges, with the action panel.
        let ready = modify && !self.passive && self.paper.drag.is_none() && !widening;
        let reshaping = self.contour_controls(ui, &response, &board, &[], hovered, ready) || widening;
        self.paint_contour(&p, &board);
        for (_, q) in &nodes {
            let hot = mouse.is_some_and(|m| m.distance(*q) <= NODE as f32);
            let ink = if hot { pal().accent } else { Color32::BLACK };
            p.circle(*q, if hot { 5. } else { 3.5 }, ink, Stroke::new(1., Color32::WHITE));
        }
        self.paint_text_width(&p, &board);
        // Where a dragged view would go: its turned frame, moved.
        if let Some(by) = by {
            for vp in &self.selection {
                if let Some(corners) = frame(&model, *vp) {
                    let pts: Vec<Pos2> = corners
                        .iter()
                        .map(|q| {
                            let (x, y) = view.px(P2(q.0 + by.0, q.1 + by.1));
                            rect.min + vec2(x, y)
                        })
                        .collect();
                    p.add(Shape::closed_line(pts, Stroke::new(1.0, pal().accent)));
                }
            }
        }
        if response.drag_stopped()
            && let Some(by) = std::mem::take(&mut self.paper.drag).and(by)
            && self.finish_drag()
            && (by.0 != 0.0 || by.1 != 0.0)
        {
            self.run("move", serde_json::json!({"ids": self.selection, "by": [by.0, by.1]}));
        }
        // A transfer takes precedence over placing a note or opening the double-clicked element.
        if let Some(transfer) = transfer {
            if let Some(at) = mouse {
                self.ac.transfer.cursor(ui, at, transfer, &model, hovered, crate::transfer::Hit::Area);
            }
            if let Some(q) = self.clicked_at(&response).filter(|_| !reshaping) {
                self.pick_up(pick(q).into_iter().collect(), mods);
                return;
            }
        }
        // A double click on a view opens it; a click selects.
        let view_of = |id: Id| match model.elements.get(id) {
            Some(Element::Viewport(v)) => match model.elements.get(v.view) {
                Some(Element::Level(_) | Element::PlanView(_)) => model.elements.id(v.view).map(Sheet::Plan),
                Some(Element::Section(_) | Element::Elevation(_)) => model.elements.id(v.view).map(Sheet::Section),
                Some(Element::DetailView(_)) if model.plan_level(v.view).is_some() => model.elements.id(v.view).map(Sheet::Plan),
                Some(Element::DetailView(_)) => model.elements.id(v.view).map(Sheet::Section),
                Some(Element::View3D(_)) => Some(Sheet::View3D),
                Some(Element::PanelSchedule(_) | Element::RebarDetail(_)) => model.elements.id(v.view).map(Sheet::Table),
                Some(Element::Schedule(sc)) => match openarchistudio_core::schedule::builtin(Some(&sc.name), None) {
                    Some((cat, _)) => SCHEDULES.iter().find(|(c, _)| *c == cat).map(|(c, _)| Sheet::Schedule(c)),
                    None => model.elements.id(v.view).map(Sheet::Table),
                },
                _ => None,
            },
            _ => None,
        };
        if response.double_clicked()
            && let Some(im) = hovered.filter(|h| matches!(model.elements.get(*h), Some(Element::Image(_))))
        {
            self.selection = vec![im];
            self.edit_drawing();
            return;
        }
        if response.double_clicked()
            && let Some(note) = hovered.filter(|h| crate::notes::is_note(&model, *h))
        {
            self.edit_note(note);
            return;
        }
        if response.double_clicked()
            && let Some(table) = hovered.filter(|h| matches!(model.elements.get(*h), Some(Element::Table(_))))
        {
            self.open_table_editor(table);
            return;
        }
        if response.double_clicked()
            && let Some(open) = hovered.and_then(view_of)
        {
            // A 3D view opens in the 3D tab from its own camera; another view opens as its own tab.
            match hovered.and_then(|id| match model.elements.get(id) {
                Some(Element::Viewport(v)) if matches!(model.elements.get(v.view), Some(Element::View3D(_))) => model.elements.id(v.view),
                _ => None,
            }) {
                Some(view) => self.open_3d(Some(view)),
                None => self.open_sheet(open),
            }
            return;
        }
        if let Tool::ExportRegion(first) = self.tool {
            if let Some(cursor) = ui.input(|i| i.pointer.latest_pos()).filter(|c| rect.contains(*c)) {
                let screen = |a: P2| rect.min + vec2(view.px(a).0, view.px(a).1);
                crate::export::region_band(&p, first.map(screen), cursor);
            }
            if let Some(q) = self.clicked_at(&response) {
                self.export_region_at(view.mm((q.x - rect.min.x, q.y - rect.min.y)));
            }
            return;
        }
        if let Some(q) = self.clicked_at(&response).filter(|_| !reshaping) {
            match pick(q) {
                found if modify => self.pick_up(found.into_iter().collect(), mods),
                _ if matches!(self.tool, Tool::DetailLine(_)) => self.place_detail_line(id, view.mm((q.x - rect.min.x, q.y - rect.min.y))),
                _ if self.tool == Tool::Paste => {
                    let p = view.mm((q.x - rect.min.x, q.y - rect.min.y));
                    self.paste_at(id, P2((p.0 * 2.0).round() / 2.0, (p.1 * 2.0).round() / 2.0));
                }
                // Notes in paper mm, to the half millimetre.
                _ if self.tool == Tool::Text => {
                    let p = view.mm((q.x - rect.min.x, q.y - rect.min.y));
                    self.write_note(id, P2((p.0 * 2.0).round() / 2.0, (p.1 * 2.0).round() / 2.0));
                }
                // An annotation symbol on the paper: its millimetres are the paper's.
                _ if self.tool == Tool::Component && self.placing_annotation().is_some() => {
                    if let Some((object, ty)) = self.placing_annotation() {
                        let p = view.mm((q.x - rect.min.x, q.y - rect.min.y));
                        if let Some(made) = self.run(
                            "annotation",
                            serde_json::json!({"object": object, "variant": ty, "sheet": id,
                                "at": [p.0, p.1], "angle": self.component_angle}),
                        ) {
                            if let Some(id) = made["id"].as_u64() {
                                self.selection = vec![id];
                            }
                            self.set_tool(Tool::Modify);
                        }
                    }
                }
                _ if self.tool == Tool::Table => {
                    let p = view.mm((q.x - rect.min.x, q.y - rect.min.y));
                    self.place_table(
                        id,
                        P2((p.0 * 2.0).round() / 2.0, (p.1 * 2.0).round() / 2.0),
                        openarchistudio_core::table::TableKind::Table,
                    );
                }
                _ if self.tool == Tool::Legend => {
                    let p = view.mm((q.x - rect.min.x, q.y - rect.min.y));
                    self.place_table(
                        id,
                        P2((p.0 * 2.0).round() / 2.0, (p.1 * 2.0).round() / 2.0),
                        openarchistudio_core::table::TableKind::Legend,
                    );
                }
                _ if self.tool == Tool::NoteBlock => {
                    let p = view.mm((q.x - rect.min.x, q.y - rect.min.y));
                    self.place_table(
                        id,
                        P2((p.0 * 2.0).round() / 2.0, (p.1 * 2.0).round() / 2.0),
                        openarchistudio_core::table::TableKind::Notes,
                    );
                }
                _ => {
                    self.status = Status {
                        text: crate::lang::t("this tool works in plan views: open one from the Project Browser").into(),
                        error: true,
                    }
                }
            }
        }
        self.context_menu(&response);
        self.nav_bar(ui, rect, id);
    }

    /// A view or a schedule let go on sheet `sheet` at paper point `at`: `place` makes the viewport there,
    /// as Run Script or MCP would, and it becomes the selection.
    fn drop_on_sheet(&mut self, sheet: Id, drag: DragPlace, at: P2) {
        let (view, name) = match drag {
            DragPlace::Builtin(cat) => {
                let name = schedule::standard(&self.session.model, cat).1.name;
                (json!(name), name)
            }
            DragPlace::Schedule(id) | DragPlace::View(id) => {
                let name = self.session.model.view_name(id).unwrap_or_default().to_string();
                (json!(id), name)
            }
            DragPlace::Default3D => (json!("{3D}"), "3D".to_string()),
        };
        if let Some(reply) = self.run("place", json!({"sheet": sheet, "view": view, "at": [at.0, at.1]})) {
            if let Some(id) = reply["id"].as_u64() {
                self.selection = vec![id];
            }
            let sheet = self.session.model.sheet(sheet).map_or_else(String::new, |s| format!("{} - {}", s.number, s.name));
            let text = match reply["warning"].as_str() {
                Some(warning) => tf("Placed {} on {}: {}", &[&name, &sheet, warning]),
                None => tf("Placed {} on {}", &[&name, &sheet]),
            };
            self.status = Status { text, error: false };
        }
    }

    /// Rotate on a sheet: the pointer's ray turns the selected viewports, or `Place Centre` moves the centre.
    #[allow(clippy::too_many_arguments)]
    fn paper_rotate(
        &mut self,
        ui: &mut Ui,
        response: &egui::Response,
        painter: &egui::Painter,
        model: &Model,
        sheet: Id,
        view: &openarchistudio_core::render::View,
        rect: Rect,
    ) {
        let (centre, start) = match self.tool {
            Tool::Rotate { centre, start, .. } => (centre, start),
            _ => return,
        };
        let pointer =
            ui.input(|i| i.pointer.latest_pos()).filter(|q| rect.contains(*q)).map(|q| view.mm((q.x - rect.min.x, q.y - rect.min.y)));
        let screen = |p: P2| {
            let (x, y) = view.px(p);
            rect.min + vec2(x, y)
        };
        // A paper point's bearing from `c`, radians, counter-clockwise (paper y up).
        let bearing = |p: P2, c: P2| (p.1 - c.1).atan2(p.0 - c.0);
        let pending = match (start, pointer) {
            (Some(s), Some(q)) => (bearing(q, centre) - bearing(s, centre)).to_degrees(),
            _ => 0.0,
        };
        if let Some(q) = pointer {
            painter.line_segment([screen(centre), screen(q)], Stroke::new(1.0, pal().accent));
        }
        let (sin, cos) = pending.to_radians().sin_cos();
        for id in &self.selection {
            let Some(Element::Viewport(v)) = model.elements.get(*id) else { continue };
            if !model.same(v.sheet, sheet) {
                continue;
            }
            let Some(corners) = sheet::corners(model, *id) else { continue };
            // The frame turns about its own middle and, when the centre is elsewhere, that middle orbits it too.
            let (ax, ay) = (v.at.0 - centre.0, v.at.1 - centre.1);
            let at = P2(centre.0 + ax * cos - ay * sin, centre.1 + ax * sin + ay * cos);
            let pts: Vec<Pos2> = corners
                .iter()
                .map(|q| {
                    let (dx, dy) = (q.0 - v.at.0, q.1 - v.at.1);
                    screen(P2(at.0 + dx * cos - dy * sin, at.1 + dx * sin + dy * cos))
                })
                .collect();
            painter.add(Shape::closed_line(pts, Stroke::new(1.0, pal().accent)));
        }
        let Some(q) = self.clicked_at(response) else { return };
        let at = view.mm((q.x - rect.min.x, q.y - rect.min.y));
        let mut apply = None;
        if let Tool::Rotate { centre, start, place } = &mut self.tool {
            if *place {
                *centre = at;
                *place = false;
                *start = None;
            } else if let Some(from) = *start {
                apply = Some((*centre, (bearing(at, *centre) - bearing(from, *centre)).to_degrees()));
            } else {
                *start = Some(at);
            }
        }
        if let Some((centre, angle)) = apply {
            self.turn(centre, angle);
        }
    }
}

/// The corners of element `id`'s frame on its paper, in turn: a view's, a text's or an image's.
fn frame(m: &Model, id: Id) -> Option<[P2; 4]> {
    match m.elements.get(id)? {
        Element::Viewport(_) => sheet::corners(m, id),
        Element::Text(n) => Some(openarchistudio_core::render::note_box(m, n)),
        Element::Image(im) => im.bounds(m).map(|[lo, hi]| [lo, P2(hi.0, lo.1), hi, P2(lo.0, hi.1)]),
        _ => None,
    }
}

/// The points of the paper that element `id` of `sheet` is moved by, as drawn in `d`: its frame's corners and its middle, a text's
/// box's nine, else where it stands.
fn taken_by(m: &Model, sheet: Id, d: &Drawing, id: Id) -> Vec<P2> {
    let held = || frame(m, id).map(|[a, b, c, d]| vec![a, b, c, d, (a + c) * 0.5]).unwrap_or_default();
    // The drawing's own px are the paper's, its top left corner their start.
    let height = f64::from(d.view.height) / DENSITY;
    let paper = |(x, y): (f32, f32)| P2(f64::from(x) / DENSITY, height - f64::from(y) / DENSITY);
    match m.elements.get(id) {
        Some(Element::Viewport(v)) if m.same(v.sheet, sheet) => held(),
        Some(Element::Text(_)) => d.text_points_of(id).into_iter().flatten().map(paper).collect(),
        Some(Element::Image(im)) if m.same(im.level, sheet) => held(),
        Some(Element::Annotation(a)) if m.same(a.view, sheet) => vec![a.at],
        Some(Element::Table(t)) if m.same(t.view, sheet) => vec![t.at],
        _ => Vec::new(),
    }
}

/// How much paper a view or a schedule being dragged would take on sheet `on`: a built-in schedule's own table's size even
/// before `place` makes it the project's, a schedule's at its size, a view's at the scale `place` would give it.
fn place_size(m: &Model, on: Id, drag: &DragPlace) -> Option<P2> {
    match drag {
        DragPlace::Builtin(cat) => match schedule::standard(m, cat) {
            (Some(id), _) => sheet::size(m, id, 1.0),
            (None, sc) => Some(sheet::schedule_size(m, &sc)),
        },
        DragPlace::Schedule(id) => sheet::size(m, *id, 1.0),
        DragPlace::View(id) => sheet::size(m, *id, sheet::default_scale(m, on, *id, 0.0)),
        DragPlace::Default3D => None,
    }
}

/// The frames of the schedules already placed on sheet `sheet`, paper mm: their tables' bottom
/// left and top right corners, whose corners take a dragged schedule's.
fn placed_schedule_frames(m: &Model, sheet: Id) -> Vec<[P2; 2]> {
    m.on_sheet(sheet)
        .into_iter()
        .filter_map(|id| {
            let Element::Viewport(vp) = m.elements.get(id)? else { return None };
            if !matches!(m.elements.get(vp.view), Some(Element::Schedule(_))) {
                return None;
            }
            let size = sheet::placed_size(m, vp, vp.scale)?;
            let half = P2(size.0 / 2.0, size.1 / 2.0);
            Some([P2(vp.at.0 - half.0, vp.at.1 - half.1), P2(vp.at.0 + half.0, vp.at.1 + half.1)])
        })
        .collect()
}

/// Where a dragged schedule's middle would be: at the pointer, or, within `SNAP` screen pixels, where
/// one of its corners meets an end or a corner of the title block's lines or another schedule's corner, which is returned
/// too to mark the snap.
fn place_target(m: &Model, sheet: Id, drag: &DragPlace, raw: P2, scale: f64, snap: bool) -> (P2, Option<P2>) {
    if snap
        && let Some(s) = openarchistudio_core::browser::layouts::settings(m, sheet).filter(|s| s.grid)
        && let Some(paper) = m.sheet_paper(sheet)
    {
        let p = s.snap(paper, raw);
        return (p, Some(p));
    }
    let fallback = P2(raw.0.round(), raw.1.round());
    // A view goes where it is let go; a schedule's corners take the title block's.
    if !snap || !drag.is_schedule() {
        return (fallback, None);
    }
    let Some(size) = place_size(m, sheet, drag) else { return (fallback, None) };
    // The ends and corners of the title block's lines (its border, its title box), as Revit snaps to a title block's lines,
    // and the corners of the schedules already placed on the sheet, so they line up.
    let mut corners = sheet::title_corners(m, sheet);
    corners.extend(placed_schedule_frames(m, sheet).into_iter().flat_map(|[lo, hi]| [lo, P2(hi.0, lo.1), hi, P2(lo.0, hi.1)]));
    let reach = SNAP / scale.max(f64::EPSILON);
    let half = P2(size.0 / 2.0, size.1 / 2.0);
    let mut best: Option<(f64, P2, P2)> = None;
    for corner in corners {
        for (sx, sy) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
            let middle = P2(corner.0 - sx * half.0, corner.1 - sy * half.1);
            let d = ((middle.0 - raw.0).powi(2) + (middle.1 - raw.1).powi(2)).sqrt();
            let closer = match best {
                Some((best, _, _)) => d < best,
                None => true,
            };
            if d <= reach && closer {
                best = Some((d, middle, corner));
            }
        }
    }
    best.map_or((fallback, None), |(_, middle, corner)| (middle, Some(corner)))
}
