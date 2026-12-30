//! The action panel in the 3D view (`canvas/contours.rs`): which corner or edge of a wall, a slab or another element edited by its
//! contour is under the pointer, in front of all else there, and where the pointer takes it: over the plane of the height it was taken
//! at, as Archicad moves a node in 3D. An upright edge is the corner it stands on.
use super::morphs::under;
use super::*;
use crate::canvas::contours::{Board, EDGE, NODE, Shows, Spot};
use openarchistudio_core::contour::{Part, Tier};
use openarchistudio_core::walls::Plane;

/// How many of the nearest corners and edges are looked at for one that nothing hides.
const TRIED: usize = 8;

impl BimApp {
    /// The 3D view as contours are edited in it, while its camera stands.
    pub(super) fn space_board(&self, rect: Rect) -> Option<Board> {
        let (cam, ppp) = (self.orbit.camera?, self.orbit.ppp);
        Some(Board { key: self.active_3d().unwrap_or_default(), rect, shows: Shows::Space { cam, ppp } })
    }

    /// Whether the 3D view's pointer is free to take a contour by its parts.
    pub(super) fn contours_ready(&self) -> bool {
        let o = &self.orbit;
        !self.passive
            && !self.ac.orbit
            && !self.ac.marquee
            && self.ac.selection_corner.is_none()
            && self.sketch.is_none()
            && self.roof_edge_edit.is_none()
            && self.shaping().is_none()
            && self.work_plane_picking().is_none()
            && o.fly.is_none()
            && o.drag.is_none()
            && o.grip.is_none()
            && o.boxing.is_none()
            && o.handle.is_none()
            && o.placement_drag.is_none()
    }

    /// The corner or edge of `shapes`, by the heights each one's contour stands at, that shows nearest `pos`, else a point an element
    /// with no contour is moved by.
    pub(crate) fn spot_in_space(&self, m: &Model, board: &Board, pos: Pos2, shapes: &[(Id, Arc<Vec<Tier>>)], held: bool) -> Option<Spot> {
        let Shows::Space { cam, ppp } = &board.shows else { return None };
        let px = (f64::from((pos.x - board.rect.left()) * ppp), f64::from((pos.y - board.rect.top()) * ppp));
        let look = self.orbit.look(m);
        let scene = self.orbit.scene.as_ref().map(|(_, s)| s.as_ref());
        // Something showing at every pixel round it is nearer than it is: it is behind that, or round the element's other side. A
        // wall's edge is one only where the wall itself shows by it: its top may be cut by a profile or a roof, its foot by a door.
        let hidden = |id: Id, q: P3| {
            let (x, y, z) = cam.project(q);
            let Some(picker) = self.orbit.picker.as_ref() else { return false };
            let near = 1. + cam.slack(3., z);
            let round = [(0., 0.), (-1., 0.), (1., 0.), (0., -1.), (0., 1.), (-1., -1.), (1., -1.), (-1., 1.), (1., 1.)];
            let round = round.map(|(dx, dy)| picker.surface(scene, cam, (x + dx, y + dy)).map(|s| (s.id, cam.project(s.at).2 - z)));
            let itself = || m.wall(id).is_none() || round.iter().flatten().any(|(of, by)| *of == id && by.abs() <= near);
            round.iter().all(|s| s.is_some_and(|(_, by)| by > near)) || !itself()
        };
        let far = |q: P3| f64::from(board.above(q).distance(pos));
        // The nearest that shows; `true` with one that shows whatever is before it.
        let seen = |mut near: Vec<(f64, bool, P3, Spot)>| {
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            near.into_iter().take(TRIED).find(|(_, always, q, spot)| *always || !hidden(spot.id, *q)).map(|(.., spot)| spot)
        };
        let shapes = || shapes.iter().filter(|(id, tiers)| !tiers.is_empty() && look.shows(*id));
        // The ends of a wall selected alone are its handles, which show through what is before them.
        let handled = |id: Id, i: usize| i == 0 && self.selection == [id] && m.wall(id).is_some();
        // The selected floor draws its top outline and grips over the
        // scene. A held drag there owns that visible overlay. A hover
        // or a plain click still checks the depth of the actual face.
        let overlay = |id: Id, i: usize, tiers: &[Tier]| {
            held && i + 1 == tiers.len() && self.selection == [id] && matches!(m.elements.get(id), Some(Element::Floor(_)))
        };
        let mut nodes = Vec::new();
        for (id, tiers) in shapes() {
            for (i, tier) in tiers.iter().enumerate() {
                let own = tier.contour.nodes().len();
                for (k, (shown, node)) in tier.contour.corners().into_iter().enumerate() {
                    let q = tier.at(shown);
                    let d = far(q);
                    if d <= NODE {
                        let tier = Some((i, tier.plane(shown)));
                        let spot = Spot { id: *id, part: Part::Node(node), shown, side: None, tier, contour: true };
                        nodes.push((d, k < own && (handled(*id, i) || overlay(*id, i, tiers)), q, spot));
                    }
                }
            }
        }
        if let Some(spot) = seen(nodes) {
            return Some(spot);
        }
        // What has no contour, by the points it is moved by.
        if let Some((id, _, anchors)) = &self.orbit.move_points
            && self.selection == [*id]
            && !shapes().any(|(s, _)| s == id)
            && self.free_to_edit(*id)
            && m.morph(*id).is_none()
        {
            let near = anchors.points.iter().map(|q| (far(*q), *q)).filter(|(d, _)| *d <= NODE).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, q)) = near {
                let shown = P2(q[0], q[1]);
                let tier = Some((0, Plane::flat(q[2])));
                return Some(Spot { id: *id, part: Part::Node(shown), shown, side: None, tier, contour: false });
            }
        }
        // The place of the line from `a` to `b` under the pointer, if it shows near it.
        let on = |a: P3, b: P3| {
            let [a, b] = cam.in_front(a, b)?;
            Rect::from_two_pos(board.above(a), board.above(b)).expand(EDGE as f32).contains(pos).then(|| under(cam, px, a, b))
        };
        let mut edges = Vec::new();
        for (id, tiers) in shapes() {
            for (i, tier) in tiers.iter().enumerate() {
                let c = &tier.contour;
                // A wall's or a beam's own line runs inside it: its faces stand for it.
                let own = if c.rim.is_empty() { 0 } else { c.edges().len() };
                for (k, side) in c.sides().iter().enumerate().skip(own) {
                    let points: Vec<P3> = side.shown.points().into_iter().map(|q| tier.at(q)).collect();
                    for ends in points.windows(2) {
                        let &[a, b] = ends else { continue };
                        let Some(q) = on(a, b) else { continue };
                        let (d, shown) = (far(q), P2(q[0], q[1]));
                        if d <= EDGE {
                            let tier = Some((i, tier.plane(shown)));
                            edges.push((
                                d,
                                overlay(*id, i, tiers),
                                q,
                                Spot { id: *id, part: c.taken(side, shown), shown, side: Some(k), tier, contour: true },
                            ));
                        }
                    }
                }
            }
            // The upright edges, each from a corner at one height to the same corner at the next.
            for (i, pair) in tiers.windows(2).enumerate() {
                let [low, high] = pair else { continue };
                let corners = |t: &Tier| {
                    let own = if t.contour.rim.is_empty() { 0 } else { t.contour.nodes().len() };
                    t.contour.corners().into_iter().skip(own).collect::<Vec<_>>()
                };
                for ((a, node), (b, _)) in corners(low).into_iter().zip(corners(high)) {
                    let Some(q) = on(low.at(a), high.at(b)) else { continue };
                    let d = far(q);
                    if d <= EDGE {
                        let tier = Some((i, Plane::flat(q[2])));
                        let spot = Spot { id: *id, part: Part::Node(node), shown: P2(q[0], q[1]), side: None, tier, contour: true };
                        edges.push((d, false, q, spot));
                    }
                }
            }
        }
        seen(edges)
    }

    /// Where the pointer at pixel `at` takes a place `from` of element `id` over `plane`: snapped as the plan of the element's level
    /// snaps, but never to the element itself.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn point_in_space(
        &self,
        m: &Arc<Model>,
        cam: &Camera,
        at: (f64, f64),
        ppp: f32,
        plane: Plane,
        id: Id,
        from: P2,
        square: bool,
    ) -> Option<P2> {
        let q = cam.on_slope(at, plane)?;
        let per_px = cam
            .on_slope((at.0 + 1.0, at.1), plane)
            .map(|r| (r[0] - q[0]).hypot(r[1] - q[1]))
            .filter(|d| d.is_finite() && *d > 0.0)
            .unwrap_or(1.0 / cam.scale.max(1e-9));
        let reach = Reach { point: SNAP * f64::from(ppp) * per_px, line: f64::from(PICK) * f64::from(ppp) * per_px };
        let level = m.elements.get(id).and_then(|e| m.level_of(e)).and_then(|g| m.elements.id(g))?;
        let avoid = BTreeSet::from([id]);
        let found =
            self.canvas.targets.borrow_mut().snap_without(m, level, P2(q[0], q[1]), reach, &[from], square, &self.snaps_now(), &[], &avoid);
        (found.at.0.is_finite() && found.at.1.is_finite()).then_some(found.at)
    }

    /// Move's base in the 3D view, taken by the panel: element `id`'s point `at`, at height `z`.
    pub(crate) fn base_in_space(&mut self, m: &Model, id: Id, at: P2, z: f64) {
        self.orbit.base3 = Some([at.0, at.1, z]);
        let level = m.elements.get(id).and_then(|e| m.level_of(e)).and_then(|g| m.elements.id(g));
        self.orbit.plane = level.map(|level| (at, CursorPlane { on: id, level, offset: z - m.elevation(level), z }));
    }
}
