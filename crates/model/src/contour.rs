//! An element's contour edited where it stands: a node moved, rounded, cut across or taken away, an edge moved beside itself,
//! bent or given a node, or every edge moved at once. The window draws what [`Contour::edited`] gives while the pointer moves,
//! and `edit_contour` makes the same.

use crate::curves::{self, Curve};
use crate::draw;
use crate::geom::P2;
use crate::ids::Id;
use crate::model::{Element, MAX_COORD, Model, TOL};
use crate::morphs::plan::Flat;
use crate::sketch::{self, SketchLine};
use serde::{Deserialize, Serialize};

/// What is done to a contour, at a node or at an edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// The node goes to a point, the edges that meet there with it.
    MoveNode,
    /// The corner rounded by an arc.
    Fillet,
    /// The corner cut across, as far back along both edges.
    Chamfer,
    /// The node taken away: the edges either side made one, straight.
    RemoveNode,
    /// The edge moved beside itself, the edges it meets drawn out or cut back to it.
    OffsetEdge,
    /// A node put on the edge, and moved to a point.
    AddNode,
    /// The edge bent into an arc through a point.
    CurveEdge,
    /// An arc made straight.
    StraightenEdge,
    /// Every edge of the outline moved beside itself, as far.
    OffsetAll,
}

impl Action {
    /// Every one, by the name a command gives it.
    pub const ALL: [(&'static str, Action); 9] = [
        ("move_node", Action::MoveNode),
        ("fillet", Action::Fillet),
        ("chamfer", Action::Chamfer),
        ("remove_node", Action::RemoveNode),
        ("offset_edge", Action::OffsetEdge),
        ("add_node", Action::AddNode),
        ("curve_edge", Action::CurveEdge),
        ("straighten_edge", Action::StraightenEdge),
        ("offset_all", Action::OffsetAll),
    ];

    pub fn name(self) -> &'static str {
        Action::ALL.iter().find(|(_, a)| *a == self).map_or("", |(name, _)| name)
    }

    /// Whether it is done at once, with no point to go to.
    pub fn at_once(self) -> bool {
        matches!(self, Action::RemoveNode | Action::StraightenEdge)
    }
}

/// Where a contour is taken: a node, or an edge by a point on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Node(P2),
    Edge(P2),
}

impl Part {
    pub fn at(self) -> P2 {
        match self {
            Part::Node(p) | Part::Edge(p) => p,
        }
    }
}

/// One edit: `to` is where the pointer is, and `value` (mm) says instead how big a radius, a cut or an offset is, on the side
/// `to` is. `all` rounds or cuts every corner of the outline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit {
    pub part: Part,
    pub action: Action,
    pub to: P2,
    pub value: Option<f64>,
    pub all: bool,
}

/// What an edit makes: the contour's lines, and the number to say beside the pointer (a radius, a cut, a distance), mm.
#[derive(Clone, Debug, PartialEq)]
pub struct Edited {
    pub lines: Vec<SketchLine>,
    pub value: f64,
}

/// What an element's contour is, and so how it is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An outline and its holes, which `edit_boundary` draws again.
    Sketch,
    /// A detail line.
    Line,
    /// A wall's location line.
    Wall,
    /// A morph's edges, as the plan has them.
    Morph,
}

/// The lines of an element's contour, in plan.
#[derive(Clone, Debug, PartialEq)]
pub struct Contour {
    pub kind: Kind,
    pub lines: Vec<SketchLine>,
    /// The straight walls that meet a wall at one of its ends, whose lines follow its own: a corner is rounded with one.
    pub joined: Vec<(Id, SketchLine)>,
    /// A morph's body.
    pub body: Option<Flat>,
}

impl Contour {
    /// Element `id`'s contour, where it is of a kind edited by one.
    pub fn of(m: &Model, id: Id) -> Option<Contour> {
        let outline = |sketch: &[SketchLine], ring: &[P2], holes: &[Vec<P2>]| {
            if !sketch.is_empty() && sketch::draws(sketch, ring, holes) { sketch.to_vec() } else { sketch::lines_of(ring, holes) }
        };
        if let Some(Element::Morph(s)) = m.elements.get(id) {
            let body = Flat::of(s)?;
            let lines: Vec<SketchLine> = body.lines().into_iter().map(|(a, b)| Curve::line(a, b).into()).collect();
            return (!lines.is_empty()).then_some(Contour { kind: Kind::Morph, lines, joined: Vec::new(), body: Some(body) });
        }
        let (kind, lines) = match m.elements.get(id)? {
            Element::Floor(f) => (Kind::Sketch, outline(&f.sketch, &f.boundary, &f.openings)),
            Element::Ceiling(c) => (Kind::Sketch, outline(&c.sketch, &c.boundary, &c.openings)),
            Element::Roof(r) if r.extrusion.is_none() => (Kind::Sketch, outline(&r.sketch, &r.boundary, &r.courtyards)),
            Element::Shaft(s) => (Kind::Sketch, outline(&s.sketch, &s.boundary, &s.openings)),
            Element::Shell(s) => (Kind::Sketch, s.plan_lines(m)),
            Element::FilledRegion(r) => (Kind::Sketch, r.sketch.clone()),
            Element::DetailLine(l) => (Kind::Line, vec![l.curve.clone().into()]),
            Element::Wall(w) => (Kind::Wall, vec![Curve::arc(w.start, w.end, w.arc).into()]),
            _ => return None,
        };
        let joined = match m.elements.get(id)? {
            Element::Wall(w) => m
                .elements
                .iter()
                .filter_map(|(&other, e)| match e {
                    Element::Wall(x) if other != id && x.level == w.level && x.arc == 0.0 => Some((other, x)),
                    _ => None,
                })
                .filter(|(_, x)| [x.start, x.end].iter().any(|p| p.dist(w.start) <= TOL || p.dist(w.end) <= TOL))
                .map(|(other, x)| (other, Curve::line(x.start, x.end).into()))
                .collect(),
            _ => Vec::new(),
        };
        (!lines.is_empty()).then_some(Contour { kind, lines, joined, body: None })
    }

    /// A wall's line with those that meet it, among which its corners are rounded.
    fn with_joined(&self) -> Contour {
        let lines = self.lines.iter().cloned().chain(self.joined.iter().map(|(_, l)| l.clone())).collect();
        Contour { kind: self.kind, lines, joined: Vec::new(), body: None }
    }

    /// The wall a wall's corner at `p` is rounded with, where one straight wall meets it there.
    pub fn corner_with(&self, p: P2) -> Option<Id> {
        let mut there = self.joined.iter().filter(|(_, l)| l.start().dist(p) <= TOL || l.end().dist(p) <= TOL);
        let (id, _) = there.next()?;
        (there.next().is_none() && corner(&self.with_joined().lines, p).is_some()).then_some(*id)
    }

    /// Its nodes: the corners, and the points a round line is held by (an arc's middle, a circle's centre), each once.
    pub fn nodes(&self) -> Vec<P2> {
        let mut seen = std::collections::HashSet::new();
        let handles = self.lines.iter().flat_map(|l| l.curve.handles());
        handles.filter(|p| seen.insert(((p.0 / TOL).round() as i64, (p.1 / TOL).round() as i64))).collect()
    }

    /// The edge nearest `q`, within `reach`: which of its lines and arcs, and the point of it nearest.
    pub fn edge_near(&self, q: P2, reach: f64) -> Option<(usize, P2)> {
        let edges = self.pieces();
        let i = piece_at(&edges, q)?;
        let edge = &edges.get(i)?.curve;
        (edge.dist(q) <= reach).then(|| (i, edge.at(edge.nearest(q).0)))
    }

    /// Its edges, each line and arc of a polyline by itself, as [`Contour::edge_near`] counts them.
    pub fn edges(&self) -> Vec<Curve> {
        self.pieces().into_iter().map(|l| l.curve).collect()
    }

    /// What can be done at `part`, what a click there does first.
    pub fn actions(&self, part: Part) -> Vec<Action> {
        if let Some(body) = &self.body {
            return body.actions(part);
        }
        let pieces = self.pieces();
        let mut out = Vec::new();
        match part {
            Part::Node(p) if self.kind == Kind::Wall => {
                out.push(Action::MoveNode);
                out.extend(self.corner_with(p).map(|_| Action::Fillet));
            }
            Part::Node(p) => {
                out.push(Action::MoveNode);
                let there = meeting(&pieces, p);
                // An end of an open line goes with its segment.
                if there.len() == 1 && self.kind == Kind::Line && pieces.len() > 1 {
                    out.push(Action::RemoveNode);
                }
                if there.len() == 2 {
                    let straight = there.iter().all(|&(i, _)| straight(&pieces[i].curve));
                    if straight {
                        out.extend([Action::Fillet, Action::Chamfer]);
                    }
                    if pieces.len() > 3 || self.kind == Kind::Line {
                        out.push(Action::RemoveNode);
                    }
                    if self.kind == Kind::Sketch {
                        out.push(Action::OffsetAll);
                    }
                }
            }
            Part::Edge(q) => {
                let Some(i) = piece_at(&pieces, q) else { return out };
                match &pieces[i].curve {
                    c if single(c) => {
                        out.extend([Action::OffsetEdge, Action::AddNode, Action::CurveEdge]);
                        if !straight(c) {
                            out.push(Action::StraightenEdge);
                        }
                        if self.kind != Kind::Wall && pieces.len() > 1 {
                            out.push(Action::OffsetAll);
                        }
                    }
                    Curve::Circle { .. } => out.push(Action::OffsetEdge),
                    Curve::Spline { .. } | Curve::Fit { .. } => out.push(Action::AddNode),
                    _ => {}
                }
            }
        }
        out
    }

    /// Its lines after `edit`. An error says what is in the way.
    pub fn edited(&self, edit: &Edit) -> Result<Edited, String> {
        let Edit { part, action, to, value, all } = *edit;
        let fine = |p: P2| p.is_finite() && p.0.abs() <= MAX_COORD && p.1.abs() <= MAX_COORD;
        if !fine(to) || !fine(part.at()) || value.is_some_and(|v| !(v.is_finite() && v > 0.0 && v <= MAX_COORD)) {
            return Err(format!("a point's numbers and `value` are within {MAX_COORD} mm, and `value` is more than 0"));
        }
        if let Some(body) = &self.body {
            let (_, lines, value) = body.edited(edit)?;
            let lines = lines.into_iter().map(|(a, b)| Curve::line(a, b).into()).collect();
            return Ok(Edited { lines, value });
        }
        if self.kind == Kind::Wall && action == Action::Fillet && !self.joined.is_empty() {
            return self.with_joined().edited(edit);
        }
        let out = match (action, part) {
            (Action::MoveNode, Part::Node(from)) => {
                // The walls that meet a wall there go with it.
                let all = self.lines.iter().chain(self.joined.iter().map(|(_, l)| l));
                let lines = all.map(|l| SketchLine { curve: l.curve.moved(from, to), ..l.clone() }).collect();
                Edited { lines, value: from.dist(to) }
            }
            (Action::RemoveNode, Part::Node(p)) => self.without(p)?,
            (Action::Fillet | Action::Chamfer, Part::Node(p)) => self.cut_corner(p, action == Action::Fillet, to, value, all)?,
            (Action::OffsetEdge, Part::Edge(q)) => self.offset_edge(q, to, value)?,
            (Action::OffsetAll, Part::Edge(q)) => self.offset_all(q, to, value)?,
            (Action::OffsetAll, Part::Node(p)) => {
                // Beside the node, along the edge of it the pointer is further beside.
                let pieces = self.pieces();
                let q = meeting(&pieces, p)
                    .into_iter()
                    .map(|(i, _)| pieces[i].curve.middle())
                    .max_by(|a, b| beside(p, *a, to).total_cmp(&beside(p, *b, to)))
                    .ok_or("no edge meets this node")?;
                self.offset_all(q, to, value)?
            }
            (Action::AddNode, Part::Edge(q)) => self.with_node(q, to)?,
            (Action::CurveEdge, Part::Edge(q)) => self.bent(q, to, value)?,
            (Action::StraightenEdge, Part::Edge(q)) => {
                let mut lines = self.pieces();
                let i = piece_at(&lines, q).ok_or("no edge is there")?;
                if !single(&lines[i].curve) {
                    return Err("only an arc can be made straight".into());
                }
                lines[i].curve = Curve::line(lines[i].start(), lines[i].end());
                Edited { value: lines[i].curve.length(), lines }
            }
            (_, Part::Node(_)) => return Err(format!("`{}` is done at an edge, not at a node", action.name())),
            (_, Part::Edge(_)) => return Err(format!("`{}` is done at a node, not at an edge", action.name())),
        };
        match out.lines.iter().try_for_each(|l| l.curve.check("the contour")) {
            Ok(()) => Ok(out),
            Err(e) => Err(e),
        }
    }

    /// Its lines, each line or arc of a polyline by itself: the first keeps its line's id, the rest are new.
    fn pieces(&self) -> Vec<SketchLine> {
        let mut out = Vec::with_capacity(self.lines.len());
        for l in &self.lines {
            if !l.curve.is_poly() || single(&l.curve) {
                out.push(l.clone());
                continue;
            }
            for (k, curve) in curves::explode(&l.curve).into_iter().enumerate() {
                let fresh = SketchLine::from(curve);
                out.push(if k == 0 {
                    SketchLine { curve: fresh.curve, ..l.clone() }
                } else {
                    SketchLine { id: fresh.id, guid: fresh.guid, curve: fresh.curve, ..l.clone() }
                });
            }
        }
        out
    }

    fn without(&self, p: P2) -> Result<Edited, String> {
        let mut lines = self.pieces();
        let there = meeting(&lines, p);
        if there.len() < 2 && self.kind == Kind::Line && lines.len() > 1 {
            // An end of an open line: its last segment goes.
            if let Some(&(i, _)) = there.first() {
                let value = lines[i].curve.length();
                lines.remove(i);
                return Ok(Edited { lines, value });
            }
        }
        let &[(i, a), (j, b)] = there.as_slice() else {
            return Err("a node goes where two edges meet, and no more".into());
        };
        let (a, b) = (other(&lines[i].curve, a), other(&lines[j].curve, b));
        if lines.len() <= 3 && self.kind == Kind::Sketch || a.dist(b) <= TOL {
            return Err("without this node nothing of the outline is left".into());
        }
        lines[i].curve = Curve::line(a, b);
        lines.remove(j);
        Ok(Edited { lines, value: a.dist(b) })
    }

    /// The corner at `p` (with `all`, every one of its outline) rounded, or cut across, through `to` or by `value`: no bigger
    /// than its edges have room for.
    fn cut_corner(&self, p: P2, round: bool, to: P2, value: Option<f64>, all: bool) -> Result<Edited, String> {
        let mut lines = self.pieces();
        let corners: Vec<P2> = if all {
            let first = meeting(&lines, p).first().map(|(i, _)| *i).ok_or("no corner is there")?;
            let loop_ = chain(&lines, first);
            let mut ends: Vec<P2> = loop_.pieces.windows(2).map(|w| w[1].1.start()).collect();
            if loop_.closed {
                ends.extend(loop_.pieces.first().map(|(_, c)| c.start()));
            }
            ends.into_iter().filter(|q| corner(&lines, *q).is_some()).collect()
        } else {
            vec![p]
        };
        // How far back along each edge a radius of 1 reaches at a corner.
        let back = |half: f64| if round { 1.0 / half.tan() } else { 1.0 };
        let (_, _, a, b, half) = corner(&lines, p).ok_or("two straight edges that meet at an angle are rounded or cut")?;
        let asked = value.unwrap_or_else(|| {
            if round {
                curves::fillet_radius(a, p, b, to).unwrap_or(0.0)
            } else {
                let d = to - p;
                d.dot((a - p).unit()).max(d.dot((b - p).unit()))
            }
        });
        let mut size = asked.max(0.0);
        for &q in &corners {
            let Some((_, _, a, b, half)) = corner(&lines, q) else { continue };
            // Two corners share an edge, each has half of it.
            let room = a.dist(q).min(b.dist(q)) * if all { 0.5 } else { 1.0 };
            size = size.min(room / back(half));
        }
        if value.is_some_and(|v| v > size + TOL) {
            return Err(format!("its edges have room for {:.0} mm at most", (size + TOL).floor()));
        }
        if size <= TOL || half <= 0.0 {
            return Ok(Edited { lines: self.lines.clone(), value: 0.0 });
        }
        for q in corners {
            let Some((i, j, a, b, half)) = corner(&lines, q) else { continue };
            let reach = size * back(half);
            let (ca, cb) = (q + (a - q).unit() * reach, q + (b - q).unit() * reach);
            let curve = if round { Curve::arc_tangent(ca, (q - ca).unit(), cb) } else { Curve::line(ca, cb) };
            let fresh = SketchLine::from(curve);
            let cut = SketchLine { id: fresh.id, guid: fresh.guid, curve: fresh.curve, ..lines[i].clone() };
            for (k, far, near) in [(i, a, ca), (j, b, cb)] {
                lines[k].curve = if lines[k].start().dist(q) <= TOL { Curve::line(near, far) } else { Curve::line(far, near) };
            }
            lines.push(cut);
            // An edge the cut takes whole is gone.
            lines.retain(|l| !single(&l.curve) || l.start().dist(l.end()) > TOL);
        }
        Ok(Edited { lines, value: size })
    }

    fn offset_edge(&self, q: P2, to: P2, value: Option<f64>) -> Result<Edited, String> {
        let mut lines = self.pieces();
        let i = piece_at(&lines, q).ok_or("no edge is there")?;
        let c = lines[i].curve.clone();
        if let Curve::Circle { centre, radius } = c {
            let out = centre.dist(to) >= radius;
            let r = value.map_or(centre.dist(to), |v| if out { radius + v } else { radius - v });
            if r <= TOL {
                return Err("nothing is left of the circle".into());
            }
            lines[i].curve = Curve::Circle { centre, radius: r };
            return Ok(Edited { lines, value: (r - radius).abs() });
        }
        if !single(&c) {
            return Err("a line or an arc is moved beside itself; a spline is by its points".into());
        }
        let by = side(&c, to, value);
        let moved = shifted(&c, by).ok_or("nothing is left of the arc")?;
        let mut ends = [moved.start(), moved.end()];
        for (end, was) in [c.start(), c.end()].into_iter().enumerate() {
            let Some(&(k, at_start)) = meeting(&lines, was).iter().find(|(k, _)| *k != i) else { continue };
            let beside = lines[k].curve.clone();
            match single(&beside).then(|| draw::meet(&moved, &beside, ends[end])).flatten() {
                Some(x) => {
                    let far = other(&beside, at_start);
                    if straight(&beside) && (x - far).dot(was - far) <= 0.0 {
                        return Err("the edge it meets isn't that long".into());
                    }
                    lines[k].curve = with_end(&beside, at_start, x);
                    ends[end] = x;
                }
                // The next edge runs on along this one: a step joins them.
                None => lines.push(SketchLine::from(Curve::line(was, ends[end]))),
            }
        }
        if straight(&c) && (ends[1] - ends[0]).dot(c.end() - c.start()) <= 0.0 {
            return Err("nothing is left of the edge there".into());
        }
        lines[i].curve = between(&moved, ends[0], ends[1]);
        Ok(Edited { lines, value: by.abs() })
    }

    fn offset_all(&self, q: P2, to: P2, value: Option<f64>) -> Result<Edited, String> {
        let mut lines = self.pieces();
        let first = piece_at(&lines, q).ok_or("no edge is there")?;
        let run = chain(&lines, first);
        let c = &run.pieces.first().ok_or("no edge is there")?.1;
        let by = side(c, to, value);
        let moved: Vec<Curve> = run
            .pieces
            .iter()
            .map(|(_, c)| if single(c) { shifted(c, by) } else { None })
            .collect::<Option<_>>()
            .ok_or("an arc of it has no room for that, or it has a spline")?;
        let n = moved.len();
        let mut starts: Vec<P2> = moved.iter().map(Curve::start).collect();
        let mut ends: Vec<P2> = moved.iter().map(Curve::end).collect();
        for k in 0..n {
            let next = (k + 1) % n;
            if next == 0 && !run.closed {
                continue;
            }
            let near = (ends[k] + starts[next]) * 0.5;
            // Edges that run on into each other meet where both were moved to.
            let x = if ends[k].dist(starts[next]) <= TOL { Some(near) } else { draw::meet(&moved[k], &moved[next], near) };
            let x = x.ok_or("two of its edges no longer meet there")?;
            (ends[k], starts[next]) = (x, x);
        }
        for (k, (i, was)) in run.pieces.iter().enumerate() {
            if straight(was) && (ends[k] - starts[k]).dot(was.end() - was.start()) <= 0.0 {
                return Err("that is further than its shortest edge has room for".into());
            }
            lines[*i].curve = between(&moved[k], starts[k], ends[k]);
        }
        Ok(Edited { lines, value: by.abs() })
    }

    fn with_node(&self, q: P2, to: P2) -> Result<Edited, String> {
        let mut lines = self.pieces();
        let i = piece_at(&lines, q).ok_or("no edge is there")?;
        let c = lines[i].curve.clone();
        let at = c.at(c.nearest(q).0);
        if !single(&c) {
            // A spline takes a point more.
            let more = c.with_vertex(at).ok_or("a node can't be added there")?;
            let node = more.vertices().into_iter().min_by(|a, b| a.dist(at).total_cmp(&b.dist(at))).ok_or("a node can't be added there")?;
            lines[i].curve = more.moved(node, to);
            return Ok(Edited { lines, value: node.dist(to) });
        }
        let (a, b) = match c.split_at(at) {
            Some((a, Some(b))) => (a.moved(at_end(&a), to), b.moved(b.start(), to)),
            _ => return Err("a node goes between the edge's ends".into()),
        };
        let fresh = SketchLine::from(b);
        let second = SketchLine { id: fresh.id, guid: fresh.guid, curve: fresh.curve, ..lines[i].clone() };
        lines[i].curve = a;
        lines.insert(i + 1, second);
        Ok(Edited { lines, value: at.dist(to) })
    }

    fn bent(&self, q: P2, to: P2, radius: Option<f64>) -> Result<Edited, String> {
        let mut lines = self.pieces();
        let i = piece_at(&lines, q).ok_or("no edge is there")?;
        let c = &lines[i].curve;
        if !single(c) {
            return Err("a line or an arc is bent; a spline is by its points".into());
        }
        let (a, b) = (c.start(), c.end());
        let curve = match radius {
            None => Curve::arc_through(a, b, to),
            Some(r) => {
                let half = a.dist(b) / 2.0;
                if r < half {
                    return Err(format!("an arc between its ends has a radius of {:.0} mm at least", half.ceil()));
                }
                let sweep = 2.0 * (half / r).clamp(-1.0, 1.0).asin().to_degrees();
                Curve::arc(a, b, if (b - a).cross(to - a) > 0.0 { -sweep } else { sweep })
            }
        };
        let value = curve.segments().first().and_then(|s| s.radius()).unwrap_or(0.0);
        lines[i].curve = curve;
        Ok(Edited { lines, value })
    }

    /// Its lines as the one curve a detail line is.
    pub fn joined(lines: &[SketchLine]) -> Option<Curve> {
        match lines {
            [one] => Some(one.curve.clone()),
            many => curves::join(&many.iter().map(|l| l.curve.clone()).collect::<Vec<_>>()),
        }
    }
}

/// One straight line or one arc.
fn single(c: &Curve) -> bool {
    matches!(c, Curve::Poly { points, closed: false, .. } if points.len() == 2)
}

fn straight(c: &Curve) -> bool {
    single(c) && matches!(c, Curve::Poly { arcs, .. } if arcs.iter().all(|a| *a == 0.0))
}

fn at_end(c: &Curve) -> P2 {
    c.end()
}

/// The end of `c` that isn't the one named: its start, or its end.
fn other(c: &Curve, start: bool) -> P2 {
    if start { c.end() } else { c.start() }
}

/// The lines with an end at `p`, each with whether it starts there.
fn meeting(lines: &[SketchLine], p: P2) -> Vec<(usize, bool)> {
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate().filter(|(_, l)| single(&l.curve)) {
        if l.start().dist(p) <= TOL {
            out.push((i, true));
        } else if l.end().dist(p) <= TOL {
            out.push((i, false));
        }
    }
    out
}

/// The line nearest `q`.
fn piece_at(lines: &[SketchLine], q: P2) -> Option<usize> {
    lines.iter().enumerate().map(|(i, l)| (i, l.dist(q))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
}

/// The two straight lines that meet at an angle at `p`: which, the far end of each, and half the angle between them.
fn corner(lines: &[SketchLine], p: P2) -> Option<(usize, usize, P2, P2, f64)> {
    let there = meeting(lines, p);
    let &[(i, a), (j, b)] = there.as_slice() else { return None };
    if !straight(&lines[i].curve) || !straight(&lines[j].curve) {
        return None;
    }
    let (a, b) = (other(&lines[i].curve, a), other(&lines[j].curve, b));
    let half = (a - p).unit().dot((b - p).unit()).clamp(-1.0, 1.0).acos() / 2.0;
    (half > 1e-4 && half < std::f64::consts::FRAC_PI_2 - 1e-4).then_some((i, j, a, b, half))
}

/// Lines that run on from one another, each with where it is and turned to run the chain's way.
struct Run {
    pieces: Vec<(usize, Curve)>,
    closed: bool,
}

/// The chain line `first` is in, from it on, and before it where it is open.
fn chain(lines: &[SketchLine], first: usize) -> Run {
    let mut run = Run { pieces: vec![(first, lines[first].curve.clone())], closed: lines[first].curve.is_closed() };
    let mut used = std::collections::HashSet::from([first]);
    while !run.closed {
        let Some(end) = run.pieces.last().map(|(_, c)| c.end()) else { break };
        if run.pieces.len() > 1 && run.pieces.first().is_some_and(|(_, c)| c.start().dist(end) <= TOL) {
            run.closed = true;
            break;
        }
        let Some((k, start)) = meeting(lines, end).into_iter().find(|(k, _)| !used.contains(k)) else { break };
        used.insert(k);
        run.pieces.push((k, if start { lines[k].curve.clone() } else { lines[k].curve.reversed() }));
    }
    while !run.closed {
        let Some(from) = run.pieces.first().map(|(_, c)| c.start()) else { break };
        let Some((k, start)) = meeting(lines, from).into_iter().find(|(k, _)| !used.contains(k)) else { break };
        used.insert(k);
        run.pieces.insert(0, (k, if start { lines[k].curve.reversed() } else { lines[k].curve.clone() }));
    }
    run
}

/// How far `to` is beside the line from `p` towards `q`.
fn beside(p: P2, q: P2, to: P2) -> f64 {
    (q - p).unit().cross(to - p).abs()
}

/// How far to the left of `c` it is moved to pass through `to`, or by `value` on the side `to` is.
fn side(c: &Curve, to: P2, value: Option<f64>) -> f64 {
    let left = match c.segments().first().map(|s| (s.centre(), s.radius())) {
        Some((Some(o), Some(r))) => {
            let turns_left = matches!(c, Curve::Poly { arcs, .. } if arcs.first().is_some_and(|a| *a > 0.0));
            let out = o.dist(to) - r;
            if turns_left { -out } else { out }
        }
        _ => (c.end() - c.start()).unit().cross(to - c.start()),
    };
    match value {
        Some(v) if left < 0.0 => -v,
        Some(v) => v,
        None => left,
    }
}

/// A line or an arc `by` mm to its left, its ends straight beside where they were.
fn shifted(c: &Curve, by: f64) -> Option<Curve> {
    let s = c.segments().into_iter().next()?;
    let (Some(o), Some(r)) = (s.centre(), s.radius()) else {
        let n = (c.end() - c.start()).unit().perp() * by;
        return Some(Curve::line(c.start() + n, c.end() + n));
    };
    let Curve::Poly { arcs, .. } = c else { return None };
    let sweep = arcs.first().copied()?;
    let wide = if sweep > 0.0 { r - by } else { r + by };
    let at = |p: P2| o + (p - o) * (wide / r);
    (wide > TOL).then(|| Curve::arc(at(c.start()), at(c.end()), sweep))
}

/// `c`, a line or an arc, from `a` to `b` on the line or circle it runs along.
fn between(c: &Curve, a: P2, b: P2) -> Curve {
    match c.segments().first().and_then(|s| s.centre()) {
        Some(o) => Curve::arc_centred(o, a, b, matches!(c, Curve::Poly { arcs, .. } if arcs.first().is_some_and(|s| *s > 0.0))),
        None => Curve::line(a, b),
    }
}

/// `c` with its start, or its end, at `x`.
fn with_end(c: &Curve, start: bool, x: P2) -> Curve {
    if start { between(c, x, c.end()) } else { between(c, c.start(), x) }
}

#[cfg(test)]
#[path = "contour/tests.rs"]
mod tests;
