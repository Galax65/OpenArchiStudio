//! Drag a window on its host, or a wall's selected location line over its base plane.
use super::*;
use openarchistudio_core::engine::Session;
use openarchistudio_core::model::{Element, Opening};
use openarchistudio_core::walls::{self};
use std::time::{Duration, Instant};

/// Read the object's dimensions once from the immutable drag snapshot.
fn corners(model: &Model, id: Id) -> Option<[P3; 4]> {
    let e @ (Element::Window(w) | Element::Door(w)) = model.elements.get(id)? else { return None };
    let size = model.opening_type(e)?;
    let (center, axis, z) = model.opening_frame(w)?;
    let left = center - axis * (size.width / 2.0);
    let right = center + axis * (size.width / 2.0);
    let top = z + size.height;
    Some([(left, z), (right, z), (right, top), (left, top)].map(|(xy, z)| [xy.0, xy.1, z]))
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

enum Picked {
    Window { offset: f64, sill: f64, points: Option<[P3; 4]>, deferred: bool },
    Wall { joined_end: bool },
    Free,
}

impl Picked {
    fn opening(base: &Model, id: Id, w: &Opening) -> Self {
        Self::Window { offset: w.offset, sill: w.sill, points: corners(base, id), deferred: crate::heavy_move(base) || w.object.is_some() }
    }
}

type Preview = Result<Arc<Model>, String>;

fn trial(base: &Arc<Model>, command: &str, params: &serde_json::Value) -> Preview {
    let mut trial = Session::new();
    trial.model = Arc::clone(base);
    trial.execute(command, params).map(|_| trial.model)
}

pub(super) struct PlacementDrag {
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

    pub(super) fn window(base: &Arc<Model>, hit: Surface, cam: &Camera, pixel: (f64, f64)) -> Option<Self> {
        let Element::Window(w) = base.elements.get(hit.id)? else { return None };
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

    pub(super) fn from_anchor(base: &Arc<Model>, id: Id, grab: P3) -> Option<Self> {
        let mut drag = match base.elements.get(id)? {
            Element::Window(w) | Element::Door(w) => {
                let axis = (base.wall(w.host)?).axis().tangent(w.offset);
                Self::new(base, id, Picked::opening(base, id, w), grab, axis)
            }
            Element::Wall(_) => Self::wall(base, id, grab)?,
            _ => Self::new(base, id, Picked::Free, grab, P2(0., 0.)),
        };
        drag.by_click = true;
        Some(drag)
    }

    fn displacement(&self, cam: &Camera, pixel: (f64, f64)) -> Option<P2> {
        match self.picked {
            Picked::Window { .. } => {
                let p = cam.on(pixel, self.grab, [-self.axis.1, self.axis.0, 0.0])?;
                let along = P2(p[0] - self.grab[0], p[1] - self.grab[1]).dot(self.axis);
                let on_floor = self.by_click && matches!(self.base.elements.get(self.id), Some(Element::Door(d)) if d.sill == 0.);
                let rise = if self.shift || on_floor { 0.0 } else { (p[2] - self.grab[2]).round() };
                Some(P2(along.round(), rise))
            }
            Picked::Free => {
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
            Picked::Window { offset, sill, .. } => ("modify", json!({"id": self.id, "offset": offset + by.0, "sill": sill + by.1})),
            Picked::Wall { .. } | Picked::Free => ("move", json!({"ids": [self.id], "by": [by.0, by.1]})),
        }
    }

    pub(super) fn update(&mut self, cam: &Camera, pixel: (f64, f64), shift: bool) {
        self.shift = shift;
        let delta = self.displacement(cam, pixel);
        if delta == self.delta {
            return;
        }
        self.delta = delta;
        if delta.is_some_and(|by| by != P2(0., 0.)) && matches!(self.picked, Picked::Window { deferred: true, .. }) {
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
            Some(_) if crate::heavy_move(&self.base) && !matches!(self.picked, Picked::Window { .. }) => Ok(Arc::clone(&self.base)),
            Some(by) => {
                let (cmd, params) = self.command(by);
                trial(&self.base, cmd, &params)
            }
        };
    }

    pub(super) fn pending(&self) -> bool {
        self.due.is_some() || self.worker.is_some()
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        if let Some(due) = self.due {
            let wait = due.saturating_duration_since(Instant::now());
            if !wait.is_zero() {
                ctx.request_repaint_after(wait);
                return;
            }
            self.due = None;
            let Some((cmd, params)) = self.commit() else { return };
            let base = Arc::clone(&self.base);
            let wake = ctx.clone();
            let worker = self.worker.get_or_insert_with(|| {
                crate::view_worker::Latest::new(
                    move |params, cancel| (!cancel.cancelled()).then(|| trial(&base, cmd, &params)),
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

    pub(super) fn reject(&mut self, error: String) {
        self.worker = None;
        self.due = None;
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
            Picked::Free => {}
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

/// Model-space move anchors. Keep size handles independent of click-to-move.
pub(super) struct Anchors {
    pub points: Vec<P3>,
    pub contours: Vec<Vec<P3>>,
}

pub(super) fn anchors(m: &Model, scene: &Scene, id: Id) -> Anchors {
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
        return Anchors { points, contours };
    }
    Anchors { points: move_points(m, scene, id), contours }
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
