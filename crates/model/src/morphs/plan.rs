//! A morph edited in a plan: what stands over a point of the plan is one node of it there, and what stands over a line one edge.

use super::Morph;
use crate::contour::Action;
use crate::contour::Edit;
use crate::contour::Part;
use crate::geom::P2;
use crate::polyhedron::EdgeKind;
use crate::polyhedron::Polyhedron;
use crate::shared::Shared;
use crate::view3d::P3;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// The most edges of a body edited in a plan: past it, they are too close to tell.
const MOST: usize = 4_000;

/// Places nearer than this are one, mm.
const SAME: f64 = 0.05;

/// What an edit makes: the body, its lines in the plan, and how much the edit was.
type Made = (Polyhedron, Vec<(P2, P2)>, f64);

/// The panels of a corner or an edge rounded there.
const PANELS: u32 = 8;

/// A morph's body as a plan has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Flat {
    body: Shared<Polyhedron>,
    at: P2,
    along: P2,
}

fn flat(p: P3) -> P2 {
    P2(p[0], p[1])
}

/// How far `q` is from the segment from `a` to `b`, and how much of the way along it.
fn off(q: P2, a: P2, b: P2) -> (f64, f64) {
    let way = b - a;
    let t = ((q - a).dot(way) / way.dot(way).max(1e-12)).clamp(0., 1.);
    (q.dist(a + way * t), t)
}

impl Flat {
    /// Morph `s` in a plan; none for one of too many edges.
    pub fn of(s: &Morph) -> Option<Flat> {
        (s.body.points.len() <= MOST).then(|| Flat { body: s.body.clone(), at: s.at, along: crate::model::heading(s.angle) })
    }

    fn out(&self, p: P2) -> P2 {
        self.at + self.along * p.0 + self.along.perp() * p.1
    }

    fn turned(&self, way: P2) -> P2 {
        P2(way.dot(self.along), way.dot(self.along.perp()))
    }

    /// The lines its hard edges are in the plan, where they stand, each once.
    pub fn lines(&self) -> Vec<(P2, P2)> {
        self.lines_of(&self.body)
    }

    fn lines_of(&self, body: &Polyhedron) -> Vec<(P2, P2)> {
        let kinds = body.kinds();
        let spot = |p: P2| ((p.0 / SAME).round() as i64, (p.1 / SAME).round() as i64);
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for ends in body.joins().into_keys().filter(|e| kinds.get(e).is_none_or(|k| *k == EdgeKind::Hard)) {
            let [a, b] = ends.map(|p| flat(body.point(p)));
            let key = [spot(a), spot(b)];
            if key[0] != key[1] && seen.insert([key[0].min(key[1]), key[0].max(key[1])]) {
                out.push((self.out(a), self.out(b)));
            }
        }
        out
    }

    /// Its points over `p`, in its own axes.
    fn over(&self, p: P2) -> Vec<u32> {
        (0..self.body.points.len() as u32).filter(|i| flat(self.body.point(*i)).dist(p) <= SAME).collect()
    }

    /// The edges that stand on end over `p`.
    fn upright(&self, p: P2) -> Vec<[u32; 2]> {
        let over: BTreeSet<u32> = self.over(p).into_iter().collect();
        self.body.joins().into_keys().filter(|e| e.iter().all(|i| over.contains(i))).collect()
    }

    /// The line under `q`, and the edges over it: its ends in its own axes.
    fn line_at(&self, q: P2) -> Option<(P2, P2)> {
        let ends = self.body.joins().into_keys().map(|e| e.map(|p| flat(self.body.point(p)))).filter(|[a, b]| a.dist(*b) > SAME);
        let near = ends.map(|[a, b]| (off(q, a, b).0, a, b)).min_by(|a, b| a.0.total_cmp(&b.0))?;
        Some((near.1, near.2))
    }

    /// The edges that lie over the line from `a` to `b`, whole.
    fn along(&self, a: P2, b: P2) -> Vec<[u32; 2]> {
        let same = |p: P2, q: P2| p.dist(q) <= SAME;
        let on = |[i, j]: &[u32; 2]| {
            let (p, q) = (flat(self.body.point(*i)), flat(self.body.point(*j)));
            same(p, a) && same(q, b) || same(p, b) && same(q, a)
        };
        self.body.joins().into_keys().filter(on).collect()
    }

    /// What can be done at `part`, what a click there does first.
    pub fn actions(&self, part: Part) -> Vec<Action> {
        let local = |p: P2| self.turned(p - self.at);
        match part {
            Part::Node(p) => {
                let round = self.body.closed() && !self.upright(local(p)).is_empty();
                let corner: &[Action] = if round { &[Action::Fillet, Action::Chamfer] } else { &[] };
                [Action::MoveNode].into_iter().chain(corner.iter().copied()).chain([Action::RemoveNode]).collect()
            }
            Part::Edge(_) => vec![Action::OffsetEdge, Action::AddNode, Action::CurveEdge],
        }
    }

    /// Its body and its lines after `edit`, and how much that was. An error says what is in the way.
    pub fn edited(&self, edit: &Edit) -> Result<Made, String> {
        let local = |p: P2| self.turned(p - self.at);
        let (at, to) = (local(edit.part.at()), local(edit.to));
        let mut body = Polyhedron::clone(&self.body);
        let value = match (edit.action, edit.part) {
            (Action::MoveNode, Part::Node(_)) => {
                let by = to - at;
                if by.dot(by) > 0. {
                    body.shift(&self.over(at), [by.0, by.1, 0.])?;
                }
                at.dist(to)
            }
            (Action::RemoveNode, Part::Node(_)) => {
                let mut over = self.over(at);
                over.sort_unstable_by(|a, b| b.cmp(a));
                over.into_iter().try_for_each(|p| body.remove_point(p))?;
                0.
            }
            (Action::Fillet | Action::Chamfer, Part::Node(_)) => {
                let edges = self.upright(at);
                let half = edges.iter().find_map(|e| self.half_corner(e)).ok_or("no edge stands there to round")?;
                let round = edit.action == Action::Fillet;
                // Through the pointer: the arc's middle, or the cut's, is as far from the corner as it is.
                let reach = if round { half.sin() / (1. - half.sin()).max(1e-6) } else { 1. / half.cos().max(1e-6) };
                let size = edit.value.unwrap_or(at.dist(to) * reach);
                if size > SAME {
                    body.fillet(&edges, size, if round { PANELS } else { 1 })?;
                }
                size
            }
            (Action::OffsetEdge, Part::Edge(_)) => {
                let (a, b) = self.line_at(at).ok_or("no edge is there")?;
                let side = (b - a).unit().perp();
                let way = (to - a).dot(side);
                let by = edit.value.map_or(way, |v| if way < 0. { -v } else { v });
                if by.abs() > SAME {
                    body.place(&self.beside(a, b, side * by)?)?;
                }
                by.abs()
            }
            (Action::AddNode, Part::Edge(_)) => {
                let (a, b) = self.line_at(at).ok_or("no edge is there")?;
                let t = off(at, a, b).1;
                let mut new = Vec::new();
                for [i, j] in self.along(a, b) {
                    let (p, q) = (self.body.point(i), self.body.point(j));
                    let t = if flat(p).dist(a) <= SAME { t } else { 1. - t };
                    new.push(body.insert(i, j, std::array::from_fn(|k| p[k] + (q[k] - p[k]) * t))?);
                }
                let by = to - at;
                if by.dot(by) > SAME * SAME {
                    body.shift(&new, [by.0, by.1, 0.])?;
                }
                at.dist(to)
            }
            (Action::CurveEdge, Part::Edge(_)) => {
                let (a, b) = self.line_at(at).ok_or("no edge is there")?;
                let (half, middle) = (a.dist(b) / 2., (a + b) * 0.5);
                let side = (b - a).unit().perp();
                let mut rise = (to - middle).dot(side);
                if let Some(r) = edit.value {
                    if r < half {
                        return Err(format!("the radius of an arc over this edge is at least {half:.1} mm"));
                    }
                    rise = (r - (r * r - half * half).sqrt()).copysign(rise);
                }
                if rise.abs() <= SAME {
                    return Ok((body, self.lines(), 0.));
                }
                let via = middle + side * rise;
                let over = self.along(a, b).into_iter().map(|[i, j]| {
                    let z = (self.body.point(i)[2] + self.body.point(j)[2]) / 2.;
                    ([i, j], [via.0, via.1, z])
                });
                body.arch(&over.collect::<Vec<_>>(), 2 * PANELS)?;
                (half * half + rise * rise) / (2. * rise.abs())
            }
            (action, _) => return Err(format!("`{}` isn't done to a morph there", action.name())),
        };
        let lines = self.lines_of(&body);
        Ok((body, lines, value))
    }

    /// Half the angle between the two faces an edge joins, inside the body.
    fn half_corner(&self, e: &[u32; 2]) -> Option<f64> {
        let joins = self.body.joins();
        let [f, g] = joins.get(e)?[..] else { return None };
        let turn = crate::view3d::dot(self.body.normal(f), self.body.normal(g)).clamp(-1., 1.).acos();
        Some((std::f64::consts::PI - turn) / 2.)
    }

    /// Where the points over the line from `a` to `b` go when it moves `by` beside itself: along the one other line that
    /// leaves each end, or straight across where there are more.
    fn beside(&self, a: P2, b: P2, by: P2) -> Result<Vec<(u32, P3)>, String> {
        let mut moves: BTreeMap<u32, P3> = BTreeMap::new();
        let side = by.unit();
        for (end, other) in [(a, b), (b, a)] {
            let over = self.over(end);
            let mut ways: Vec<P2> = Vec::new();
            for [i, j] in self.body.joins().into_keys() {
                let far = if over.contains(&i) { j } else { i };
                if over.contains(&i) == over.contains(&j) {
                    continue;
                }
                let way = (flat(self.body.point(far)) - end).unit();
                if flat(self.body.point(far)).dist(other) > SAME && !ways.iter().any(|w| w.cross(way).abs() < 1e-6) {
                    ways.push(way);
                }
            }
            let across = match ways[..] {
                [way] if way.dot(side).abs() > 0.05 => way * (by.dot(side) / way.dot(side)),
                _ => by,
            };
            for p in over {
                let at = self.body.point(p);
                moves.insert(p, [at[0] + across.0, at[1] + across.1, at[2]]);
            }
        }
        Ok(moves.into_iter().collect())
    }
}
