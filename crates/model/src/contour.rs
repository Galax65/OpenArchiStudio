//! An element's contour edited where it stands: a node moved, rounded, cut across or taken away, an edge moved beside itself,
//! bent or given a node, or every edge moved at once. The window draws what [`Contour::edited`] gives while the pointer moves,
//! and `edit_contour` makes the same.

use crate::curves::{self, Curve};
use crate::draw;
use crate::geom::P2;
use crate::ids::{Guid, Id};
use crate::model::{Element, MAX_COORD, Model, TOL};
use crate::morphs::plan::Flat;
use crate::shaped::Top;
use crate::sketch::{self, SketchLine};
use crate::walls::{self, Plane};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

mod polygon;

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
    /// An arc leaving the end closest to the pick in the direction of the pointer.
    TangentEdge,
    /// An arc made straight.
    StraightenEdge,
    /// Every edge of the outline moved beside itself, as far.
    OffsetAll,
}

impl Action {
    /// Every one, by the name a command gives it.
    pub const ALL: [(&'static str, Action); 10] = [
        ("move_node", Action::MoveNode),
        ("fillet", Action::Fillet),
        ("chamfer", Action::Chamfer),
        ("remove_node", Action::RemoveNode),
        ("offset_edge", Action::OffsetEdge),
        ("add_node", Action::AddNode),
        ("curve_edge", Action::CurveEdge),
        ("tangent_edge", Action::TangentEdge),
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
    /// An outline of straight edges: a toposolid's, a mass's, a property line.
    Ring,
    /// A railing's path, straight from node to node.
    Path,
    /// One straight line from end to end: a beam's, a pipe's or another run's, a room separator.
    Axis,
}

impl Kind {
    /// Whether its edges are straight and stay so.
    fn straight(self) -> bool {
        matches!(self, Kind::Ring | Kind::Path | Kind::Axis)
    }

    /// Whether it goes round, and so has edges to be moved all at once.
    fn closed(self) -> bool {
        matches!(self, Kind::Sketch | Kind::Ring)
    }
}

/// A line a view shows an element by, and what of its contour a point of it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Side {
    pub shown: Curve,
    pub takes: Takes,
}

/// The part of a contour one of its [`Side`]s stands for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Takes {
    /// The edge of that number: the point of it nearest.
    Edge(usize),
    /// The node there: the short side across a wall's end.
    Node(P2),
}

/// What of a contour a point is by: the place a view shows, and the part of the contour it takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Near {
    pub shown: P2,
    pub part: Part,
    /// Which of [`Contour::sides`] it is on; none at a node.
    pub side: Option<usize>,
}

/// The lines of an element's contour, in plan.
#[derive(Clone, Debug, PartialEq)]
pub struct Contour {
    pub kind: Kind,
    pub lines: Vec<SketchLine>,
    /// The outline a view shows round a line with a width, a wall's or a beam's: its faces stand for the line, its corners for the
    /// ends.
    pub rim: Vec<P2>,
    /// The straight walls that meet a wall at one of its ends, whose lines follow its own: a corner is rounded with one.
    pub joined: Vec<(Id, SketchLine)>,
    /// A morph's body.
    pub body: Option<Flat>,
}

/// A height an element's contour stands at in space: a slab's top or its underside, a wall's base or its top.
#[derive(Clone, Debug)]
pub struct Tier {
    /// The contour as it is there: a leaning wall's faces are elsewhere at its top.
    pub contour: Contour,
    plane: Plane,
    /// The top of a slab with a shape, and how far under it this is.
    shaped: Option<(Arc<Result<Top, String>>, f64)>,
}

impl Tier {
    fn new(contour: &Contour, plane: Plane) -> Tier {
        Tier { contour: contour.clone(), plane, shaped: None }
    }

    /// Where plan point `q` is at this height.
    pub fn at(&self, q: P2) -> [f64; 3] {
        let shaped = self.shaped.as_ref().and_then(|(top, under)| Some((top.as_ref().as_ref().ok()?.over(q)?, under)));
        [q.0, q.1, shaped.map_or_else(|| self.plane.at(q), |(plane, under)| plane.at(q) - under)]
    }

    /// The plane an edit of a part at `q` moves over: this height's, there.
    pub fn plane(&self, q: P2) -> Plane {
        if self.shaped.is_some() { Plane::flat(self.at(q)[2]) } else { self.plane }
    }
}

/// How sharply a wall's outline turns at a corner, degrees: a round one's chords turn less.
const CORNER: f64 = 15.0;

impl Contour {
    fn new(kind: Kind, lines: Vec<SketchLine>) -> Contour {
        Contour { kind, lines, rim: Vec::new(), joined: Vec::new(), body: None }
    }

    /// Element `id`'s contour, where it is of a kind edited by one.
    pub fn of(m: &Model, id: Id) -> Option<Contour> {
        let outline = |sketch: &[SketchLine], ring: &[P2], holes: &[Vec<P2>]| {
            if !sketch.is_empty() && sketch::draws(sketch, ring, holes) { sketch.to_vec() } else { sketch::lines_of(ring, holes) }
        };
        if let Some(Element::Morph(s)) = m.elements.get(id) {
            let body = Flat::of(s)?;
            let lines: Vec<SketchLine> = body.lines().into_iter().map(|(a, b)| Curve::line(a, b).into()).collect();
            return (!lines.is_empty()).then_some(Contour { body: Some(body), ..Contour::new(Kind::Morph, lines) });
        }
        let e = m.elements.get(id)?;
        let (kind, lines) = match e {
            Element::Floor(f) => (Kind::Sketch, outline(&f.sketch, &f.boundary, &f.openings)),
            Element::Ceiling(c) => (Kind::Sketch, outline(&c.sketch, &c.boundary, &c.openings)),
            Element::Roof(r) if r.extrusion.is_none() => (Kind::Sketch, outline(&r.sketch, &r.boundary, &r.courtyards)),
            Element::Shaft(s) => (Kind::Sketch, outline(&s.sketch, &s.boundary, &s.openings)),
            Element::Shell(s) => (Kind::Sketch, s.plan_lines(m)),
            Element::FilledRegion(r) => (Kind::Sketch, r.sketch.clone()),
            Element::DetailLine(l) => (Kind::Line, vec![l.curve.clone().into()]),
            Element::Wall(w) => (Kind::Wall, vec![Curve::arc(w.start, w.end, w.arc).into()]),
            Element::Toposolid(t) => (Kind::Ring, sketch::lines_of(&t.boundary, &[])),
            Element::Mass(x) if x.top.is_none() => (Kind::Ring, sketch::lines_of(&x.boundary, &[])),
            Element::PropertyLine(l) => (Kind::Ring, sketch::lines_of(&l.points, &[])),
            Element::Railing(r) if r.host.is_none() => {
                (Kind::Path, r.path.windows(2).filter_map(|w| w.first().zip(w.last())).map(|(a, b)| Curve::line(*a, *b).into()).collect())
            }
            Element::RoomSeparator(l) => (Kind::Axis, vec![Curve::line(l.start, l.end).into()]),
            // An upright one has no line in plan.
            _ => match e.run() {
                Some(r) if r.start.dist(r.end) > TOL => (Kind::Axis, vec![Curve::line(r.start, r.end).into()]),
                _ => return None,
            },
        };
        let rim = match e {
            Element::Wall(_) => walls::outline(m, id),
            _ => e.run().and_then(|_| m.run_geom(e)).map(|g| g.footprint()).unwrap_or_default(),
        };
        let joined = match e {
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
        (!lines.is_empty()).then_some(Contour { rim, joined, ..Contour::new(kind, lines) })
    }

    /// A wall's line with those that meet it, among which its corners are rounded.
    fn with_joined(&self) -> Contour {
        let lines = self.lines.iter().cloned().chain(self.joined.iter().map(|(_, l)| l.clone())).collect();
        Contour::new(self.kind, lines)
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

    /// Where it stands in space, lowest first: none for what has no place there (a detail line, a region), and for a morph, whose body is
    /// edited there itself.
    pub fn tiers(&self, m: &Model, id: Id) -> Vec<Tier> {
        let over = |level: Guid, by: f64| Plane::flat(m.elevation(level) + by);
        let up = |plane: Plane, by: f64| Plane { z: plane.z + by, ..plane };
        let Some(e) = m.elements.get(id) else { return Vec::new() };
        let planes = match e {
            Element::Floor(_) | Element::Toposolid(_) => {
                let Ok(f) = m.shapeable(id) else { return Vec::new() };
                let depth = match e {
                    Element::Toposolid(t) => m.toposolid_thickness(t),
                    _ => m.floor_depth(&f),
                };
                let top = m.floor_top(&f);
                let mut tiers = vec![Tier::new(self, up(top, -depth)), Tier::new(self, top)];
                if !f.shape.is_empty() {
                    let shaped = m.shaped_top(&f);
                    // A type with a layer of its own depth is level underneath.
                    let level = matches!(e, Element::Floor(_)) && m.floor_under(&f).is_some();
                    for (tier, under) in tiers.iter_mut().zip([depth, 0.0]).skip(usize::from(level)) {
                        tier.shaped = Some((Arc::clone(&shaped), under));
                    }
                }
                tiers.retain(|t| t.plane.z.is_finite());
                return tiers;
            }
            Element::Wall(w) => {
                let length = w.axis().length();
                let run = w.end - w.start;
                // Through its height at either end.
                let through = |at: fn(&Model, &crate::model::Wall, f64) -> f64| {
                    let (a, b) = (at(m, w, 0.0), at(m, w, length));
                    let g = run * ((b - a) / run.dot(run).max(TOL));
                    Plane { z: a - g.dot(w.start), g }
                };
                let planes = [(through(walls::base_at), 1.0), (through(walls::top_at), -1.0)];
                let tiers = planes.into_iter().filter(|(p, _)| p.z.is_finite() && p.g.length().is_finite());
                // Its outline just inside its height, where the walls it meets are too.
                return tiers
                    .map(|(plane, inside)| {
                        let rim = walls::outline_at(m, id, plane.at(w.start) + inside);
                        Tier::new(&Contour { rim, ..self.clone() }, plane)
                    })
                    .collect();
            }
            Element::Ceiling(c) => {
                let under = over(c.level, c.offset);
                vec![under, up(under, m.types.ceiling.get(&c.type_name).map_or(0.0, |t| t.thickness))]
            }
            Element::Mass(x) => {
                let (bottom, top) = m.span(x.level, x.base_offset, x.top_level, x.height);
                vec![Plane::flat(bottom), Plane::flat(top)]
            }
            Element::Railing(r) => {
                let base = over(r.level, r.base_offset);
                vec![base, up(base, m.types.railing.get(&r.type_name).map_or(0.0, |t| t.height))]
            }
            Element::RoomSeparator(l) => vec![over(l.level, 0.0)],
            Element::PropertyLine(l) => vec![over(l.level, 0.0)],
            Element::Roof(_) | Element::Shaft(_) | Element::Shell(_) => m.sketch_plane(id).into_iter().collect(),
            _ => {
                let Some(g) = m.run_geom(e) else { return Vec::new() };
                let (a, b) = (P2(g.a[0], g.a[1]), P2(g.b[0], g.b[1]));
                let slope = (b - a) * ((g.b[2] - g.a[2]) / (b - a).dot(b - a).max(TOL));
                let axis = Plane { z: g.a[2] - slope.dot(a), g: slope };
                vec![up(axis, -g.half()), up(axis, g.half())]
            }
        };
        planes.into_iter().filter(|p| p.z.is_finite() && p.g.length().is_finite()).map(|p| Tier::new(self, p)).collect()
    }

    /// The corners of its rim, each with the end of its line that it stands for: none for one far from both.
    fn rim_corners(&self) -> Vec<(usize, P2, Option<P2>)> {
        let Some(axis) = self.lines.first().map(|l| &l.curve) else { return Vec::new() };
        let n = self.rim.len();
        let wide = self.rim.iter().map(|p| axis.dist(*p)).fold(0.0, f64::max);
        let turn = |i: usize| {
            let (a, p, b) = (self.rim[(i + n - 1) % n], self.rim[i], self.rim[(i + 1) % n]);
            (p - a).unit().dot((b - p).unit()).clamp(-1.0, 1.0).acos().to_degrees()
        };
        let end = |p: P2| {
            let ends = [axis.start(), axis.end()].into_iter();
            ends.min_by(|a, b| a.dist(p).total_cmp(&b.dist(p))).filter(|e| e.dist(p) <= 3.0 * wide + TOL)
        };
        (0..n).filter(|&i| turn(i) >= CORNER).map(|i| (i, self.rim[i], end(self.rim[i]))).collect()
    }

    /// The points a view shows it by, each with the node it takes: its nodes, and the corners of its rim.
    pub fn corners(&self) -> Vec<(P2, P2)> {
        let rim = self.rim_corners().into_iter().filter_map(|(_, p, end)| Some((p, end?)));
        self.nodes().into_iter().map(|p| (p, p)).chain(rim).collect()
    }

    /// The lines a view shows it by: its edges, as [`Contour::edges`] counts them, then the sides of its rim.
    pub fn sides(&self) -> Vec<Side> {
        let own = self.edges().into_iter().enumerate();
        let mut out: Vec<Side> = own.map(|(i, shown)| Side { shown, takes: Takes::Edge(i) }).collect();
        let (corners, n) = (self.rim_corners(), self.rim.len());
        for (k, &(i, _, end)) in corners.iter().enumerate() {
            let (j, _, other) = corners[(k + 1) % corners.len()];
            let steps = if j > i { j - i } else { j + n - i };
            let points: Vec<P2> = (0..=steps).map(|s| self.rim[(i + s) % n]).collect();
            let takes = match (end, other) {
                (Some(a), Some(b)) if a == b => Takes::Node(a),
                _ => Takes::Edge(0),
            };
            out.push(Side { shown: Curve::Poly { points, arcs: Vec::new(), closed: false }, takes });
        }
        out
    }

    /// The part of the contour that point `shown` of side `side` takes.
    pub fn taken(&self, side: &Side, shown: P2) -> Part {
        match side.takes {
            Takes::Node(p) => Part::Node(p),
            Takes::Edge(i) => {
                let on = self.edges().get(i).map_or(shown, |edge| edge.at(edge.nearest(shown).0));
                Part::Edge(on)
            }
        }
    }

    /// The node within `node` mm of `q`, else the edge within `edge`, as a view shows them.
    pub fn near(&self, q: P2, node: f64, edge: f64) -> Option<Near> {
        let corners = self.corners().into_iter().filter(|(p, _)| p.dist(q) <= node);
        if let Some((shown, at)) = corners.min_by(|a, b| a.0.dist(q).total_cmp(&b.0.dist(q))) {
            return Some(Near { shown, part: Part::Node(at), side: None });
        }
        let own = self.edge_near(q, edge).map(|(i, p)| Near { shown: p, part: Part::Edge(p), side: Some(i) });
        if self.rim.is_empty() {
            return own;
        }
        let sides = self.sides();
        let rim = sides.iter().enumerate().skip(self.edges().len()).map(|(i, s)| (i, s, s.shown.at(s.shown.nearest(q).0)));
        let rim = rim.filter(|(.., p)| p.dist(q) <= edge).min_by(|a, b| a.2.dist(q).total_cmp(&b.2.dist(q)));
        let rim = rim.map(|(i, side, shown)| Near { shown, part: self.taken(side, shown), side: Some(i) });
        own.into_iter().chain(rim).min_by(|a, b| a.shown.dist(q).total_cmp(&b.shown.dist(q)))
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
            Part::Node(_) if self.kind == Kind::Axis => out.push(Action::MoveNode),
            Part::Edge(_) if self.kind == Kind::Axis => out.push(Action::OffsetEdge),
            Part::Node(p) => {
                out.push(Action::MoveNode);
                let there = meeting(&pieces, p);
                let open = matches!(self.kind, Kind::Line | Kind::Path);
                // An end of an open line goes with its segment.
                if there.len() == 1 && open && pieces.len() > 1 {
                    out.push(Action::RemoveNode);
                }
                if there.len() == 2 {
                    let straight = there.iter().all(|&(i, _)| straight(&pieces[i].curve));
                    if straight && !self.kind.straight() {
                        out.push(Action::Fillet);
                    }
                    if straight {
                        out.push(Action::Chamfer);
                    }
                    if pieces.len() > 3 || open {
                        out.push(Action::RemoveNode);
                    }
                    if self.kind.closed() {
                        out.push(Action::OffsetAll);
                    }
                }
            }
            Part::Edge(q) => {
                let Some(i) = piece_at(&pieces, q) else { return out };
                match &pieces[i].curve {
                    c if single(c) => {
                        out.extend([Action::OffsetEdge, Action::AddNode]);
                        if !self.kind.straight() {
                            out.extend([Action::CurveEdge, Action::TangentEdge]);
                        }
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
            (Action::CurveEdge | Action::TangentEdge, Part::Edge(q)) => self.bent(q, to, value, action == Action::TangentEdge)?,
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
        if there.len() < 2 && matches!(self.kind, Kind::Line | Kind::Path) && lines.len() > 1 {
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
        if lines.len() <= 3 && self.kind.closed() || a.dist(b) <= TOL {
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

    /// The tangent starts at the end nearer the original click, even when the cursor crosses the midpoint.
    pub fn tangent_origin(&self, q: P2) -> Option<P2> {
        let pieces = self.pieces();
        let c = &pieces[piece_at(&pieces, q)?].curve;
        Some(if c.start().dist(q) <= c.end().dist(q) { c.start() } else { c.end() })
    }

    fn bent(&self, q: P2, to: P2, radius: Option<f64>, tangent: bool) -> Result<Edited, String> {
        let mut lines = self.pieces();
        let i = piece_at(&lines, q).ok_or("no edge is there")?;
        let c = &lines[i].curve;
        if !single(c) {
            return Err("a line or an arc is bent; a spline is by its points".into());
        }
        let (a, b) = (c.start(), c.end());
        let curve = match radius {
            None if tangent => {
                let from = self.tangent_origin(q).ok_or("no end for the tangent")?;
                let dir = to - from;
                if dir.length() <= TOL {
                    return Err("give the direction of the tangent".into());
                }
                if from == a { Curve::arc_tangent(a, dir, b) } else { Curve::arc_tangent(b, dir, a).reversed() }
            }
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

    /// Its lines' points in turn, for an outline (each corner once) or a path of straight edges.
    pub fn run(lines: &[SketchLine]) -> Vec<P2> {
        if lines.is_empty() {
            return Vec::new();
        }
        let run = chain(lines, 0);
        let mut out: Vec<P2> = run.pieces.iter().map(|(_, c)| c.start()).collect();
        if !run.closed {
            out.extend(run.pieces.last().map(|(_, c)| c.end()));
        }
        out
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
