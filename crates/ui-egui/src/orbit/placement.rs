//! Move a hosted opening on its wall or a building element on a horizontal plane.
use super::*;
use openarchistudio_core::engine::Session;
use openarchistudio_core::model::{Element, Opening};
use openarchistudio_core::object::{InputRole, grips::OpeningGrip};
use openarchistudio_core::walls::{self};
use std::time::{Duration, Instant};

/// Read the object's dimensions once from the immutable drag snapshot.
fn corners(model: &Model, id: Id) -> Option<[P3; 4]> {
    let e @ (Element::Window(w) | Element::Door(w)) = model.elements.get(id)? else { return None };
    let size = model.opening_type(e)?;
    let frame = model.opening_placement(w)?;
    let half = size.width / 2.;
    Some(
        [(-half, 0.), (half, 0.), (half, size.height), (-half, size.height)]
            .map(|(x, z)| std::array::from_fn(|i| frame.origin[i] + x * frame.axes[0][i] + z * frame.axes[2][i])),
    )
}

fn window_ring(points: Option<[P3; 4]>, by: P3, screen: impl Fn(P3) -> Pos2) -> Option<[Pos2; 4]> {
    let ring = points?.map(|q| screen(std::array::from_fn(|i| q[i] + by[i])));
    ring.iter().all(|p| p.is_finite()).then_some(ring)
}

pub(super) fn selected_window(p: &egui::Painter, model: &Model, id: Id, screen: impl Fn(P3) -> Pos2, visible: impl Fn(Pos2) -> bool) {
    let Some(Element::Window(w)) = model.elements.get(id) else { return };
    let Some(ring) = window_ring(corners(model, id), [0.; 3], screen) else { return };
    let center = ring[0].lerp(ring[2], 0.5);
    // The picker accounts for intervening geometry, hidden elements and the section box.
    if !std::iter::once(center).chain(ring.map(|corner| corner.lerp(center, 0.12))).any(|at| p.clip_rect().contains(at) && visible(at)) {
        return;
    }
    let dark = egui::Color32::from_rgb(27, 36, 48);
    for (width, color) in [(5.0, dark), (2.0, egui::Color32::WHITE)] {
        p.add(egui::Shape::closed_line(ring.to_vec(), Stroke::new(width, color)));
    }
    let mark = w.mark.trim();
    let label = if mark.is_empty() { t("Window").to_owned() } else { format!("{} {}", t("Window"), mark) };
    let text = p.layout_no_wrap(label, egui::FontId::proportional(13.0), egui::Color32::WHITE);
    let size = text.size() + vec2(12.0, 6.0);
    let head = ring[2].lerp(ring[3], 0.5);
    let bounds = p.clip_rect();
    let left = (head.x - size.x * 0.5).clamp(bounds.left(), (bounds.right() - size.x).max(bounds.left()));
    let top = (head.y - size.y - 3.0).clamp(bounds.top(), (bounds.bottom() - size.y).max(bounds.top()));
    let badge = Rect::from_min_size(egui::pos2(left, top), size);
    p.rect_filled(badge, 3.0, dark);
    p.galley(badge.min + vec2(6.0, 3.0), text, egui::Color32::WHITE);
}

#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Jamb(f64),
    Head,
    Sill,
}

/// Ring indices from sill to head in the wall's coordinates. The hand
/// and facing of the inserted leaf do not reverse the wall's axis.
fn jamb(side: f64) -> [usize; 2] {
    if side < 0. { [0, 3] } else { [1, 2] }
}

#[derive(Clone)]
struct SizeHandle {
    at: P3,
    edge: Edge,
    grip: OpeningGrip,
}

/// Separate from the normal move points. Keep the resolved input and
/// clearance until selection or model changes, even while the view orbits.
pub(super) struct SizeControls {
    base: std::sync::Weak<Model>,
    id: Id,
    ring: [P3; 4],
    axis: P2,
    up: P3,
    handles: Vec<SizeHandle>,
}

impl SizeControls {
    pub(super) fn new(model: &Arc<Model>, id: Id) -> Option<Self> {
        let (Element::Door(o) | Element::Window(o)) = model.elements.get(id)? else { return None };
        if model.wall(o.host)?.arc != 0. {
            return None;
        }
        let ring = corners(model, id)?;
        let middle = |a: usize, b: usize| std::array::from_fn(|i| (ring[a][i] + ring[b][i]) * 0.5);
        let [x, _, up] = model.opening_placement(o)?.axes;
        let mut handles = Vec::new();
        for side in [-1., 1.] {
            if let Some(grip) = model.opening_jamb_grip(id, side) {
                let [bottom, top] = jamb(side);
                handles.push(SizeHandle { at: middle(bottom, top), edge: Edge::Jamb(side), grip });
            }
        }
        if let Some(grip) = model.opening_grip(id, InputRole::Height) {
            for at in [ring[0], middle(0, 1), ring[1]] {
                handles.push(SizeHandle { at, edge: Edge::Sill, grip: grip.clone() });
            }
            handles.push(SizeHandle { at: middle(2, 3), edge: Edge::Head, grip });
        }
        (!handles.is_empty()).then_some(Self { base: Arc::downgrade(model), id, ring, axis: P2(x[0], x[1]), up, handles })
    }

    pub(super) fn matches(&self, model: &Arc<Model>, id: Option<Id>) -> bool {
        id == Some(self.id) && self.base.as_ptr() == Arc::as_ptr(model)
    }

    fn nearest(&self, at: Pos2, screen: impl Fn(P3) -> Pos2) -> Option<&SizeHandle> {
        self.handles
            .iter()
            .map(|h| (h, screen(h.at).distance(at)))
            .filter(|(_, d)| *d <= 8.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(h, _)| h)
    }

    pub(super) fn paint(&self, painter: &egui::Painter, hover: Option<Pos2>, screen: impl Fn(P3) -> Pos2, outline: bool) {
        if outline {
            let Some(ring) = window_ring(Some(self.ring), [0.; 3], &screen) else { return };
            painter.add(egui::Shape::closed_line(ring.to_vec(), Stroke::new(2., pal().accent)));
        }
        let hot = hover.and_then(|at| self.nearest(at, &screen));
        if hot.is_some() {
            painter.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        for handle in &self.handles {
            let at = screen(handle.at);
            if !at.is_finite() || !painter.clip_rect().contains(at) {
                continue;
            }
            let size = if hot.is_some_and(|h| std::ptr::eq(h, handle)) { 14. } else { 10. };
            let r = Rect::from_center_size(at, vec2(size, size));
            painter.rect_filled(r, 2., egui::Color32::WHITE);
            painter.rect_filled(r.shrink(2.), 1., pal().accent);
        }
    }

    pub(super) fn begin(
        &self,
        at: Pos2,
        screen: impl Fn(P3) -> Pos2,
        cam: &Camera,
        pixel: (f64, f64),
        by_click: bool,
    ) -> Option<PlacementDrag> {
        let handle = self.nearest(at, screen)?;
        // Start at the actual press, which can be several pixels off-centre.
        let grab = cam.on(pixel, handle.at, self.normal())?;
        self.stretch(handle, grab, by_click)
    }

    fn normal(&self) -> P3 {
        [-self.axis.1, self.axis.0, self.axis.1 * self.up[0] - self.axis.0 * self.up[1]]
    }

    fn stretch(&self, handle: &SizeHandle, grab: P3, by_click: bool) -> Option<PlacementDrag> {
        let resize = Resize { handle: handle.clone(), normal: self.normal(), up: self.up, ring: self.ring };
        let mut drag = PlacementDrag::new(&self.base.upgrade()?, self.id, Picked::Resize(Box::new(resize)), grab, self.axis);
        drag.by_click = by_click;
        Some(drag)
    }

    /// Switch operations at the original pick, without applying the pending
    /// displacement. At a corner, stretch the jamb on that side of the opening.
    pub(super) fn panel(&self, ui: &Ui, bounds: Rect, drag: &mut PlacementDrag, screen: impl Fn(P3) -> Pos2) {
        if !drag.by_click || !self.matches(&drag.base, Some(drag.id)) {
            return;
        }
        let current = match &drag.picked {
            Picked::Window { .. } => None,
            Picked::Resize(size) => Some(size.handle.edge),
            _ => return,
        };
        let at = screen(drag.grab);
        if !bounds.contains(at) {
            return;
        }
        let side = self.handles.iter().filter(|h| matches!(h.edge, Edge::Jamb(_))).min_by(|a, b| {
            let distance = |h: &SizeHandle| P2(h.at[0] - drag.grab[0], h.at[1] - drag.grab[1]).dot(self.axis).abs();
            distance(a).total_cmp(&distance(b))
        });
        // Keep the original pick even when switching to Move or Width and back.
        let edge = if drag.grab[2] < (self.ring[0][2] + self.ring[2][2]) * 0.5 { Edge::Sill } else { Edge::Head };
        let vertical = self.handles.iter().find(|h| h.edge == edge);
        let corner = at + vec2(if at.x + 126. > bounds.right() { -122. } else { 18. }, if at.y < bounds.top() + 56. { 22. } else { -54. });
        let mut next = None;
        egui::Area::new(egui::Id::new("opening-panel")).order(egui::Order::Middle).constrain_to(bounds).fixed_pos(corner).show(
            ui.ctx(),
            |ui| {
                egui::Frame::popup(ui.style()).inner_margin(3).fill(pal().surface).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 1.;
                        if crate::archicad::mode_button(ui, Icon::Move, msg!("Move"), current.is_none()) && current.is_some() {
                            next = PlacementDrag::from_anchor(&drag.base, drag.id, drag.grab);
                        }
                        for (handle, axis, label) in [(side, vec2(1., 0.), msg!("Width")), (vertical, vec2(0., 1.), msg!("Height"))] {
                            let Some(handle) = handle else { continue };
                            let active = current == Some(handle.edge);
                            let response = crate::archicad::mode_response_with(ui, label, active, |ui, at| {
                                let ink = Stroke::new(1.6, pal().text);
                                let wing = vec2(-axis.y, axis.x) * 3.5;
                                ui.painter().line_segment([at - axis * 8., at + axis * 8.], ink);
                                for d in [axis, -axis] {
                                    let base = at + d * 4.5;
                                    ui.painter().line_segment([base + wing, at + d * 8.], ink);
                                    ui.painter().line_segment([base - wing, at + d * 8.], ink);
                                }
                            });
                            if response.clicked() && !active {
                                next = self.stretch(handle, drag.grab, true);
                            }
                        }
                    });
                });
            },
        );
        if let Some(next) = next {
            *drag = next;
            ui.ctx().request_repaint();
        }
    }
}

impl Orbit {
    pub(super) fn paint_placement(&mut self, ui: &Ui, p: &egui::Painter, rect: Rect) {
        let (Some(drag), Some(cam)) = (&mut self.placement_drag, self.camera) else { return };
        let screen = |q| on_screen(&cam, rect, self.ppp, q);
        if let Some((_, _, anchors)) = &self.move_points
            && let Some(sizes) = &anchors.sizes
        {
            sizes.panel(ui, rect, drag, screen);
        }
        drag.outline(p, screen);
    }
}

struct Resize {
    handle: SizeHandle,
    normal: P3,
    up: P3,
    ring: [P3; 4],
}

impl Resize {
    fn displacement(&self, grab: P3, axis: P2, cam: &Camera, pixel: (f64, f64)) -> Option<P2> {
        let p = cam.on(pixel, grab, self.normal)?;
        let change = match self.handle.edge {
            Edge::Jamb(sign) => sign * P2(p[0] - grab[0], p[1] - grab[1]).dot(axis),
            Edge::Head => p[2] - grab[2],
            Edge::Sill => grab[2] - p[2],
        };
        let size = self.handle.grip.resized(change);
        size.is_finite().then_some(P2(size - self.handle.grip.value, 0.))
    }

    fn outline(&self, painter: &egui::Painter, screen: impl Fn(P3) -> Pos2, axis: P2, change: f64, ink: egui::Color32, model: &Model) {
        let mut ring = self.ring;
        let (label, at) = match self.handle.edge {
            Edge::Jamb(side) => {
                let moving = jamb(side);
                for i in moving {
                    ring[i][0] += side * axis.0 * change;
                    ring[i][1] += side * axis.1 * change;
                }
                (t("Width"), ring[moving[1]])
            }
            Edge::Head | Edge::Sill => {
                let (moving, dz) = if self.handle.edge == Edge::Head { ([2, 3], change) } else { ([0, 1], -change) };
                for j in moving {
                    ring[j] = std::array::from_fn(|i| ring[j][i] + dz * self.up[i]);
                }
                (t("Height"), ring[moving[0]])
            }
        };
        if let Some(path) = window_ring(Some(ring), [0.; 3], &screen) {
            painter.add(egui::Shape::closed_line(path.to_vec(), Stroke::new(2., ink)));
            let size = model.with_unit(self.handle.grip.value + change);
            crate::canvas::tag(painter, screen(at) + vec2(8., -6.), egui::Align2::LEFT_BOTTOM, format!("{label} · {size}"));
        }
    }
}

enum Picked {
    Window { offset: f64, sill: f64, points: Option<[P3; 4]>, deferred: bool },
    Resize(Box<Resize>),
    Wall { joined_end: bool },
    Free,
    Member(Vec<Vec<P3>>),
}

impl Picked {
    fn opening(base: &Model, id: Id, w: &Opening) -> Self {
        Self::Window { offset: w.offset, sill: w.sill, points: corners(base, id), deferred: crate::heavy_move(base) || w.object.is_some() }
    }
}

type Preview = Result<Arc<Model>, String>;

/// Keep the check tied to the exact snapshot sent to the worker. Commands
/// still validate their edits, including collisions with hidden neighbours.
struct Trial {
    base: Arc<Model>,
    checked: bool,
}

impl Trial {
    fn new(app: &BimApp, base: &Arc<Model>) -> Self {
        Self { base: Arc::clone(base), checked: app.checked_view(base) }
    }

    fn session(&self) -> Session {
        let mut trial = Session::from_model(Arc::clone(&self.base));
        if self.checked {
            trial.reset_shared(Arc::clone(&self.base), None);
        }
        trial
    }

    fn run(&self, command: &str, params: &serde_json::Value) -> Preview {
        let mut trial = self.session();
        trial.execute(command, params).map(|_| trial.model)
    }
}

pub(crate) struct PlacementDrag {
    pub(super) base: Arc<Model>,
    pub(super) id: Id,
    picked: Picked,
    pub(super) by_click: bool,
    grab: P3,
    axis: P2,
    shift: bool,
    // Idle frames share the same validated snapshot with the scene worker.
    delta: Option<P2>,
    preview: Preview,
    // Keep the last checked cut while the pointer moves. The ring and
    // commit always use the current displacement, independently of this job.
    due: Option<Instant>,
    worker: Option<crate::view_worker::Latest<serde_json::Value, Preview>>,
}

impl PlacementDrag {
    fn new(base: &Arc<Model>, id: Id, picked: Picked, grab: P3, axis: P2) -> Self {
        Self {
            base: Arc::clone(base),
            id,
            picked,
            by_click: false,
            grab,
            axis,
            shift: false,
            delta: Some(P2(0.0, 0.0)),
            preview: Ok(Arc::clone(base)),
            due: None,
            worker: None,
        }
    }

    pub(super) fn from_surface(base: &Arc<Model>, hit: Surface, cam: &Camera, pixel: (f64, f64)) -> Option<Self> {
        let w = match base.elements.get(hit.id)? {
            Element::Window(w) | Element::Door(w) => w,
            Element::Wall(_) => {
                cam.on_plane(pixel, hit.at[2])?;
                return Self::wall(base, hit.id, hit.at);
            }
            Element::Floor(_) | Element::Beam(_) | Element::Column(_) | Element::StructuralColumn(_) => {
                cam.on_plane(pixel, hit.at[2])?;
                return Some(Self::new(base, hit.id, Self::member(base, hit.id)?, hit.at, P2(0., 0.)));
            }
            _ => return None,
        };
        let wall = base.wall(w.host)?;
        let axis = (wall.end - wall.start).unit();
        if wall.arc != 0.0 {
            return None;
        }
        cam.on(pixel, hit.at, [-axis.1, axis.0, 0.0])?;
        Some(Self::new(base, hit.id, Picked::opening(base, hit.id, w), hit.at, axis))
    }

    pub(super) fn wall(base: &Arc<Model>, id: Id, grab: P3) -> Option<Self> {
        let w = base.wall(id)?;
        let axis = (w.end - w.start).unit();
        // An end that meets an unselected wall constrains the default drag across this wall.
        let ends = [w.start, w.end].map(|p| ([p.0, p.1, p.0, p.1], base.base_z(w), base.top_z(w)));
        let joined_end = w.join
            && base.lookup().walls_near_at(&ends, TOL).into_iter().filter(|other| *other != id).any(|other| {
                base.wall(other).is_some_and(|other| {
                    other.join && walls::stacked(base, w, other) && [w.start, w.end].iter().any(|p| other.axis().distance(*p, 0.0) <= TOL)
                })
            });
        Some(Self::new(base, id, Picked::Wall { joined_end }, grab, axis))
    }

    fn member(base: &Model, id: Id) -> Option<Picked> {
        // Keep only the construction outline through the gesture. No
        // repeated queries for a shaped slab's triangulation on mouse moves.
        let (h, q) = handles::of(base, id).into_iter().find(|(h, _)| matches!(h, Handle::Top | Handle::Place))?;
        let rings = handles::preview(base, id, h, P2(q[0], q[1]), q[2]);
        Some(Picked::Member(rings))
    }

    pub(super) fn from_anchor(base: &Arc<Model>, id: Id, grab: P3) -> Option<Self> {
        let mut drag = match base.elements.get(id)? {
            Element::Window(w) | Element::Door(w) => {
                let axis = (base.wall(w.host)?).axis().tangent(w.offset);
                Self::new(base, id, Picked::opening(base, id, w), grab, axis)
            }
            Element::Wall(_) => Self::wall(base, id, grab)?,
            Element::Floor(_) | Element::Beam(_) | Element::Column(_) | Element::StructuralColumn(_) => {
                Self::new(base, id, Self::member(base, id)?, grab, P2(0., 0.))
            }
            _ => Self::new(base, id, Picked::Free, grab, P2(0., 0.)),
        };
        drag.by_click = true;
        Some(drag)
    }

    fn displacement(&self, cam: &Camera, pixel: (f64, f64)) -> Option<P2> {
        match self.picked {
            Picked::Resize(ref target) => target.displacement(self.grab, self.axis, cam, pixel),
            Picked::Window { .. } => {
                let p = cam.on(pixel, self.grab, [-self.axis.1, self.axis.0, 0.0])?;
                let along = P2(p[0] - self.grab[0], p[1] - self.grab[1]).dot(self.axis);
                let on_floor = matches!(self.base.elements.get(self.id), Some(Element::Door(d)) if d.sill == 0.);
                let rise = if self.shift || on_floor { 0.0 } else { (p[2] - self.grab[2]).round() };
                Some(P2(along.round(), rise))
            }
            Picked::Free | Picked::Member(_) => {
                let p = cam.on_plane(pixel, self.grab[2])?;
                let (x, y) = ((p[0] - self.grab[0]).round(), (p[1] - self.grab[1]).round());
                Some(if !self.shift {
                    P2(x, y)
                } else if x.abs() > y.abs() {
                    P2(x, 0.)
                } else {
                    P2(0., y)
                })
            }
            Picked::Wall { joined_end } => {
                let p = cam.on_plane(pixel, self.grab[2])?;
                let by = P2(p[0] - self.grab[0], p[1] - self.grab[1]);
                let normal = self.axis.perp();
                Some(if self.shift != (joined_end && !self.by_click) {
                    normal * by.dot(normal).round()
                } else {
                    P2(by.0.round(), by.1.round())
                })
            }
        }
    }

    fn command(&self, by: P2) -> (&'static str, serde_json::Value) {
        match self.picked {
            Picked::Resize(ref target) => {
                let grip = &target.handle.grip;
                let size = grip.value + by.0;
                let params = match target.handle.edge {
                    Edge::Jamb(side) => grip.jamb_edit(self.id, side, size),
                    Edge::Head => json!({"id":self.id,"values":{(grip.input.clone()):size}}),
                    Edge::Sill => json!({"id":self.id,"keep_head":true,"values":{(grip.input.clone()):size}}),
                };
                ("object_edit", params)
            }
            Picked::Window { offset, sill, .. } => ("modify", json!({"id": self.id, "offset": offset + by.0, "sill": sill + by.1})),
            Picked::Wall { .. } | Picked::Free | Picked::Member(_) => ("move", json!({"ids": [self.id], "by": [by.0, by.1]})),
        }
    }

    pub(super) fn update(&mut self, cam: &Camera, pixel: (f64, f64), shift: bool, app: &BimApp) {
        self.shift = shift;
        let delta = self.displacement(cam, pixel);
        if delta == self.delta {
            return;
        }
        self.delta = delta;
        if delta.is_some_and(|by| by != P2(0., 0.)) && matches!(self.picked, Picked::Window { deferred: true, .. } | Picked::Resize(_)) {
            // A library opening may evaluate a script and change its host's
            // cut. Do neither for each mouse sample, even in a small project.
            self.due = Some(Instant::now() + Duration::from_millis(90));
            if self.preview.is_err() {
                self.preview = Ok(Arc::clone(&self.base));
            }
            return;
        }
        self.due = None;
        self.worker = None;
        self.preview = match delta {
            None => Err(t("The drag plane is edge-on to this view.").into()),
            Some(P2(0.0, 0.0)) => Ok(Arc::clone(&self.base)),
            // The moving outline is immediate. The exact model is validated on release.
            Some(_)
                if matches!(self.picked, Picked::Member(_))
                    || (crate::heavy_move(&self.base) && !matches!(self.picked, Picked::Window { .. })) =>
            {
                Ok(Arc::clone(&self.base))
            }
            Some(by) => {
                let (cmd, params) = self.command(by);
                Trial::new(app, &self.base).run(cmd, &params)
            }
        };
    }

    pub(super) fn pending(&self) -> bool {
        self.due.is_some() || self.worker.is_some()
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context, app: &BimApp) {
        if let Some(due) = self.due {
            let wait = due.saturating_duration_since(Instant::now());
            if !wait.is_zero() {
                ctx.request_repaint_after(wait);
                return;
            }
            self.due = None;
            let Some((cmd, params)) = self.commit() else { return };
            let worker = self.worker.get_or_insert_with(|| {
                let trial = Trial::new(app, &self.base);
                let wake = ctx.clone();
                crate::view_worker::Latest::new(
                    move |params, cancel| (!cancel.cancelled()).then(|| trial.run(cmd, &params)),
                    move || wake.request_repaint(),
                )
            });
            // Request first: any completion from an earlier stop is stale.
            worker.request(params);
        }
        let Some(worker) = &self.worker else { return };
        if let Some(error) = worker.start().err().or_else(|| worker.take_error()) {
            self.preview = Err(error);
        } else if let Some(preview) = worker.take() {
            self.preview = preview;
        } else {
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
        }
        self.worker = None;
    }

    pub(super) fn stop_trial(&mut self) {
        self.worker = None;
        self.due = None;
        self.preview = Ok(Arc::clone(&self.base));
    }

    pub(super) fn reject(&mut self, error: String) {
        self.stop_trial();
        self.preview = Err(error);
    }

    pub(super) fn translation(&self) -> Option<(Id, [f32; 2])> {
        let P2(x, y) = self.delta?;
        if (x == 0. && y == 0.) || !matches!(self.picked, Picked::Free) || !Arc::ptr_eq(self.preview.as_ref().ok()?, &self.base) {
            return None;
        }
        match self.base.elements.get(self.id)? {
            Element::Component(c) if c.host.is_none() && c.panel.is_none() && c.adaptive.is_none() => Some((self.id, [x as f32, y as f32])),
            _ => None,
        }
    }

    pub(super) fn outline(&self, painter: &egui::Painter, screen: impl Fn(P3) -> Pos2) {
        let Some(by) = self.delta else { return };
        let ink = if self.preview.is_err() { pal().error } else { pal().accent };
        let delta = match self.picked {
            Picked::Resize(ref target) => return target.outline(painter, screen, self.axis, by.0, ink, &self.base),
            Picked::Window { .. } => [by.0 * self.axis.0, by.0 * self.axis.1, by.1],
            _ => [by.0, by.1, 0.],
        };
        let start = screen(self.grab);
        let end = screen(std::array::from_fn(|i| self.grab[i] + delta[i]));
        if self.by_click && start.is_finite() && end.is_finite() {
            painter.extend(egui::Shape::dashed_line(&[start, end], Stroke::new(1.3, ink), 6., 4.));
            painter.circle(end, 4., ink, Stroke::new(1., egui::Color32::WHITE));
            crate::canvas::tag(painter, end + vec2(12., 16.), egui::Align2::LEFT_TOP, self.base.with_unit(by.length()));
        }
        match self.picked {
            Picked::Free | Picked::Resize(_) => {}
            Picked::Member(ref rings) => {
                for ring in rings {
                    let points: Vec<_> = ring.iter().map(|q| screen([q[0] + by.0, q[1] + by.1, q[2]])).collect();
                    if points.len() >= 2 && points.iter().all(|p| p.is_finite()) {
                        painter.add(egui::Shape::closed_line(points, Stroke::new(2., ink)));
                    }
                }
            }
            Picked::Window { sill, points, .. } => {
                if let Some(ring) = window_ring(points, delta, screen) {
                    let at = ring[2];
                    painter.add(egui::Shape::closed_line(ring.to_vec(), Stroke::new(2.0, ink)));
                    let height = self.base.with_unit(sill + by.1);
                    let label = if self.shift { tf("Sill locked: {}", &[&height]) } else { tf("Sill: {}", &[&height]) };
                    crate::canvas::tag(painter, at + vec2(8.0, -6.0), egui::Align2::LEFT_BOTTOM, label);
                }
            }
            Picked::Wall { .. } => {
                // The move command may settle a joined end. Draw the accepted endpoints when available.
                let (m, shift) = match &self.preview {
                    Ok(model) if !Arc::ptr_eq(model, &self.base) => (model, P2(0.0, 0.0)),
                    _ => (&self.base, by),
                };
                let line = handles::location_line(m, self.id).into_iter().map(|p| screen([p[0] + shift.0, p[1] + shift.1, p[2]])).collect();
                painter.add(egui::Shape::line(line, Stroke::new(2.5, ink)));
            }
        }
    }

    pub(super) fn model(&self) -> Result<&Arc<Model>, &String> {
        self.preview.as_ref()
    }

    pub(super) fn commit(&self) -> Option<(&'static str, serde_json::Value)> {
        self.preview.as_ref().ok()?;
        self.delta.filter(|d| *d != P2(0.0, 0.0)).map(|by| self.command(by))
    }
}

pub(super) struct Grips {
    pub id: Id,
    pub source: std::sync::Weak<Model>,
    pub points: Vec<(Handle, P3)>,
    pub raised: std::sync::OnceLock<Vec<Vec<P3>>>,
}

/// Model-space move anchors. Keep size handles independent of click-to-move.
pub(super) struct Anchors {
    pub points: Vec<P3>,
    pub contours: Vec<Vec<P3>>,
    pub sizes: Option<SizeControls>,
}

pub(super) fn anchors(m: &Arc<Model>, scene: &Scene, id: Id) -> Anchors {
    let mut contours: Vec<Vec<P3>> = Vec::new();
    if let Some(Element::Floor(f)) = m.elements.get(id) {
        let plane = m.floor_top(f);
        let at = |q: P2| [q.0, q.1, plane.at(q) + m.shape_height(f, q)];
        for ring in std::iter::once(&f.boundary).chain(f.openings.iter()) {
            contours.push(ring.iter().copied().map(at).collect());
        }
        // Curves are tessellated for display. Only their construction nodes should be clickable.
        let points = if f.sketch.is_empty() {
            // Imported outlines may have extra vertices where a wall or a material
            // changes. Skip subdivisions along a straight run, keeping real turns.
            let mut corners = Vec::new();
            for ring in std::iter::once(&f.boundary).chain(f.openings.iter()) {
                let n = ring.len();
                for (i, &q) in ring.iter().enumerate() {
                    if openarchistudio_core::geom::dist_to_segment(q, ring[(i + n - 1) % n], ring[(i + 1) % n]) > TOL {
                        corners.push(at(q));
                    }
                }
            }
            corners
        } else {
            let mut vertices = Vec::new();
            for line in &f.sketch {
                if let openarchistudio_core::curves::Curve::Poly { points, .. } = &line.curve {
                    vertices.extend(points.iter().copied());
                } else if line.start().dist(line.end()) <= TOL {
                    vertices.push(line.start());
                } else {
                    vertices.extend([line.start(), line.end()]);
                }
            }
            vertices.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
            vertices.dedup();
            vertices.into_iter().map(at).collect()
        };
        return Anchors { points, contours, sizes: None };
    }
    Anchors { points: move_points(m, scene, id), contours, sizes: SizeControls::new(m, id) }
}

fn move_points(m: &Model, scene: &Scene, id: Id) -> Vec<P3> {
    let Some(e) = m.elements.get(id) else { return Vec::new() };
    match e {
        Element::Wall(w) => {
            let axis = w.axis();
            let mut out = Vec::new();
            for s in [0., axis.length()] {
                let q = axis.at(s, 0.);
                out.push([q.0, q.1, walls::base_at(m, w, s)]);
            }
            return out;
        }
        Element::Door(o) | Element::Window(o) => {
            if let (Some(size), Some(frame)) = (m.opening_type(e), m.opening_placement(o)) {
                let mut out = Vec::new();
                for z in [0., size.height] {
                    for x in [-size.width * 0.5, 0., size.width * 0.5] {
                        out.push(std::array::from_fn(|i| frame.origin[i] + x * frame.axes[0][i] + z * frame.axes[2][i]));
                    }
                }
                return out;
            }
        }
        Element::Column(c) | Element::StructuralColumn(c) => {
            let (lo, hi) = m.column_span(e);
            return vec![[c.at.0, c.at.1, lo], [c.at.0, c.at.1, hi]];
        }
        _ => {}
    }
    if let Some(run) = m.run_geom(e) {
        return vec![run.a, run.b, std::array::from_fn(|i| (run.a[i] + run.b[i]) * 0.5)];
    }
    // Imported meshes and free-form objects have no common profile. Their
    // scene bounds and insertion point still provide repeatable pick points.
    let mut out = Vec::new();
    if let Some(&(lo, hi)) = scene.boxes(&[id].into_iter().collect()).get(&id) {
        for a in [lo[0], hi[0]] {
            for b in [lo[1], hi[1]] {
                for z in [lo[2], hi[2]] {
                    out.push([a, b, z]);
                }
            }
        }
        if let Some(q) = m.anchor(id) {
            out.push([q.0, q.1, lo[2]]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_preview_checks_the_exact_project_and_isolated_snapshot() {
        let project = || {
            let mut s = Session::new();
            s.script(include_str!("../tests/window_drag.script")).unwrap();
            s
        };
        let mut app = BimApp::new(project());
        let base = Arc::clone(&app.session.model);
        let id = base.elements.iter().find(|(_, e)| matches!(e, Element::Window(_))).map(|(id, _)| *id).unwrap();
        assert!(Trial::new(&app, &base).session().checked());
        app.selection = vec![id];
        app.selection_in_3d(Some(true));
        let isolated = app.view_model();
        assert!(!Arc::ptr_eq(&isolated, &base));
        let trial = Trial::new(&app, &isolated);
        assert!(trial.session().checked());
        assert!(trial.run("modify", &json!({"id":id,"offset":6200.})).is_err(), "hidden door still blocks the cut");
        let moved = trial.run("modify", &json!({"id":id,"offset":2600.})).unwrap();
        assert!(matches!(moved.elements.get(id), Some(Element::Window(w)) if w.offset == 2600.));
        assert!(matches!(isolated.elements.get(id), Some(Element::Window(w)) if w.offset == 2000.));
        assert!(!Trial::new(&app, &Arc::new((*isolated).clone())).session().checked());

        // Even if a previous view is still cached, a new project's check
        // cannot be reused for either snapshot of the old one.
        app.session = project();
        assert!(app.session.checked());
        for old in [&base, &isolated] {
            assert!(!Trial::new(&app, old).session().checked());
        }
        app.session.model = Arc::new((*app.session.model).clone());
        assert!(!Trial::new(&app, &app.session.model).session().checked());
    }
}
