//! The shapes under a moving pointer. Only the current immutable model
//! and view can lend them. The choice of targets still runs at every
//! position, with that frame's exclusions, reach, settings and guides.

use super::*;
use crate::component_geometry::Components;
use crate::model::Component;
use crate::object::Mark;
use std::collections::HashMap;
use std::sync::{Arc, Weak};

#[derive(Default)]
pub struct Cursor {
    owner: Weak<Model>,
    view: Id,
    look: Look,
    nearby: Nearby,
}

impl Cursor {
    #[allow(clippy::too_many_arguments)]
    pub fn snap_without(
        &mut self,
        m: &Arc<Model>,
        view: Id,
        p: P2,
        reach: Reach,
        from: &[P2],
        square: bool,
        o: &Snaps,
        under: &[(P2, P2)],
        avoid: &BTreeSet<Id>,
    ) -> Found {
        if self.view != view || !self.owner.ptr_eq(&Arc::downgrade(m)) {
            self.owner = Arc::downgrade(m);
            self.view = view;
            self.look = Look::visibility(m, view);
            self.nearby = Nearby::default();
        }
        // A sweep across the entire building must not retain every
        // evaluated object. Discard old shapes between picks.
        self.nearby.trim();
        pick(m, view, p, reach, from, square, o, under, avoid, &self.look, &mut self.nearby)
    }
}

type BoxAndOrigin = (Option<[[f64; 3]; 2]>, Option<P2>);

#[derive(Default)]
pub(super) struct Nearby {
    pub(super) boxes: HashMap<Id, BoxAndOrigin>,
    pub(super) holes: HashMap<Id, Option<walls::Hole>>,
    walls: HashMap<Id, Vec<P2>>,
    objects: HashMap<Id, Symbol>,
    points: usize,
}

impl Nearby {
    fn trim(&mut self) {
        if self.boxes.len() + self.holes.len() + self.walls.len() > 4096 || self.objects.len() > MAX_COMPONENTS * 4 || self.points > 131_072
        {
            *self = Self::default();
        }
    }

    pub(super) fn wall(&mut self, m: &Model, id: Id) -> &[P2] {
        self.walls.entry(id).or_insert_with(|| {
            let ring = walls::outline_in(m, id, None);
            self.points += ring.len();
            ring
        })
    }

    pub(super) fn symbol(&mut self, m: &Model, id: Id, c: &Component, components: &mut Components) -> &Symbol {
        self.objects.entry(id).or_insert_with(|| {
            let rings = components.plan_rings(c);
            let nodes = object_nodes(c, rings.iter().flatten().copied());
            let mut snaps = Vec::new();
            let marks = m.component_marks_at(c, None, Some(&mut |point| snaps.push(point.at)));
            let mut strokes = Vec::new();
            for (mark, _) in marks {
                match mark {
                    Mark::Line(pts) => strokes.push(Stroke::Line(pts)),
                    Mark::Dot { centre, .. } => strokes.push(Stroke::Point(centre, Kind::Centre)),
                    Mark::Label { at, .. } => strokes.push(Stroke::Point(at, Kind::Anchor)),
                    Mark::Fill { rings, .. } => strokes.extend(rings.into_iter().map(Stroke::Ring)),
                    Mark::Mask(_) => {}
                }
            }
            self.points += snaps.len()
                + rings.iter().map(|r| r.len() + 2).sum::<usize>()
                + strokes
                    .iter()
                    .map(|s| match s {
                        Stroke::Line(pts) | Stroke::Ring(pts) => pts.len() + 2,
                        Stroke::Point(..) => 2,
                    })
                    .sum::<usize>();
            Symbol { nodes, rings, snaps, strokes }
        })
    }
}

enum Stroke {
    Line(Vec<P2>),
    Ring(Vec<P2>),
    Point(P2, Kind),
}

pub(super) struct Symbol {
    nodes: Option<[P2; 9]>,
    rings: Vec<Vec<P2>>,
    snaps: Vec<P2>,
    strokes: Vec<Stroke>,
}

impl Symbol {
    pub(super) fn lend(&self, s: &mut Scene, id: Id, near: impl Fn(&[P2]) -> bool) {
        if let Some(nodes) = self.nodes {
            for (i, p) in nodes.into_iter().enumerate() {
                let kind = if i == 4 {
                    Kind::Centre
                } else if i % 2 == 0 {
                    Kind::Endpoint
                } else {
                    Kind::Midpoint
                };
                s.points.push((p, kind, Some(id)));
            }
        }
        for ring in &self.rings {
            s.ring(ring, Some(id));
        }
        for &p in &self.snaps {
            if near(&[p]) {
                s.points.push((p, Kind::Endpoint, Some(id)));
            }
        }
        for stroke in &self.strokes {
            match stroke {
                Stroke::Line(pts) => {
                    for w in pts.windows(2) {
                        s.segment(w[0], w[1], Some(id));
                    }
                }
                Stroke::Point(p, kind) => s.points.push((*p, *kind, Some(id))),
                Stroke::Ring(ring) => s.ring(ring, Some(id)),
            }
        }
    }
}
