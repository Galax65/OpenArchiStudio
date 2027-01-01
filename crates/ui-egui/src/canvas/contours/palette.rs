//! Multi-click contours and adjustments to the elevation or extent of a selected part.
use super::*;
use openarchistudio_core::{
    draw as drawing,
    handles::{self, Handle},
    model::Element,
    sketch::SketchLine,
};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Method {
    #[default]
    Polygon,
    Rectangle,
    Rotated,
}

impl Method {
    pub(super) fn buttons(&mut self, ui: &mut Ui) {
        for (mode, icon, name) in [
            (Self::Polygon, Icon::Polyline, msg!("Polygon")),
            (Self::Rectangle, Icon::Rectangle, msg!("Rectangle aligned to view")),
            (Self::Rotated, Icon::RotatedRectangle, msg!("Rotated rectangle")),
        ] {
            if crate::archicad::palette_action(ui, icon, name, *self == mode).clicked() {
                *self = mode;
            }
        }
    }

    fn ring(self, points: &[P2], axis: P2) -> Option<Vec<P2>> {
        let mut corners = points.to_vec();
        match self {
            Self::Polygon => return (points.len() >= 3).then_some(corners),
            Self::Rectangle => {
                let &[a, b] = points else { return None };
                corners.insert(1, a + axis * (b - a).dot(axis));
            }
            Self::Rotated => {}
        }
        let lines = drawing::make(drawing::Shape::RotatedRectangle, &corners, &Default::default(), None)?;
        Some(lines.iter().map(|line| line.start()).collect())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Operation {
    Polygon(bool),
    Handle(Handle),
    Move,
    Size(usize),
    Height,
}

pub(super) fn operations(m: &Model, s: Spot, outline: bool) -> Vec<(Operation, Icon, &'static str)> {
    let mut list = Vec::new();
    if outline {
        list.push((Operation::Polygon(false), Icon::AddPolygon, msg!("Add to polygon")));
        list.push((Operation::Polygon(true), Icon::SubtractPolygon, msg!("Subtract from polygon")));
    }
    if s.tier.is_some() {
        for (h, _) in handles::of(m, s.id) {
            let (icon, label) = match h {
                Handle::Top if matches!(m.elements.get(s.id), Some(Element::Floor(_) | Element::Beam(_))) => {
                    (Icon::StretchTop, msg!("Elevate"))
                }
                Handle::Top => (Icon::StretchTop, msg!("Stretch top")),
                Handle::Base => (Icon::StretchBase, msg!("Stretch base")),
                Handle::Face(0) if matches!(m.elements.get(s.id), Some(Element::Shell(_))) => (Icon::OffsetEdge, msg!("Stretch start")),
                Handle::Face(1) if matches!(m.elements.get(s.id), Some(Element::Shell(_))) => (Icon::OffsetEdge, msg!("Stretch end")),
                Handle::End if matches!(m.elements.get(s.id), Some(Element::Shell(_))) => (Icon::Rotate, msg!("Sweep angle")),
                _ => continue,
            };
            list.push((Operation::Handle(h), icon, label));
        }
    }
    if let Some(Element::Component(c)) = m.elements.get(s.id) {
        let frame = m.component_placement(c);
        let x = P2(frame.axes[0][0], frame.axes[0][1]);
        let grips = m.component_size_handles(s.id);
        for (width, label) in [(true, msg!("Width")), (false, msg!("Depth"))] {
            if let Some((i, _)) = grips
                .iter()
                .enumerate()
                .filter(|(_, g)| (g.outward.dot(x).abs() > 0.5) == width)
                .min_by(|(_, a), (_, b)| a.at.dist(s.shown).total_cmp(&b.at.dist(s.shown)))
            {
                list.push((Operation::Size(i), if width { Icon::OffsetEdge } else { Icon::OffsetAll }, label));
            }
        }
        if s.tier.is_some() && m.component_grip(s.id, "Height").is_some() {
            list.push((Operation::Height, Icon::StretchTop, msg!("Height")));
        }
    }
    list
}

pub(super) struct Gesture {
    pub(super) spot: Spot,
    pub(super) at: Pos2,
    pub(super) operation: Operation,
    model: Arc<Model>,
    key: Id,
    contour: Option<Arc<Contour>>,
    tiers: Arc<Vec<Tier>>,
    points: Vec<P2>,
    to: P2,
    axis: P2,
    rise: f64,
    preview: Option<Result<Vec<SketchLine>, String>>,
}

impl Gesture {
    fn origin(&self) -> [f64; 3] {
        let p = self.spot.shown;
        [p.0, p.1, self.spot.tier.map_or(0., |(_, plane)| plane.at(p))]
    }
    fn handle(&self, h: Handle) -> Option<(P2, f64)> {
        let (_, q) = handles::of(&self.model, self.spot.id).into_iter().find(|(k, _)| *k == h)?;
        Some((P2(q[0], q[1]) + (self.to - self.spot.shown), q[2] + self.rise))
    }
    fn vertical(&self) -> bool {
        matches!(self.operation, Operation::Height) || matches!(self.operation,Operation::Handle(h) if h.vertical())
    }
    fn drawing(&self, method: Method) -> Vec<P2> {
        let mut points = self.points.clone();
        if points.last().is_none_or(|q| q.dist(self.to) > TOL) && (points.len() < 3 || points[0].dist(self.to) > TOL) {
            points.push(self.to);
        }
        method.ring(&points, self.axis).unwrap_or(points)
    }
    fn request(&self, method: Method) -> Option<(&'static str, Value)> {
        let id = self.spot.id;
        let delta = self.to - self.spot.shown;
        match self.operation {
            Operation::Move => (delta.length() > TOL).then(|| ("move", json!({"ids":[id],"by":delta}))),
            Operation::Handle(h) => {
                let (p, z) = self.handle(h)?;
                handles::command(&self.model, id, h, p, z)
            }
            Operation::Height => {
                let g = self.model.component_grip(id, "Height")?;
                let size = g.resized(self.rise);
                (size != g.value).then(|| ("object_edit", json!({"id":id,"values":{(g.input):size}})))
            }
            Operation::Size(i) => {
                let grips = self.model.component_size_handles(id);
                let g = grips.get(i)?;
                let size = g.preview(delta).0;
                (size != g.value).then(|| ("object_edit", json!({"id":id,"values":{(g.input.clone()):size}})))
            }
            Operation::Polygon(cut) => {
                let points = if method == Method::Polygon && self.points.len() >= 3 { self.points.clone() } else { self.drawing(method) };
                (points.len() >= 3)
                    .then(|| ("edit_contour", json!({"id":id,"action":if cut{"subtract_polygon"}else{"add_polygon"},"polygon":points})))
            }
        }
    }
}

impl BimApp {
    pub(super) fn start_gesture(&mut self, key: Id, spot: Spot, at: Pos2, operation: Operation) {
        if !self.selection.contains(&spot.id) {
            self.selection = vec![spot.id];
            self.raise_context();
        }
        self.clear_typed();
        self.status = Status::default();
        let state = &mut self.canvas.contours;
        state.edit = None;
        let model = Arc::clone(&self.session.model);
        let contour = state.of(&model, spot.id);
        let tiers = if spot.tier.is_some() { state.tiers(&model, spot.id) } else { Default::default() };
        state.gesture = Some(Gesture {
            key,
            model,
            contour,
            tiers,
            spot,
            at,
            operation,
            points: vec![],
            to: spot.shown,
            axis: P2(1., 0.),
            rise: 0.,
            preview: None,
        });
    }

    pub(super) fn continue_gesture(&mut self, ui: &Ui, response: &Response, b: &Board, hovered: Option<Id>, mut g: Gesture) -> bool {
        if response.secondary_clicked()
            || !Arc::ptr_eq(&g.model, &self.session.model)
            || g.key != b.key
            || g.spot.tier.is_some() != b.in_space()
        {
            self.canvas.contours.put_away();
            self.clear_typed();
            return true;
        }
        let method = self.canvas.contours.method;
        let click = self.contour_click(response, b);
        let cursor = click.or_else(|| response.hover_pos()).filter(|p| b.rect.contains(*p));
        let shift = ui.input(|i| i.modifiers.shift) || self.constrain;
        if let Some(p) = cursor {
            if g.vertical() {
                if let Shows::Space { cam, ppp } = &b.shows {
                    let px = |p: Pos2| (f64::from((p.x - b.rect.left()) * ppp), f64::from((p.y - b.rect.top()) * ppp));
                    let q = g.origin();
                    if let Some(rise) = cam.along(2, q, px(b.above(q)), px(p)) {
                        g.rise = handles::settled(&g.model, (q[2] + rise).round(), 6. / cam.scale.max(1e-8)) - q[2];
                    }
                }
            } else {
                let mut from = g.spot;
                if let Some(last) = g.points.last() {
                    from.shown = *last;
                }
                if let Some(to) = self.contour_point(&g.model, b, &from, p, shift, hovered) {
                    if g.to != to {
                        g.preview = None;
                    }
                    g.to = to;
                }
            }
        }
        if let Operation::Polygon(cut) = g.operation {
            g.axis = match &b.shows {
                Shows::Plan { view, .. } | Shows::Drawing { view, .. } => (view.mm((100., 0.)) - view.mm((0., 0.))).unit(),
                Shows::Space { cam, .. } => {
                    let right = cam.axes().1;
                    P2(right[0], right[1]).unit()
                }
            };
            if let Some(p) = click {
                let close = method == Method::Polygon && g.points.len() >= 3 && b.at(&g.spot, g.points[0]).distance(p) <= 9.;
                if !close && g.points.last().is_none_or(|q| q.dist(g.to) > TOL) {
                    g.points.push(g.to);
                    g.preview = None;
                }
                if close || method == Method::Rectangle && g.points.len() == 2 || method == Method::Rotated && g.points.len() == 3 {
                    self.finish_gesture(g);
                    return true;
                }
            }
            if g.preview.is_none()
                && !g.points.is_empty()
                && let Some(c) = &g.contour
            {
                let ring = g.drawing(method);
                if ring.len() >= 3 {
                    g.preview = Some(c.combine(&ring, cut));
                }
            }
        } else if click.is_some() {
            self.finish_gesture(g);
            return true;
        }
        self.canvas.contours.gesture = Some(g);
        true
    }

    pub(super) fn finish_gesture(&mut self, mut g: Gesture) {
        if !Arc::ptr_eq(&g.model, &self.session.model) {
            self.canvas.contours.put_away();
            return;
        }
        if !self.typed_length.is_empty() {
            let Some(length) = g.model.units.parse(self.typed_length.trim()).filter(|n| n.is_finite() && n.abs() <= MAX_COORD) else {
                self.canvas.contours.gesture = Some(g);
                return;
            };
            if g.vertical() {
                g.rise = if g.rise < 0. && length > 0. { -length } else { length };
            } else {
                let a = g.points.last().copied().unwrap_or(g.spot.shown);
                g.to = a + (g.to - a).unit() * length;
            }
        }
        let method = self.canvas.contours.method;
        let Some((name, params)) = g.request(method) else {
            if matches!(g.operation, Operation::Polygon(_)) {
                self.canvas.contours.gesture = Some(g);
            } else {
                self.canvas.contours.put_away();
            }
            return;
        };
        self.canvas.contours.put_away();
        self.clear_typed();
        self.apply_plan_edit(name, params);
        if self.status.error && Arc::ptr_eq(&g.model, &self.session.model) {
            if method != Method::Polygon {
                g.points.pop();
            }
            g.preview = None;
            self.canvas.contours.gesture = Some(g);
        }
    }

    pub(super) fn paint_gesture(&self, p: &Painter, b: &Board, g: &Gesture) {
        let accent = canvas_pal().accent;
        let guide = Stroke::new(1., accent);
        let edge = Stroke::new(2., accent);
        let a = b.above(g.origin());
        let shown = |q| b.at(&g.spot, q);
        let mut cursor = shown(g.to);
        let delta = g.to - g.spot.shown;
        let mut length = delta.length();
        let mut title = msg!("Distance");
        let mut from = a;
        let id = g.spot.id;
        let mut angle = None;
        let wire = |ring: &[P2], lo: f64, hi: f64| {
            for z in [lo, hi] {
                b.trace(p, ring.iter().chain(ring.first()).map(|q| [q.0, q.1, z]), edge);
            }
            if b.in_space() {
                for q in ring {
                    b.trace(p, [lo, hi].map(|z| [q.0, q.1, z]).into_iter(), guide);
                }
            }
        };
        if let Some(Element::Component(c)) = g.model.elements.get(id) {
            let grips = g.model.component_size_handles(id);
            let by = if g.operation == Operation::Move { delta } else { P2(0., 0.) };
            let axis = |i: usize| {
                let h = grips.get(i)?;
                let (value, at, _) = h.preview(if g.operation == Operation::Size(i) { delta } else { P2(0., 0.) });
                Some((at + by, h.outward * (value * 0.5)))
            };
            let i = if let Operation::Size(i) = g.operation { i } else { 0 };
            if let Some((at, x)) = axis(i)
                && let Some(j) = grips.iter().position(|h| h.outward.dot(x.unit()).abs() < 0.1)
                && let Some((_, y)) = axis(j)
            {
                let centre = at - x;
                let bottom = g.model.component_placement(c).origin[2];
                let height = g.model.component_grip(id, "Height").map_or(0., |h| h.resized(g.rise));
                wire(&[centre + x + y, centre - x + y, centre - x - y, centre + x - y], bottom, bottom + height);
            }
        }
        match g.operation {
            Operation::Polygon(_) => {
                let method = self.canvas.contours.method;
                let corners = g.drawing(method);
                if let Some(q) = g.points.first() {
                    let mut path: Vec<_> = corners.iter().copied().map(shown).collect();
                    if path.len() > 2 {
                        path.push(path[0]);
                    }
                    if path.len() > 1 {
                        let color = if matches!(g.preview, Some(Err(_))) { pal().error } else { accent };
                        p.add(Shape::dashed_line(&path, Stroke::new(1.5, color), 6., 3.));
                    }
                    p.circle_stroke(shown(*q), 5., edge);
                }
                if let Some(Ok(lines)) = &g.preview {
                    for line in lines {
                        let points = line.points();
                        if g.tiers.is_empty() {
                            p.add(Shape::line(points.iter().copied().map(shown).collect(), edge));
                        } else {
                            for tier in g.tiers.iter() {
                                b.trace(p, points.iter().map(|q| tier.at(*q)), edge);
                            }
                            b.trace(p, g.tiers.iter().map(|tier| tier.at(line.start())), guide);
                        }
                    }
                }
                if let Some(last) = g.points.last() {
                    length = last.dist(g.to);
                    from = shown(*last);
                    angle = Some(degrees(snap::ruler(*last, g.to).angle));
                    if let [a, b] = g.points.as_slice()
                        && method == Method::Rotated
                    {
                        length = (*b - *a).unit().cross(g.to - *b).abs();
                        title = msg!("Width");
                    }
                } else {
                    return;
                }
            }
            Operation::Handle(h) => {
                let Some((to, z)) = g.handle(h) else { return };
                if h.vertical() {
                    let mut q = g.origin();
                    q[2] += g.rise;
                    cursor = b.above(q);
                    length = g.rise;
                }
                let rings = handles::preview(&g.model, id, h, to, z);
                if let Some(w) = g.model.wall(id) {
                    let lo = if h == Handle::Base { z } else { g.model.base_z(w) };
                    let hi = if h == Handle::Top { z } else { g.model.top_z(w) };
                    wire(&walls::outline(&g.model, id), lo, hi);
                } else {
                    for ring in &rings {
                        let close = ring.len() > 2 && !matches!(g.model.elements.get(id), Some(Element::Shell(_)));
                        b.trace(p, ring.iter().copied().chain(ring.first().copied().filter(|_| close)), edge);
                    }
                    if let [lo, hi] = rings.as_slice()
                        && matches!(g.model.elements.get(id), Some(Element::Column(_) | Element::StructuralColumn(_)))
                    {
                        for (&x, &y) in lo.iter().zip(hi) {
                            b.trace(p, [x, y].into_iter(), guide);
                        }
                    }
                }
            }
            Operation::Size(i) => {
                let grips = g.model.component_size_handles(id);
                let Some(grip) = grips.get(i) else { return };
                let (size, start, end) = grip.preview(delta);
                length = size;
                cursor = shown(start);
                from = shown(end);
                p.line_segment([from, cursor], edge);
                if let Some(Element::Component(c)) = g.model.elements.get(id) {
                    let x = g.model.component_placement(c).axes[0];
                    title = if grip.outward.dot(P2(x[0], x[1])).abs() > 0.5 { msg!("Width") } else { msg!("Depth") };
                }
            }
            Operation::Height => {
                let Some(grip) = g.model.component_grip(id, "Height") else { return };
                length = grip.resized(g.rise);
                title = msg!("Height");
                let mut q = g.origin();
                q[2] += length - grip.value;
                cursor = b.above(q);
                if let Some(Element::Component(c)) = g.model.elements.get(id) {
                    let bottom = g.model.component_placement(c).origin;
                    let top = [bottom[0], bottom[1], bottom[2] + length];
                    b.trace(p, [bottom, top].into_iter(), edge);
                }
            }
            Operation::Move => {
                angle = Some(degrees(snap::ruler(g.spot.shown, g.to).angle));
                if let Some(e @ (Element::Column(_) | Element::StructuralColumn(_))) = g.model.elements.get(id) {
                    let (lo, hi) = g.model.column_span(e);
                    let ring: Vec<_> = g.model.column_outline(e).into_iter().map(|q| q + delta).collect();
                    wire(&ring, lo, hi);
                } else {
                    for h in g.model.component_size_handles(id) {
                        p.line_segment([shown(h.at + delta), shown(h.at + delta - h.outward * h.value)], edge);
                    }
                }
            }
        }
        p.add(Shape::dashed_line(&[from, cursor], guide, 5., 3.));
        p.circle_filled(cursor, 3.5, accent);
        let typed = !self.typed_length.is_empty();
        let value = if typed { self.typed_length.clone() } else { g.model.with_unit(length) };
        let mut fields = vec![(t(title), value.as_str(), typed)];
        if let Some(ref angle) = angle {
            fields.push((t(msg!("Angle")), angle.as_str(), false));
        }
        tracker::draw(p, cursor, &fields, typed.then_some(0), true, [self.canvas.contours.bounds, self.canvas.badge.get()]);
    }
}
