//! Direct connections of exactly one selected solid. Use the already displayed
//! projections, including a retained plan drawn at a different viewport size.
use super::*;
use crate::{
    canvas::{Place, Shown},
    lang::category,
};
use egui::{Area, Button, Color32, Order, Popup, Pos2, Rect, RichText, ScrollArea, Stroke, Ui, WidgetInfo, WidgetType, pos2, vec2};
use openarchistudio_core::graphics::Look;
use openarchistudio_core::render::Drawing;
use openarchistudio_core::view3d::{Caps, Image, P3, Scene};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Grip {
    plan: Option<Plan>,
    scene: Option<Spatial>,
}

struct Plan {
    drawing: Weak<Drawing>,
    id: Id,
    bounds: Rect,
    visible: BTreeSet<Id>,
}

struct Spatial {
    model: Weak<Model>,
    scene: Weak<Scene>,
    caps: Option<Weak<Caps>>,
    view: Option<Id>,
    id: Id,
    bounds: [P3; 2],
    visible: BTreeSet<Id>,
}

fn other(selected: Id, l: &Link) -> Id {
    if selected == l.target { l.operator } else { l.target }
}

impl Grip {
    fn on_plan(&mut self, app: &BimApp, model: &Arc<Model>, level: Id, id: Id) -> Option<(Rect, &BTreeSet<Id>)> {
        let c = &app.canvas;
        if !c.drawing.shows_plan_of(model, level) {
            return None;
        }
        let d = c.drawing.shown_drawing()?;
        let place = Shown::new(Arc::clone(&d), c.view(level)?, c.rect.min).place;
        self.on_drawing(&d, place, None, id)
    }

    fn on_drawing(&mut self, d: &Arc<Drawing>, place: Place, picture: Option<&Image>, id: Id) -> Option<(Rect, &BTreeSet<Id>)> {
        let source = Arc::downgrade(d);
        if self.plan.as_ref().is_none_or(|p| p.id != id || !p.drawing.ptr_eq(&source)) {
            let mut bounds = Rect::NOTHING;
            let mut visible = BTreeSet::new();
            for (i, owner) in d.owners.iter().enumerate() {
                if let Some(owner) = owner {
                    visible.insert(*owner);
                    if *owner == id
                        && let Some(p) = d.prims.get(i)
                    {
                        for (x, y) in p.points() {
                            bounds.extend_with(pos2(x, y));
                        }
                    }
                }
            }
            if let Some(image) = picture.filter(|image| image.width > 0 && image.height > 0) {
                // In section the element may stand behind the cut, in the
                // picture rather than the vector overlay. Read its hit map once.
                let width = image.width as usize;
                let dx = d.view.width as f32 / image.width as f32;
                let dy = d.view.height as f32 / image.height as f32;
                let mut present = HashSet::new();
                for (i, &hit) in image.hit.iter().enumerate() {
                    if let Some(&owner) = image.owners.get(hit as usize) {
                        present.insert(owner);
                        if id == owner {
                            bounds.extend_with(pos2((i % width) as f32 * dx, (i / width) as f32 * dy));
                        }
                    }
                }
                visible.extend(present);
            }
            self.plan = Some(Plan { drawing: source, id, bounds, visible });
        }
        let p = self.plan.as_ref()?;
        if !p.bounds.is_finite() {
            return None;
        }
        let pos = |at: Pos2| place.pos((at.x, at.y));
        Some((Rect::from_min_max(pos(p.bounds.min), pos(p.bounds.max)), &p.visible))
    }

    fn in_space(&mut self, app: &BimApp, model: &Arc<Model>, id: Id, direct: &[Link]) -> Option<(Rect, &BTreeSet<Id>)> {
        let view = app.layer_id();
        let (scene, caps) = app.orbit.selection_scene(model, view)?;
        let current = self.scene.as_ref().is_some_and(|s| {
            s.id == id
                && s.view == view
                && s.model.ptr_eq(&Arc::downgrade(model))
                && s.scene.ptr_eq(&Arc::downgrade(&scene))
                && match (&s.caps, &caps) {
                    (None, None) => true,
                    (Some(a), Some(b)) => a.ptr_eq(&Arc::downgrade(b)),
                    _ => false,
                }
        });
        if !current {
            let look = Look::of_3d_view(model, view);
            let cut = look.section_box();
            let wanted: HashSet<_> = direct.iter().map(|l| other(id, l)).chain([id]).collect();
            let mut visible = BTreeSet::new();
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            let mut include = |owner: Id, tri: [P3; 3]| {
                visible.insert(owner);
                if owner == id {
                    for p in tri {
                        for k in 0..3 {
                            lo[k] = lo[k].min(p[k]);
                            hi[k] = hi[k].max(p[k]);
                        }
                    }
                }
            };
            for (scene, span) in scene.runs().filter(|(_, s)| wanted.contains(&s.id) && look.shows(s.id)) {
                for i in span.at.clone() {
                    let Some(tri) = scene.tris.get(i) else { continue };
                    if tri.seen_in(&look) && cut.is_none_or(|b| crate::find_select::reaches(tri.p, b)) {
                        include(span.id, tri.p);
                        if span.id != id {
                            break;
                        }
                    }
                }
            }
            if let Some(caps) = &caps
                && let Some((a, b)) = cut
            {
                for tri in caps.tris.iter().filter(|t| wanted.contains(&t.owner) && look.shows(t.owner)) {
                    include(tri.owner, tri.p);
                }
                for k in 0..3 {
                    lo[k] = lo[k].max(a[k]);
                    hi[k] = hi[k].min(b[k]);
                }
            }
            self.scene = Some(Spatial {
                model: Arc::downgrade(model),
                scene: Arc::downgrade(&scene),
                caps: caps.as_ref().map(Arc::downgrade),
                view,
                id,
                bounds: [lo, hi],
                visible,
            });
        }
        let spatial = self.scene.as_ref()?;
        if !spatial.visible.contains(&id) {
            return None;
        }
        let mut r = Rect::NOTHING;
        for i in 0usize..8 {
            let corner = std::array::from_fn(|k| spatial.bounds[(i >> k) & 1][k]);
            r.extend_with(app.screen3(corner));
        }
        Some((r, &spatial.visible))
    }

    pub(super) fn show(&mut self, app: &mut BimApp, ctx: &Context, id: Id, direct: &[Link]) -> Vec<Id> {
        let visible = app.view_model();
        let clip = if app.sheet == Sheet::View3D { app.orbit.rect } else { app.canvas.rect };
        let placement = match app.sheet {
            Sheet::Plan(level) | Sheet::Ceiling(level) => self.on_plan(app, &visible, level, id),
            Sheet::View3D => self.in_space(app, &visible, id, direct),
            Sheet::Section(section) => {
                app.cut.solid_frame(&visible, section).and_then(|(d, place, image)| self.on_drawing(d, place, image, id))
            }
            _ => None,
        };
        let Some((bounds, drawn)) = placement else { return vec![] };
        if !bounds.is_finite() || !clip.intersects(bounds) || clip.width() < 32. || clip.height() < 32. {
            return vec![];
        }
        let at = (bounds.right_top() + vec2(5., -25.)).clamp(clip.min + vec2(2., 2.), clip.max - vec2(28., 28.));
        let peers = || direct.iter().map(|l| other(id, l)).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>();
        let mut lit = Vec::new();
        Area::new(egui::Id::new(("solid-links", id))).order(Order::Middle).fixed_pos(at).movable(false).fade_in(false).show(ctx, |ui| {
            let r = ui.add(Button::new("").min_size(vec2(25., 25.)).fill(Color32::from_rgb(44, 118, 180)));
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, t(msg!("Connections"))));
            let c = r.rect.center();
            let p = ui.painter_at(r.rect);
            let a = c - vec2(3.5, 2.5);
            let b = c + vec2(3.5, 2.5);
            for q in [a, b] {
                p.circle_stroke(q, 5., Stroke::new(1.8, Color32::WHITE));
            }
            if r.hovered() {
                lit = peers();
            }
            Popup::menu(&r).show(|ui| {
                ui.set_min_width(260.);
                let can_remove = direct.iter().all(|l| unlocked(app, l.target));
                ui.horizontal(|ui| {
                    if remove(ui, msg!("Remove connections"), can_remove) {
                        app.run("solid_operation", json!({"action":"remove","ids":[id]}));
                        ui.close();
                    }
                    if ui.strong(t(msg!("Solid Element Operations"))).hovered() {
                        lit = peers();
                    }
                });
                ui.separator();
                ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                    for l in direct {
                        let peer = other(id, l);
                        let Some(e) = app.session.model.elements.get(peer) else { continue };
                        let role = if id == l.target { msg!("Operator") } else { msg!("Target") };
                        let label = format!("{} · {} #{}", t(role), category(e.category(), false), peer);
                        let mut text = RichText::new(label);
                        if !drawn.contains(&peer) {
                            text = text.italics();
                        }
                        ui.horizontal(|ui| {
                            let row = ui.selectable_label(false, text).on_hover_text(format!(
                                "{} · {}",
                                t(name(l.operation)),
                                t(surface_name(l.surface))
                            ));
                            if row.hovered() {
                                lit = vec![peer];
                            }
                            if row.clicked() {
                                select(app, vec![peer], false);
                                ui.close();
                            }
                            if remove(ui, msg!("Remove connection"), unlocked(app, l.target)) {
                                app.run(
                                    "solid_operation",
                                    json!({"action":"remove","targets":[l.target],"operators":[l.operator],"operation":l.operation}),
                                );
                                ui.close();
                            }
                        });
                    }
                });
            });
            r.on_hover_text(t(msg!("Connections")));
        });
        lit
    }
}

fn remove(ui: &mut Ui, label: &'static str, enabled: bool) -> bool {
    let r = ui.add_enabled(enabled, Button::new("×").min_size(vec2(22., 20.)));
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, t(label)));
    r.on_hover_text(t(label)).clicked()
}
