//! A selected morph edited in the 3D view by its faces, edges and points, as Archicad's pet palette does. The panel comes up where the
//! pointer rests by a part; a click on the part, or on one of the panel's icons, begins an edit that follows the pointer with no button
//! held; the icons change what the edit does; the next click, or a typed number and Enter, ends it. What it makes is `edit_morph`'s:
//! the edges shown while it goes on are of the morph the same parameters make (`morph_edited`), and no scene is made for them.
use super::*;
use openarchistudio_core::model::{MAX_COORD, Morph};
use openarchistudio_core::morph_edited;
use openarchistudio_core::polyhedron::EdgeKind;
use openarchistudio_core::view3d::{add, cross, dot, mul, sub, unit};
use serde_json::Value;

/// How near a point and an edge is the pointer's, points on the screen.
const NODE: f32 = 9.;
const EDGE: f32 = 7.;
/// As the plan's panel (`canvas/contours.rs`): how long the pointer rests before the panel comes up and is away before it goes, seconds,
/// how near the panel isn't away, how far an edit's pointer gets before the panel comes along, and how still a double click is.
const REST: f64 = 0.15;
const LEAVE: f64 = 0.4;
const BESIDE: f32 = 26.;
const TETHER: f32 = 110.;
const STILL: f32 = 4.;
/// The largest body whose parts are looked for under the pointer, faces.
const MOST: usize = 20_000;
/// How many of the nearest points and edges are looked at for one that nothing hides.
const TRIED: usize = 8;

/// A face, an edge or a point of a body, by the numbers `morph_body` gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Face(usize),
    Edge([u32; 2]),
    Node(u32),
}

/// A part of a morph, and the place on it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    id: Id,
    part: Part,
    at: P3,
}

/// What the panel does to a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Push,
    Move,
    Offset,
    Bulge,
    Tube,
    Draw,
    Remove,
    Round,
    Cut,
    Insert,
    Curve,
    Show(EdgeKind),
}

impl Act {
    /// What a part can have done to it; the first is what a click on it begins.
    fn of(part: Part, kind: EdgeKind) -> Vec<Act> {
        match part {
            Part::Face(_) => vec![Act::Push, Act::Move, Act::Offset, Act::Bulge, Act::Tube, Act::Draw, Act::Remove],
            Part::Edge(_) => {
                let kinds = [EdgeKind::Hard, EdgeKind::Soft, EdgeKind::Hidden].into_iter().filter(|k| *k != kind).map(Act::Show);
                [Act::Move, Act::Round, Act::Cut, Act::Curve, Act::Insert].into_iter().chain(kinds).collect()
            }
            Part::Node(_) => vec![Act::Move, Act::Remove],
        }
    }

    /// Done as soon as it is picked: it takes no point.
    fn at_once(self) -> bool {
        matches!(self, Act::Remove | Act::Insert | Act::Show(_))
    }

    /// Whether each click is a point of a line, which Enter or a second click on its last ends.
    fn takes_line(self) -> bool {
        matches!(self, Act::Tube | Act::Draw)
    }

    fn icon(self) -> (Icon, &'static str) {
        match self {
            Act::Push => (Icon::Extrusion, msg!("Push or pull the face")),
            Act::Move => (Icon::MoveNode, msg!("Move this part")),
            Act::Offset => (Icon::OffsetAll, msg!("Offset the face's edges")),
            Act::Bulge => (Icon::Mass, msg!("Bulge the face")),
            Act::Tube => (Icon::Sweep, msg!("Carry the face along a line")),
            Act::Draw => (Icon::AddSplitLine, msg!("Draw on the face")),
            Act::Remove => (Icon::DeleteVertex, msg!("Remove this part")),
            Act::Round => (Icon::Fillet, msg!("Round the edge")),
            Act::Cut => (Icon::Chamfer, msg!("Cut the edge")),
            Act::Insert => (Icon::AddVertex, msg!("Insert node")),
            Act::Curve => (Icon::CurveEdge, msg!("Curve edge")),
            Act::Show(EdgeKind::Hard) => (Icon::Line, msg!("Hard edge")),
            Act::Show(EdgeKind::Soft) => (Icon::ReferenceLine, msg!("Soft edge")),
            Act::Show(EdgeKind::Hidden) => (Icon::TempHide, msg!("Hidden edge")),
        }
    }
}

/// An edit begun: it goes where the pointer does until it is ended.
struct Edit {
    spot: Spot,
    act: Act,
    /// Every edge of the body, for a rounding or a cut.
    all: bool,
    /// The model it is of: another takes it from under the pointer.
    of: Arc<Model>,
    /// Where on the screen it began.
    from: Pos2,
    /// Where the pointer has it, and by how much, signed for what goes both ways.
    to: P3,
    by: f64,
    /// The points clicked of a line.
    line: Vec<P3>,
    /// What it would make: the command's parameters and the morph's edges, each with whether it shows, or why it can't.
    params: Option<Value>,
    made: Result<Vec<(P3, P3, bool)>, String>,
}

/// The panel by a part the pointer rested at, and where it is on the screen.
struct Panel {
    spot: Spot,
    at: Pos2,
}

#[derive(Default)]
pub(crate) struct Shaping {
    /// What the pointer is by, and since when.
    rest: Option<(Spot, f64)>,
    panel: Option<Panel>,
    /// Since when the pointer has been away from the panel.
    away: Option<f64>,
    edit: Option<Edit>,
    bounds: Option<Rect>,
    /// What was last done to a face, an edge and a point, which the next click does first.
    last: [Option<Act>; 3],
}

impl Shaping {
    fn put_away(&mut self) {
        (self.rest, self.panel, self.away) = (None, None, None);
    }

    pub(crate) fn editing(&self) -> bool {
        self.edit.is_some()
    }

    /// The edit under way let go, with nothing changed; whether there was one.
    pub(crate) fn cancel(&mut self) -> bool {
        self.put_away();
        self.edit.take().is_some()
    }
}

/// Which of [`Shaping::last`] a part's is.
fn slot(part: Part) -> usize {
    match part {
        Part::Face(_) => 0,
        Part::Edge(_) => 1,
        Part::Node(_) => 2,
    }
}

/// The body's own way `d` in the model.
fn turned(s: &Morph, m: &Model, d: P3) -> P3 {
    let frame = s.frame(m);
    sub(frame.place(d), frame.origin)
}

/// The points of the line from `a` to `b` nearest `q`.
fn nearest(q: P3, a: P3, b: P3) -> P3 {
    let way = sub(b, a);
    let t = dot(sub(q, a), way) / dot(way, way).max(1e-12);
    add(a, mul(way, t.clamp(0., 1.)))
}

/// How far along `way` from `at` the line of sight at pixel `px` comes nearest that line; none looking along it.
fn along(cam: &Camera, px: (f64, f64), at: P3, way: P3) -> Option<f64> {
    let q = cam.unproject(px);
    let sight = unit(cam.toward(q));
    let w = sub(at, q);
    let b = dot(way, sight);
    let off = 1. - b * b;
    (off > 1e-3).then(|| (b * dot(sight, w) - dot(way, w)) / off)
}

/// Where on the segment from `a` to `b` the line of sight at `px` passes nearest, by the screen: a point of the model.
pub(super) fn under(cam: &Camera, px: (f64, f64), a: P3, b: P3) -> P3 {
    let length = dot(sub(b, a), sub(b, a)).sqrt();
    let t = along(cam, px, a, unit(sub(b, a))).unwrap_or(0.);
    add(a, mul(unit(sub(b, a)), t.clamp(0., length)))
}

impl BimApp {
    /// Where the morph's action panel shows, while it does.
    pub(crate) fn morph_bounds(&self) -> Option<Rect> {
        self.morph3d.bounds
    }

    /// The one morph selected, where it may be edited by its parts here.
    fn shaped(&self, m: &Model) -> Option<Id> {
        let &[id] = &self.selection[..] else { return None };
        let s = m.morph(id)?;
        let free = self.tool == Tool::Modify
            && !self.passive
            && self.sketch.is_none()
            && self.ac.selection_corner.is_none()
            && !self.ac.marquee
            && self.orbit.fly.is_none();
        (free && s.body.faces.len() <= MOST && self.free_to_edit(id) && self.orbit.look(m).shows(id)).then_some(id)
    }

    /// The part of morph `id` at `pos`, that nothing hides.
    pub(super) fn transfer_morph_face(&self, model: &Model, rect: Rect, pos: Pos2, id: Id) -> Option<usize> {
        match self.morph_spot(model, rect, pos, id)?.part {
            Part::Face(i) => Some(i),
            _ => None,
        }
    }
    fn morph_spot(&self, m: &Model, rect: Rect, pos: Pos2, id: Id) -> Option<Spot> {
        let (cam, ppp) = (self.orbit.camera?, self.orbit.ppp);
        let s = m.morph(id)?;
        let px = (f64::from((pos.x - rect.left()) * ppp), f64::from((pos.y - rect.top()) * ppp));
        let scene = self.orbit.scene.as_ref().map(|(_, s)| s.as_ref());
        let front = self.orbit.picker.as_ref().and_then(|p| p.surface(scene, &cam, px));
        let frame = s.frame(m);
        let place = |i: u32| frame.place(s.body.point(i));
        // Something else in front of it there, or the body itself.
        let hidden = |q: P3| {
            let way = unit(cam.toward(q));
            let other = front.as_ref().is_some_and(|f| f.id != id && dot(way, sub(f.at, q)) > 10.);
            let (a, b) = (s.local(m, add(q, mul(way, 1.))), s.local(m, add(q, mul(way, 2.))));
            other || s.body.hit(a, unit(sub(b, a))).is_some()
        };
        let far = |q: P3| on_screen(&cam, rect, ppp, q).distance(pos);
        let seen = |mut near: Vec<(f32, Part, P3)>| {
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            near.into_iter().take(TRIED).find(|(_, _, q)| !hidden(*q)).map(|(_, part, at)| Spot { id, part, at })
        };
        let joins = s.body.joins();
        let used: std::collections::BTreeSet<u32> = joins.keys().flatten().copied().collect();
        let nodes = used.into_iter().map(|i| (i, place(i))).map(|(i, q)| (far(q), Part::Node(i), q)).filter(|n| n.0 <= NODE);
        if let Some(spot) = seen(nodes.collect()) {
            return Some(spot);
        }
        let kinds = s.body.kinds();
        let edges = joins.into_keys().filter(|e| kinds.get(e) != Some(&EdgeKind::Hidden)).filter_map(|e| {
            let [a, b] = cam.in_front(place(e[0]), place(e[1]))?;
            // Far from the line on the screen, nothing more is worked out.
            let (p, q) = (on_screen(&cam, rect, ppp, a), on_screen(&cam, rect, ppp, b));
            let box_near = Rect::from_two_pos(p, q).expand(EDGE).contains(pos);
            let at = box_near.then(|| under(&cam, px, a, b))?;
            Some((far(at), Part::Edge(e), at)).filter(|e| e.0 <= EDGE)
        });
        if let Some(spot) = seen(edges.collect()) {
            return Some(spot);
        }
        front.filter(|f| f.id == id)?;
        let q = cam.unproject(px);
        let way = unit(cam.toward(q));
        // From well out in front of the body.
        let reach = s
            .body
            .bounds()
            .map_or(1e6, |[lo, hi]| dot(sub(hi, lo), sub(hi, lo)).sqrt() + dot(sub(q, frame.origin), sub(q, frame.origin)).sqrt());
        let eye = cam.eye().unwrap_or_else(|| add(q, mul(way, 2. * reach + 1e3)));
        let (from, on) = (s.local(m, eye), s.local(m, sub(eye, way)));
        let (face, at) = s.body.hit(from, unit(sub(on, from)))?;
        Some(Spot { id, part: Part::Face(face), at: frame.place(at) })
    }

    /// This frame's part in it, before the view is drawn: true while an edit, or the click that began or ended one, has the pointer.
    pub(super) fn shape_morph(&mut self, ui: &Ui, response: &egui::Response, rect: Rect, hover: Option<Pos2>) -> bool {
        let model = Arc::clone(&self.session.model);
        let id = self.shaped(&model);
        if let Some(edit) = self.morph3d.edit.take() {
            // An undo, a command or another selection takes the morph from under it.
            if id != Some(edit.spot.id) || !Arc::ptr_eq(&edit.of, &model) {
                self.morph3d.put_away();
                self.clear_typed();
                return false;
            }
            return self.go_on_shaping(ui, response, rect, hover, edit);
        }
        let Some(id) = id else {
            self.morph3d.put_away();
            return false;
        };
        let (now, down) = ui.input(|i| (i.time, i.pointer.any_down()));
        if down && response.dragged() || self.orbit.drag.is_some() {
            self.morph3d.put_away();
            return false;
        }
        if let Some(p) = self.clicked_at(response).or(self.canvas.quick_press())
            && !click_modifiers(ui).any()
            && let Some(spot) = self.morph_spot(&model, rect, p, id)
        {
            let act = self.morph3d.last.get(slot(spot.part)).copied().flatten().unwrap_or(match spot.part {
                Part::Face(_) => Act::Push,
                _ => Act::Move,
            });
            self.begin_shaping(ui.ctx(), spot, act, p);
            return true;
        }
        self.rest_by_morph(ui, rect, hover, &model, id, now);
        false
    }

    /// The panel comes up where the pointer rests by a part, and goes once it has been away from both a while.
    fn rest_by_morph(&mut self, ui: &Ui, rect: Rect, hover: Option<Pos2>, model: &Model, id: Id, now: f64) {
        let wait = |seconds: f64| ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(seconds.clamp(0.01, 1.0)));
        let on_view = hover.filter(|p| rect.contains(*p));
        let spot = on_view.and_then(|p| self.morph_spot(model, rect, p, id));
        let at = ui.input(|i| i.pointer.latest_pos());
        let s = &mut self.morph3d;
        match (spot, s.rest.as_mut()) {
            (Some(new), Some((was, _))) if was.part == new.part => *was = new,
            (Some(new), _) => s.rest = Some((new, now)),
            (None, _) => s.rest = None,
        }
        if let (Some((spot, since)), Some(p)) = (s.rest, on_view) {
            match s.panel.as_mut() {
                Some(panel) if panel.spot.part == spot.part => panel.spot = spot,
                _ if now - since >= REST => {
                    s.panel = Some(Panel { spot, at: p });
                    s.bounds = None;
                }
                _ => wait(REST - (now - since)),
            }
        }
        let Some(panel) = s.panel.as_ref() else { return };
        let near = spot.is_some_and(|q| q.part == panel.spot.part)
            || at.is_some_and(|p| s.bounds.is_none_or(|b| b.expand(BESIDE).contains(p)) || p.distance(panel.at) <= BESIDE);
        if near && panel.spot.id == id {
            s.away = None;
        } else {
            let since = *s.away.get_or_insert(now);
            wait(LEAVE - (now - since));
            if now - since >= LEAVE || panel.spot.id != id {
                s.put_away();
            }
        }
    }

    /// Begin `act` at `spot`, or do it, when it is done at once.
    fn begin_shaping(&mut self, ctx: &egui::Context, spot: Spot, act: Act, from: Pos2) {
        self.clear_typed();
        self.status = crate::Status::default();
        // A tube starts on the face; what is drawn on one, at the click that begins it.
        let line = if act.takes_line() { vec![spot.at] } else { Vec::new() };
        let of = Arc::clone(&self.session.model);
        let edit = Edit { spot, act, all: false, of, from, to: spot.at, by: 0., line, params: None, made: Ok(Vec::new()) };
        if act.at_once() {
            self.finish_shaping(edit, false);
            return;
        }
        if let Some(last) = self.morph3d.last.get_mut(slot(spot.part)) {
            *last = Some(act);
        }
        self.morph3d.rest = None;
        self.morph3d.edit = Some(edit);
        ctx.request_repaint();
    }

    /// An icon of the panel while an edit is on: the edit goes on, doing that.
    fn set_shaping(&mut self, act: Act) {
        let Some(mut edit) = self.morph3d.edit.take() else { return };
        edit.act = act;
        edit.line = if act.takes_line() { vec![edit.spot.at] } else { Vec::new() };
        if act.at_once() {
            self.finish_shaping(edit, false);
            return;
        }
        if let Some(last) = self.morph3d.last.get_mut(slot(edit.spot.part)) {
            *last = Some(act);
        }
        self.show_shaping(&mut edit, false);
        self.morph3d.edit = Some(edit);
    }

    /// F, or Shift+F: the edit does the panel's next thing, or the one before.
    pub(crate) fn next_shaping(&mut self, back: bool) {
        let Some(edit) = self.morph3d.edit.as_ref() else { return };
        let acts: Vec<Act> = self.acts(&edit.spot).into_iter().filter(|a| !a.at_once()).collect();
        let Some(i) = acts.iter().position(|a| *a == edit.act) else { return };
        let n = acts.len();
        if let Some(act) = acts.get(if back { i + n - 1 } else { i + 1 } % n) {
            self.set_shaping(*act);
        }
    }

    /// Enter: the edit ends where the pointer is, by the number typed; a line, at its last point clicked.
    pub(crate) fn enter_shaping(&mut self) -> bool {
        match self.morph3d.edit.take() {
            Some(edit) => {
                let drawn = edit.act.takes_line() && self.typed_length.is_empty();
                self.finish_shaping(edit, drawn);
                true
            }
            None => false,
        }
    }

    /// What can be done to a part, by the kind of edge it is.
    fn acts(&self, spot: &Spot) -> Vec<Act> {
        let kind = match (spot.part, self.session.model.morph(spot.id)) {
            (Part::Edge(e), Some(s)) => s.body.kinds().get(&e).copied().unwrap_or(EdgeKind::Hard),
            _ => EdgeKind::Hard,
        };
        Act::of(spot.part, kind)
    }

    fn go_on_shaping(&mut self, ui: &Ui, response: &egui::Response, rect: Rect, hover: Option<Pos2>, mut edit: Edit) -> bool {
        let click = self.clicked_at(response).or(self.canvas.quick_press());
        let at = click.or(hover.filter(|p| rect.contains(*p)));
        if let (Some(p), Some(cam)) = (at, self.orbit.camera) {
            let ppp = self.orbit.ppp;
            let px = (f64::from((p.x - rect.left()) * ppp), f64::from((p.y - rect.top()) * ppp));
            self.aim_shaping(&mut edit, &cam, px, ui.input(|i| i.modifiers.shift) || self.constrain);
        }
        if response.secondary_clicked() {
            self.morph3d.put_away();
            self.clear_typed();
            return true;
        }
        self.show_shaping(&mut edit, true);
        if let Some(p) = click {
            // The second click of a double click, where the first was: nothing was meant to change.
            if p.distance(edit.from) <= STILL && self.typed_length.is_empty() && edit.line.len() < 2 {
                self.morph3d.put_away();
                return true;
            }
            if edit.act.takes_line() {
                let to = self.shaping_end(&edit);
                let same = |q: &P3| dot(sub(*q, to), sub(*q, to)).sqrt() <= TOL;
                let closes = edit.act == Act::Draw && edit.line.len() >= 3 && edit.line.first().is_some_and(same);
                if closes || edit.line.last().is_some_and(same) {
                    self.finish_shaping(edit, true);
                    return true;
                }
                edit.line.push(to);
                self.clear_typed();
                self.morph3d.edit = Some(edit);
                return true;
            }
            self.finish_shaping(edit, false);
            return true;
        }
        self.morph3d.edit = Some(edit);
        true
    }

    /// Where pixel `px` has `edit`, and by how much: whole millimetres, or a corner of the model the pointer is by.
    fn aim_shaping(&self, edit: &mut Edit, cam: &Camera, px: (f64, f64), square: bool) {
        let m = &self.session.model;
        let Some(s) = m.morph(edit.spot.id) else { return };
        let at = edit.spot.at;
        let scene = self.orbit.scene.as_ref().map(|(_, s)| s);
        let corner = scene.and_then(|s| s.corner_near(cam, px, SNAP * f64::from(self.orbit.ppp), &self.orbit.look(m)));
        let whole = |v: f64| v.round() + 0.;
        let frame = s.frame(m);
        let normal = |face: usize| turned(s, m, s.body.normal(face));
        match (edit.act, edit.spot.part) {
            (Act::Push | Act::Bulge, Part::Face(face)) => {
                let n = normal(face);
                let by = corner.map(|c| dot(sub(c, at), n)).or_else(|| along(cam, px, at, n).map(whole));
                if let Some(by) = by {
                    (edit.by, edit.to) = (by, add(at, mul(n, by)));
                }
            }
            (Act::Offset, Part::Face(face)) => {
                let n = normal(face);
                let Some(q) = cam.on(px, at, n) else { return };
                let sides = s.body.faces.get(face).into_iter().flat_map(|f| f.edges());
                let ends = sides.map(|(a, b)| (frame.place(s.body.point(a)), frame.place(s.body.point(b))));
                let off = |(a, b): (P3, P3)| {
                    let near = nearest(q, a, b);
                    // Out of the face is to the right of an edge that runs round it anticlockwise.
                    (dot(sub(q, near), sub(q, near)).sqrt(), dot(sub(q, a), cross(unit(sub(b, a)), n)))
                };
                if let Some((far, side)) = ends.map(off).min_by(|a, b| a.0.total_cmp(&b.0)) {
                    (edit.by, edit.to) = (whole(far.copysign(side)), q);
                }
            }
            (Act::Draw, Part::Face(face)) => {
                let Some(q) = cam.on(px, at, normal(face)) else { return };
                let reach = |q: P3| {
                    let (x, y, _) = cam.project(q);
                    (x - px.0).hypot(y - px.1) / f64::from(self.orbit.ppp)
                };
                let sides = s.body.faces.get(face).into_iter().flat_map(|f| f.edges());
                let ends: Vec<(P3, P3)> = sides.map(|(a, b)| (frame.place(s.body.point(a)), frame.place(s.body.point(b)))).collect();
                let of = |all: Vec<P3>, most: f32| {
                    all.into_iter().map(|q| (reach(q), q)).filter(|(d, _)| *d <= f64::from(most)).min_by(|a, b| a.0.total_cmp(&b.0))
                };
                // A corner of the face or the line's first point, then an edge of it.
                let corners = ends.iter().map(|(a, _)| *a).chain(edit.line.first().copied()).collect();
                let on_edge = || of(ends.iter().map(|(a, b)| nearest(q, *a, *b)).collect(), EDGE);
                edit.to = of(corners, NODE).or_else(on_edge).map_or(q, |(_, q)| q);
            }
            (Act::Round | Act::Cut, Part::Edge([a, b])) => {
                let Some(q) = cam.on(px, at, unit(cam.toward(at))) else { return };
                let (a, b) = (frame.place(s.body.point(a)), frame.place(s.body.point(b)));
                let away = cross(sub(q, a), unit(sub(b, a)));
                (edit.by, edit.to) = (whole(dot(away, away).sqrt()), q);
            }
            (Act::Curve, Part::Edge(e)) => {
                // In the plane of the face beside it that the view looks at the most squarely.
                let toward = unit(cam.toward(at));
                let faces = s.body.joins().remove(&e).unwrap_or_default();
                let square = |n: &P3| dot(*n, toward).abs();
                let plane = faces.into_iter().map(normal).max_by(|a, b| square(a).total_cmp(&square(b))).unwrap_or(toward);
                let Some(q) = cam.on(px, at, plane) else { return };
                let (a, b) = (frame.place(s.body.point(e[0])), frame.place(s.body.point(e[1])));
                let away = cross(sub(q, a), unit(sub(b, a)));
                (edit.by, edit.to) = (dot(away, away).sqrt(), q);
            }
            _ => {
                // From where the edit began, or a line's last point.
                let from = edit.line.last().copied().unwrap_or(at);
                let to = match corner {
                    Some(c) if !square => Some(c),
                    _ if square => {
                        // Along the axis of the model whose line passes nearest the pointer.
                        let ways = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
                        let there = |way: P3| {
                            let q = add(from, mul(way, along(cam, px, from, way)?));
                            let (x, y, _) = cam.project(q);
                            Some(((x - px.0).hypot(y - px.1), q))
                        };
                        ways.into_iter().filter_map(there).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, q)| q)
                    }
                    _ => {
                        // Level, or upright and facing the view where that looks along the level.
                        let toward = unit(cam.toward(from));
                        let plane = if toward[2].abs() > 0.2 { [0., 0., 1.] } else { unit([toward[0], toward[1], 0.]) };
                        cam.on(px, from, plane)
                    }
                };
                // A face carried off goes straight out first, unless the pointer is out past it.
                let to = match (edit.act, edit.spot.part, corner) {
                    (Act::Tube, Part::Face(face), None) if edit.line.len() == 1 && !square => {
                        let n = normal(face);
                        along(cam, px, from, n).map(|by| add(from, mul(n, by)))
                    }
                    _ => to,
                };
                if let Some(q) = to {
                    let by = sub(q, from).map(|v| if corner.is_some() { v } else { whole(v) });
                    edit.to = add(from, by);
                    edit.by = dot(by, by).sqrt();
                }
            }
        }
    }

    /// The number typed, where it is a length; none with nothing typed.
    fn typed_shaping(&self) -> Result<Option<f64>, String> {
        let typed = self.typed_length.trim();
        if typed.is_empty() {
            return Ok(None);
        }
        let value = self.session.model.units.parse(typed).filter(|v| *v > 0.0 && *v <= MAX_COORD);
        value.map(Some).ok_or_else(|| format!("{} {typed}", t(msg!("Not a length:"))))
    }

    /// Where a point taken now is: the pointer's, or the number typed along the way to it.
    fn shaping_end(&self, edit: &Edit) -> P3 {
        let from = edit.line.last().copied().unwrap_or(edit.spot.at);
        match self.typed_shaping() {
            Ok(Some(by)) => add(from, mul(unit(sub(edit.to, from)), by)),
            _ => edit.to,
        }
    }

    /// The command `edit` runs, with the number typed; a line's with the pointer's point (`loose`) or without. None while it would
    /// change nothing.
    fn shaping_params(&self, edit: &Edit, loose: bool) -> Result<Option<Value>, String> {
        let typed = self.typed_shaping()?;
        let by = typed.map_or(edit.by, |v| v.copysign(edit.by));
        let mut p = json!({"id": edit.spot.id});
        let still = by.abs() < 0.5;
        let to = self.shaping_end(edit);
        let step = sub(to, edit.spot.at);
        match (edit.act, edit.spot.part) {
            (Act::Push | Act::Offset | Act::Bulge, _) if still => return Ok(None),
            (Act::Push | Act::Offset | Act::Bulge, Part::Face(face)) => {
                p["action"] = json!(match edit.act {
                    Act::Push => "push",
                    Act::Offset => "offset",
                    _ => "bulge",
                });
                (p["face"], p["by"]) = (json!(face), json!(by));
            }
            (Act::Move, _) if dot(step, step).sqrt() < 0.5 => return Ok(None),
            (Act::Move, part) => {
                p["action"] = json!("move");
                p["by"] = json!(step);
                match part {
                    Part::Face(i) => p["faces"] = json!([i]),
                    Part::Edge(e) => p["edges"] = json!([e]),
                    Part::Node(i) => p["points"] = json!([i]),
                }
            }
            (Act::Tube | Act::Draw, Part::Face(face)) => {
                let mut line = edit.line.clone();
                let near = |q: &P3| dot(sub(*q, to), sub(*q, to)).sqrt() <= TOL;
                let closed = edit.act == Act::Draw && edit.line.len() >= 3 && edit.line.first().is_some_and(near);
                if loose && !closed && !line.last().is_some_and(near) {
                    line.push(to);
                }
                if line.len() < 2 {
                    return Ok(None);
                }
                p["face"] = json!(face);
                if edit.act == Act::Tube {
                    (p["action"], p["path"]) = (json!("tube"), json!(line));
                } else {
                    (p["action"], p["line"], p["closed"]) = (json!("divide"), json!(line), json!(closed));
                }
            }
            (Act::Round | Act::Cut, _) if still => return Ok(None),
            (Act::Round | Act::Cut, Part::Edge(e)) => {
                (p["action"], p["by"]) = (json!("fillet"), json!(by.abs()));
                if !edit.all {
                    p["edges"] = json!([e]);
                }
                if edit.act == Act::Cut {
                    p["segments"] = json!(1);
                }
            }
            (Act::Curve, _) if still => return Ok(None),
            (Act::Curve, Part::Edge([a, b])) => {
                let m = &self.session.model;
                let at = match (typed, m.morph(edit.spot.id)) {
                    // The arc's height, over the middle of the edge.
                    (Some(by), Some(s)) => {
                        let frame = s.frame(m);
                        let (a, b) = (frame.place(s.body.point(a)), frame.place(s.body.point(b)));
                        let way = unit(sub(b, a));
                        let out = sub(edit.to, a);
                        add(mul(add(a, b), 0.5), mul(unit(sub(out, mul(way, dot(out, way)))), by))
                    }
                    _ => edit.to,
                };
                (p["action"], p["edge"], p["at"]) = (json!("curve"), json!([a, b]), json!(at));
            }
            (Act::Insert, Part::Edge(e)) => (p["action"], p["edge"], p["at"]) = (json!("add_node"), json!(e), json!(edit.spot.at)),
            (Act::Show(kind), Part::Edge(e)) => (p["action"], p["edges"], p["kind"]) = (json!("edges"), json!([e]), json!(kind)),
            (Act::Remove, Part::Face(i)) => (p["action"], p["faces"]) = (json!("remove"), json!([i])),
            (Act::Remove, Part::Node(i)) => (p["action"], p["points"]) = (json!("remove"), json!([i])),
            _ => return Ok(None),
        }
        Ok(Some(p))
    }

    /// What `edit` would make, made anew where its parameters aren't those it was made of.
    fn show_shaping(&self, edit: &mut Edit, loose: bool) {
        let m = &self.session.model;
        match self.shaping_params(edit, loose) {
            Err(why) => (edit.params, edit.made) = (None, Err(why)),
            Ok(None) => (edit.params, edit.made) = (None, Ok(Vec::new())),
            Ok(params) if params == edit.params => {}
            Ok(params) => {
                // A line that doesn't part the face yet is only not done.
                let unfinished = edit.act == Act::Draw;
                edit.made = match params.as_ref().map(|p| morph_edited(m, p)) {
                    Some(Ok(s)) => Ok(crate::morph::every_edge(&s, m)),
                    Some(Err(why)) if !unfinished => Err(why),
                    _ => Ok(Vec::new()),
                };
                edit.params = params;
            }
        }
    }

    /// End `edit`: the model changes as it shows. What can't be made says why, and the edit goes on; `drawn`, a line ends at its last
    /// point clicked.
    fn finish_shaping(&mut self, mut edit: Edit, drawn: bool) {
        match self.shaping_params(&edit, !drawn) {
            Ok(Some(params)) => {
                if self.run("edit_morph", params).is_none() && !edit.act.at_once() {
                    // A line that made nothing is drawn anew.
                    edit.line.truncate(1);
                    self.morph3d.edit = Some(edit);
                    return;
                }
            }
            Ok(None) => {}
            Err(text) => {
                self.status = crate::Status { text, error: true };
                self.morph3d.edit = Some(edit);
                return;
            }
        }
        self.morph3d.put_away();
        self.clear_typed();
    }

    /// The part under the pointer, or what the edit under way would make, over the picture.
    pub(super) fn paint_shaping(&self, p: &egui::Painter, cam: &Camera, rect: Rect) {
        let m = &self.session.model;
        let ppp = self.orbit.ppp;
        let ink = canvas_pal().accent;
        let line = |a: P3, b: P3, stroke: Stroke| {
            if let Some(ends) = cam.in_front(a, b) {
                p.line_segment(ends.map(|q| on_screen(cam, rect, ppp, q)), stroke);
            }
        };
        let of = |spot: &Spot, ink: Color32| {
            let Some(s) = m.morph(spot.id) else { return };
            let frame = s.frame(m);
            let place = |i: u32| frame.place(s.body.point(i));
            match spot.part {
                Part::Face(face) => {
                    let sides = s.body.faces.get(face).into_iter().flat_map(|f| f.edges());
                    sides.for_each(|(a, b)| line(place(a), place(b), Stroke::new(3., ink)));
                }
                Part::Edge([a, b]) => line(place(a), place(b), Stroke::new(3.5, ink)),
                Part::Node(i) => {
                    p.circle(on_screen(cam, rect, ppp, place(i)), 5., ink, Stroke::new(1., canvas_pal().surface));
                }
            }
        };
        if let Some(edit) = &self.morph3d.edit {
            match &edit.made {
                Ok(edges) => edges.iter().for_each(|(a, b, shown)| line(*a, *b, Stroke::new(if *shown { 1.8 } else { 0.7 }, ink))),
                Err(_) => of(&edit.spot, pal().error),
            }
            let end = self.shaping_end(edit);
            let run: Vec<P3> = edit.line.iter().copied().chain([end]).collect();
            for w in run.windows(2) {
                if let [a, b] = w {
                    line(*a, *b, Stroke::new(1.8, ink));
                }
            }
            if matches!(edit.act, Act::Push | Act::Move | Act::Bulge) {
                let ends = [edit.spot.at, end].map(|q| on_screen(cam, rect, ppp, q));
                p.add(egui::Shape::dashed_line(&ends, Stroke::new(1., ink), 5., 4.));
            }
            let at = on_screen(cam, rect, ppp, edit.to);
            p.circle(at, 4.5, ink, Stroke::new(1., canvas_pal().surface));
            let typed = !self.typed_length.is_empty();
            let measured = if edit.act == Act::Draw {
                let from = edit.line.last().copied().unwrap_or(edit.spot.at);
                dot(sub(end, from), sub(end, from)).sqrt()
            } else {
                edit.by
            };
            let value = match &edit.made {
                _ if typed => self.typed_length.clone(),
                Ok(_) => m.with_unit(measured),
                Err(_) => "–".to_owned(),
            };
            let name = if edit.act == Act::Round { msg!("Radius") } else { msg!("Distance") };
            crate::canvas::measured(p, at, &[(t(name), value.as_str(), typed)], typed.then_some(0), self.morph3d.bounds);
            return;
        }
        if let Some(spot) = self.morph3d.panel.as_ref().map(|panel| panel.spot).or(self.morph3d.rest.map(|(spot, _)| spot)) {
            of(&spot, ink);
        }
    }

    /// The panel itself, over the view.
    pub(crate) fn morph_panel(&mut self, ui: &Ui) {
        let shown = match (&self.morph3d.edit, &self.morph3d.panel) {
            (Some(edit), panel) => Some((edit.spot, Some(edit.act), panel.as_ref().map_or(edit.from, |p| p.at))),
            (None, Some(panel)) => Some((panel.spot, None, panel.at)),
            (None, None) => None,
        };
        let bounds = self.palette_bounds(ui.ctx());
        let shown = shown.filter(|_| self.sheet == crate::Sheet::View3D && bounds.width() >= 191. && bounds.height() >= 85.);
        let Some((spot, on, at)) = shown else {
            self.morph3d.bounds = None;
            return;
        };
        let model = Arc::clone(&self.session.model);
        let acts = self.acts(&spot);
        let all = self.morph3d.edit.as_ref().is_some_and(|e| e.all);
        let finish = match spot.part {
            Part::Face(i) => model.morph(spot.id).and_then(|s| s.body.faces.get(i)).map(|f| f.finish.clone()),
            _ => None,
        };
        let (mut pick, mut every, mut whole, mut surface) = (None, false, None, None);
        // Up and to the right of the part; at the view's edge, on the other side of it. An edit begun, it comes along when the pointer
        // goes far.
        let size = self.morph3d.bounds.map_or(vec2(300., 34.), |b| b.size());
        let corner = pos2(
            if at.x + 18. + size.x > bounds.right() { at.x - 18. - size.x } else { at.x + 18. },
            if at.y - 22. - size.y < bounds.top() { at.y + 22. } else { at.y - 22. - size.y },
        );
        let corner = match (self.morph3d.bounds.filter(|_| on.is_some()), ui.input(|i| i.pointer.latest_pos())) {
            (Some(was), Some(p)) => {
                let away = p - was.clamp(p);
                was.min + away * (1. - TETHER / away.length().max(TETHER))
            }
            _ => corner,
        };
        let area = egui::Area::new(egui::Id::new("morph-panel")).order(egui::Order::Middle).constrain_to(bounds).fixed_pos(corner);
        let response = area.show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).inner_margin(3).fill(pal().surface).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.;
                    for act in &acts {
                        let (icon, name) = act.icon();
                        if crate::archicad::palette_action(ui, icon, name, on == Some(*act)).clicked() {
                            pick = Some(*act);
                        }
                    }
                    if matches!(on, Some(Act::Round | Act::Cut)) {
                        every = ui.selectable_label(all, t(msg!("All edges"))).clicked();
                    }
                    if let Some(finish) = finish.as_ref().filter(|_| on.is_none()) {
                        ui.separator();
                        let none = Some(msg!("As the morph"));
                        surface = crate::attributes::material_or(ui, &model, 150., finish.as_deref(), none, msg!("The face's surface"));
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.;
                    for (id, icon, name) in [
                        ("cmd.move", Icon::MoveSolid, msg!("Move")),
                        ("cmd.rotate", Icon::RotateSolid, msg!("Rotate")),
                        ("ui.edit.mirror", Icon::MirrorSolid, msg!("Mirror")),
                        ("ui.edit.multiply", Icon::MultiplySolid, msg!("Multiply selection")),
                    ] {
                        let keys = self.shortcuts.hints(id, 1).join(" ");
                        if crate::archicad::palette_action(ui, icon, name, false).on_hover_text(keys).clicked() {
                            whole = Some(id);
                        }
                    }
                });
            });
        });
        self.morph3d.bounds = Some(response.response.rect);
        if every && let Some(mut edit) = self.morph3d.edit.take() {
            edit.all = !edit.all;
            self.show_shaping(&mut edit, true);
            self.morph3d.edit = Some(edit);
        }
        if let (Some(material), Part::Face(face)) = (surface, spot.part) {
            self.run("edit_morph", json!({"id": spot.id, "action": "finish", "faces": [face], "material": material}));
        }
        if let Some(act) = pick {
            if on.is_some() {
                self.set_shaping(act);
            } else {
                self.begin_shaping(ui.ctx(), spot, act, at);
            }
        }
        if let Some(id) = whole {
            self.morph3d.cancel();
            self.clear_typed();
            self.execute_action(ui.ctx(), id);
        }
    }
}
