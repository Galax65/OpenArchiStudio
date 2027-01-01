//! Where each layer of a wall ends at a join by its building material's priority, as Archicad's composites do; adapted from
//! BIMCraft's `walls/run_on.rs`. A wall that ends on another's side runs each layer on through the weaker layers of that wall,
//! as far as the far side of its core, never into the finish behind it. At a corner each wall's core ends within the other's,
//! the stronger running on, and the finishes of both go round it. Two alike walls keep their mitre.
//!
//! Only drawn layers end so, a plan's ([`skins`]) and those of a section or of the 3D view ([`strata`]): a wall's outline, rooms, quantities and dimensions keep the ends
//! [`super::cap`] gives. A wall with a layer of no building material takes no part.

use super::{Arm, Index, arms, boundaries, end_geometry, faces, hole, layer_geometry_at, minus, outline_at_in};
use crate::geom::{self, P2};
use crate::ids::Guid;
use crate::model::{Element, Function, Id, Layer, Model, Wall};
use crate::surround::{self, Patch};

/// How far past an edge what lies against it is looked for, mm.
const PAST: f64 = 0.1;
/// How near a corner of an outline is to a wall's end to be on it, mm.
const ON: f64 = 0.01;
/// The least two walls turn at a corner, or one from the other it ends on: the sine of the angle between them.
const LEAST_TURN: f64 = 0.2;
/// The most heights a wall's layers are worked out at; one with more keeps them as they are.
const MOST_STRATA: usize = 64;

/// A layer of the wall another runs into, by how far the way across it lies.
#[derive(Clone, Copy, Debug)]
struct Band {
    lo: f64,
    hi: f64,
    strong: u16,
    function: Function,
}

/// Where the layers of a wall's end stand before any runs on.
#[derive(Clone, Debug)]
enum Seat {
    /// At the near face of the wall it ends on.
    Near,
    /// Square, at the point where a wall in line with it goes on.
    Square(P2),
    /// Round a corner: across the way of the other wall (`e`, as `d` is across this one's), the corner of the near faces, of the
    /// far sides of the cores, and of the far faces.
    Corner { across: P2, at: [P2; 3] },
}

#[derive(Clone, Debug)]
struct End {
    /// Its end as [`super::cap`] has it.
    cap: Vec<P2>,
    /// The way it runs on.
    on: P2,
    /// Across the other wall, the way it runs on through it.
    through: P2,
    seat: Seat,
    /// The other wall's layers, the nearest first; none where it runs on through nothing.
    bands: Vec<Band>,
    /// The far side of its core.
    core: f64,
}

/// Wall layers as a plan cuts them where walls meet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skins {
    /// What is left of each layer, by its place in the wall's type.
    pub rings: Vec<(usize, Vec<P2>)>,
    /// The lines between two layers, and between a layer and a stronger one of another material in another wall.
    pub lines: Vec<Vec<P2>>,
    /// The rings of layers turned across the wall into an opening's jamb ([`crate::surround`]), by their place in `rings`, and how
    /// thick each layer is there.
    pub turned: Vec<(usize, f64)>,
}

impl Skins {
    /// Whether ring `i` is of a layer turned into a jamb.
    pub fn is_turned(&self, i: usize) -> bool {
        self.turned.iter().any(|(at, _)| *at == i)
    }
}

/// Between two heights, a wall's layers as the walls it meets there leave them.
#[derive(Clone, Debug)]
pub struct Stratum {
    /// From where to where; the lowest and the highest have no end.
    pub z: (f64, f64),
    /// None where the joins leave its layers as they are.
    pub skins: Option<Skins>,
    /// What of its layers lies past its own outline, in another wall.
    pub beyond: Vec<(usize, Vec<P2>)>,
}

/// Wall `id`'s layers from its base to its top, cut as [`skins`] has them: one stratum for each stretch of its height the walls
/// it meets, and the doors and windows in them, are the same. None where no join changes them.
pub fn strata(m: &Model, id: Id, index: Option<&Index>, shown: &dyn Fn(Id) -> bool) -> Option<Vec<Stratum>> {
    let w = m.wall(id)?;
    let around = surround::around(m, id);
    let joins = takes(m, w);
    if !joins && around.is_empty() {
        return None;
    }
    let (base, top) = (m.base_z(w), m.top_z(w));
    let thickest = index.map_or_else(|| m.wall_index().thickest(), Index::thickest);
    let reach = geom::ring_box(&outline_at_in(m, id, index, (base + top) / 2.0), thickest);
    let mut heights = vec![base, top];
    heights.extend(around.iter().flat_map(|p| p.z));
    let combination = index.map_or(0, |i| i.combination);
    for other in m.lookup().walls_near_at(&[(reach, base, top)], thickest + 1.0) {
        let Some(o) = m.wall(other).filter(|o| joins && other != id && takes(m, o)) else { continue };
        // Walls excluded by intersection group cannot split this wall into additional strata.
        if !m.layers_join(combination, id, other) {
            continue;
        }
        heights.extend([m.base_z(o), m.top_z(o)]);
        let axis = o.axis();
        for e in m.lookup().referrers(&m.guid(other)).filter_map(|k| m.elements.get(k)) {
            let (Element::Door(at) | Element::Window(at)) = e else { continue };
            let Some(h) = hole(m, o, e, at) else { continue };
            if meets(geom::ring_box(&[axis.at(h.s0, 0.0), axis.at(h.s1, 0.0)], thickest), reach) {
                heights.extend([h.bottom, h.top]);
            }
        }
    }
    heights.retain(|z| z.is_finite() && (base..=top).contains(z));
    heights.sort_by(f64::total_cmp);
    heights.dedup_by(|a, b| *a - *b < 0.5);
    if heights.len() > MOST_STRATA {
        return None;
    }
    let mut out: Vec<Stratum> = Vec::new();
    for z in heights.windows(2) {
        let &[lo, hi] = z else { continue };
        let middle = (lo + hi) / 2.0;
        let skins = skins_round(m, id, index, middle, shown, &around);
        if let Some(last) = out.last_mut().filter(|l| l.skins == skins) {
            last.z.1 = hi;
            continue;
        }
        let own = outline_at_in(m, id, index, middle);
        let rings = skins.iter().flat_map(|s| &s.rings);
        let past = rings.flat_map(|(k, r)| minus(std::slice::from_ref(r), &own).into_iter().map(|r| (*k, r)));
        let beyond = past.filter(|(_, r)| geom::area(r).abs() > 1.0).collect();
        out.push(Stratum { z: (lo, hi), skins, beyond });
    }
    if out.iter().all(|s| s.skins.is_none()) {
        return None;
    }
    if let Some(first) = out.first_mut() {
        first.z.0 = f64::NEG_INFINITY;
    }
    if let Some(last) = out.last_mut() {
        last.z.1 = f64::INFINITY;
    }
    Some(out)
}

/// [`strata`] of the model whole, kept until elements, types, materials or project layers change.
pub fn strata_kept(m: &Model, id: Id, index: Option<&Index>) -> std::sync::Arc<Vec<Stratum>> {
    let combination = index.map_or(0, |i| i.combination);
    m.derived.wall_strata(m, (id, combination), || strata(m, id, index, &|_| true).unwrap_or_default())
}

/// Whether layer `a` keeps the place where it and layer `b` of another wall meet, and whether they are of one material.
pub fn over(m: &Model, a: (Id, usize), b: (Id, usize)) -> (bool, bool) {
    let of = |(id, k): (Id, usize)| m.type_layers("wall", &m.wall(id)?.type_name).get(k);
    let rank = |x: (Id, usize)| Some((strength(m, of(x)?)?, std::cmp::Reverse(m.guid(x.0))));
    (rank(a) > rank(b), of(a).map(|l| &l.material) == of(b).map(|l| &l.material))
}

/// A layer of a wall in the plan, its end where it runs on to.
struct Skin {
    layer: usize,
    ring: Vec<P2>,
    rank: (u16, std::cmp::Reverse<Guid>),
}

/// Wall `id`'s layers cut at height `z`, each less what stronger layers of the other walls there fill, and as the surrounds of its
/// openings turn them ([`crate::surround`]); none where neither changes them from what [`layer_geometry_at`] has. `shown` is whether
/// the view draws a wall's layers: one it doesn't cuts nothing.
pub fn skins(m: &Model, id: Id, index: Option<&Index>, z: f64, shown: &dyn Fn(Id) -> bool) -> Option<Skins> {
    skins_round(m, id, index, z, shown, &surround::around(m, id))
}

fn skins_round(m: &Model, id: Id, index: Option<&Index>, z: f64, shown: &dyn Fn(Id) -> bool, around: &[Patch]) -> Option<Skins> {
    let mut here = around.iter().filter(|p| p.z[0] <= z && z < p.z[1]).peekable();
    let met = met(m, id, index, z, shown, here.peek().is_some());
    if here.peek().is_none() {
        return met.filter(|m| m.changed).map(|m| Skins { rings: m.rings, lines: m.lines, turned: Vec::new() });
    }
    let w = m.wall(id)?;
    let (mut rings, stronger) = match met {
        Some(met) => (met.rings, met.stronger),
        None => {
            let geometry = layer_geometry_at(m, id, index, Some(z));
            let count = m.type_layers("wall", &w.type_name).len().min(geometry.lines.len().saturating_sub(1));
            ((0..count).map(|k| (k, geometry.band(k))).filter(|(_, r)| geom::area(r).abs() > 1.0).collect(), Vec::new())
        }
    };
    let (axis, own) = (w.axis(), outline_at_in(m, id, index, z));
    // Each piece turned: its place in `rings`, which a later patch may cut in several.
    let mut thick: Vec<Option<f64>> = vec![None; rings.len()];
    for p in here {
        let patch = p.ring().map(|(s, off)| axis.at(s, off)).to_vec();
        let round = geom::ring_box(&patch, 0.0);
        let (mut left, mut left_thick) = (Vec::new(), Vec::new());
        for ((k, ring), t) in rings.into_iter().zip(thick) {
            let parts = if meets(geom::ring_box(&ring, 0.0), round) { minus(&[ring], &patch) } else { vec![ring] };
            for part in parts.into_iter().filter(|r| r.len() >= 3 && geom::area(r).abs() > 1.0) {
                left.push((k, part));
                left_thick.push(t);
            }
        }
        // No further than the wall goes.
        let mut within = vec![patch];
        for outside in minus(&within, &own) {
            within = minus(&within, &outside);
        }
        for part in within.into_iter().filter(|r| r.len() >= 3 && geom::area(r).abs() > 1.0) {
            left.push((p.layer, part));
            left_thick.push(p.turned);
        }
        (rings, thick) = (left, left_thick);
    }
    let lines = lines_between(&rings, &stronger);
    let turned = thick.into_iter().enumerate().filter_map(|(i, t)| Some((i, t?))).collect();
    Some(Skins { rings, lines, turned })
}

/// The lines round `rings`, a wall's layers: a layer's with those after it, so each once, and with what `stronger` has of other walls.
fn lines_between(rings: &[(usize, Vec<P2>)], stronger: &[(usize, Vec<P2>)]) -> Vec<Vec<P2>> {
    let mut lines = Vec::new();
    for (k, ring) in rings {
        let round = geom::ring_box(ring, PAST);
        let next: Vec<&[P2]> = rings.iter().filter(|(o, _)| o > k).map(|(_, r)| r.as_slice()).collect();
        let others = stronger.iter().filter(|(of, r)| of == k && meets(geom::ring_box(r, 0.0), round));
        let others: Vec<&[P2]> = others.map(|(_, r)| r.as_slice()).collect();
        lines.extend(against(ring, &next));
        lines.extend(against(ring, &others));
    }
    lines
}

/// A wall's layers where it meets others, before any opening's surround.
struct Met {
    rings: Vec<(usize, Vec<P2>)>,
    lines: Vec<Vec<P2>>,
    /// The layers of other walls each of its own ends on, of another material: whose they end, by place, and their rings.
    stronger: Vec<(usize, Vec<P2>)>,
    /// Whether the joins change them at all.
    changed: bool,
}

/// Wall `id`'s layers at height `z` as the joins leave them; `round`, though they change nothing, with what its openings' lines need.
fn met(m: &Model, id: Id, index: Option<&Index>, z: f64, shown: &dyn Fn(Id) -> bool, round: bool) -> Option<Met> {
    let w = m.wall(id).filter(|w| takes(m, w))?;
    let (own, mut changed) = run(m, (id, w), index, z, shown);
    let extent = |rings: &[Skin]| rings.iter().map(|s| geom::ring_box(&s.ring, PAST)).reduce(join);
    let reach = extent(&own)?;
    let combination = index.map_or(0, |i| i.combination);
    let mut others: Vec<Skin> = Vec::new();
    // The lookup finds location lines. A reference offset can put a face more than a wall's thickness away.
    let thickest = index.map_or_else(|| m.wall_index().thickest(), Index::thickest);
    for other in m.lookup().walls_near_at(&[(reach, m.base_z(w), m.top_z(w))], thickest + 1.0) {
        let Some(o) = m.wall(other).filter(|o| other != id && m.base_z(o) <= z && z < m.top_z(o) && takes(m, o)) else { continue };
        if !shown(other) || !m.layers_join(combination, id, other) {
            continue;
        }
        let (theirs, _) = run(m, (other, o), index, z, shown);
        if extent(&theirs).is_none_or(|b| !meets(b, reach)) {
            continue;
        }
        // A door or a window there leaves nothing to cut with.
        let holes = holes(m, other, o, z);
        for skin in theirs {
            let rings = holes.iter().fold(vec![skin.ring.clone()], |rings, hole| minus(&rings, hole));
            others.extend(rings.into_iter().map(|ring| Skin { layer: skin.layer, ring, rank: skin.rank }));
        }
    }
    let layers = m.type_layers("wall", &w.type_name);
    let mut rings: Vec<(usize, Vec<P2>)> = Vec::new();
    for skin in &own {
        let mut left = vec![skin.ring.clone()];
        for o in others.iter().filter(|o| o.rank > skin.rank && meets(geom::ring_box(&o.ring, 0.0), geom::ring_box(&skin.ring, 0.0))) {
            let cut = minus(&left, &o.ring);
            let area = |rings: &[Vec<P2>]| rings.iter().map(|r| geom::area(r).abs()).sum::<f64>();
            if area(&left) - area(&cut) > 1.0 {
                left = cut;
                changed = true;
            }
        }
        rings.extend(left.into_iter().map(|r| (skin.layer, r)));
    }
    let mut stronger = Vec::new();
    for skin in own.iter().filter(|_| changed || round) {
        let Some(layer) = layers.get(skin.layer) else { continue };
        let differs = |o: &&Skin| o.rank > skin.rank && o.material(m) != Some(layer.material.as_str());
        stronger.extend(others.iter().filter(differs).map(|o| (skin.layer, o.ring.clone())));
    }
    // What the joins leave as it is needs no lines: a surround makes its own.
    let lines = if changed { lines_between(&rings, &stronger) } else { Vec::new() };
    Some(Met { rings, lines, stronger, changed })
}

impl Skin {
    fn material<'a>(&self, m: &'a Model) -> Option<&'a str> {
        let w = m.wall(self.rank.1.0)?;
        Some(m.type_layers("wall", &w.type_name).get(self.layer)?.material.as_str())
    }
}

/// Wall `w`'s layers at height `z` with their ends run on, and whether any did.
fn run(m: &Model, (id, w): (Id, &Wall), index: Option<&Index>, z: f64, shown: &dyn Fn(Id) -> bool) -> (Vec<Skin>, bool) {
    let geometry = layer_geometry_at(m, id, index, Some(z));
    let ends: Vec<End> = [false, true].into_iter().filter_map(|at_end| end(m, (id, w), at_end, index, z, shown)).collect();
    let guid = m.guid(id);
    let mut changed = false;
    let mut out = Vec::new();
    for (k, layer) in m.type_layers("wall", &w.type_name).iter().enumerate() {
        let (Some(strong), true) = (strength(m, layer), k + 1 < geometry.lines.len()) else { continue };
        let mut ring = geometry.band(k);
        for end in &ends {
            if let Some(made) = end.run(&ring, strong) {
                changed |= made.iter().any(|p| !ring.iter().any(|q| q.dist(*p) < ON));
                ring = made;
            }
        }
        if ring.len() >= 3 && geom::area(&ring).abs() > 1.0 {
            out.push(Skin { layer: k, ring, rank: (strong, std::cmp::Reverse(guid)) });
        }
    }
    (out, changed)
}

/// Where the doors and windows of straight wall `w` leave a gap in it at height `z`.
fn holes(m: &Model, id: Id, w: &Wall, z: f64) -> Vec<Vec<P2>> {
    let (axis, (ext, int)) = (w.axis(), faces(m, w));
    let gap = |o: Id| {
        let h = m.opening_hole(m.elements.get(o)?, z)?;
        Some(vec![axis.at(h.s0, int), axis.at(h.s1, int), axis.at(h.s1, ext), axis.at(h.s0, ext)])
    };
    m.lookup().referrers(&m.guid(id)).filter_map(gap).collect()
}

fn join(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

fn meets(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// The most pieces of a layer looked at to be put together.
const MOST_STITCHED: usize = 200;

/// `rings` with those that share a whole edge put together, so that no seam shows between them.
pub fn stitched(rings: Vec<Vec<P2>>) -> Vec<Vec<P2>> {
    if rings.len() > MOST_STITCHED {
        return rings;
    }
    // With only the corners where it bends: an edge with a point on it would match no whole one.
    let turned = |r: Vec<P2>| {
        let r = Some(corners(&r)).filter(|c| c.len() >= 3).unwrap_or(r);
        if geom::area(&r) < 0.0 { r.into_iter().rev().collect() } else { r }
    };
    let mut out: Vec<Vec<P2>> = Vec::new();
    for ring in rings {
        let mut ring: Vec<P2> = turned(ring);
        while let Some((at, both)) = out.iter().enumerate().find_map(|(i, o)| Some((i, stitch(o, &ring)?))) {
            out.swap_remove(at);
            ring = both;
        }
        out.push(ring);
    }
    out
}

/// The points of `ring` where it bends.
fn corners(ring: &[P2]) -> Vec<P2> {
    let n = ring.len();
    let bends = |k: usize| {
        let (Some(p), Some(q), Some(r)) = (ring.get((k + n - 1) % n), ring.get(k), ring.get((k + 1) % n)) else { return false };
        geom::dist_to_segment(*q, *p, *r) > 1e-3
    };
    (0..n).filter(|k| bends(*k)).filter_map(|k| ring.get(k)).copied().collect()
}

/// Two rings that turn one way as one, where they share a whole edge.
fn stitch(a: &[P2], b: &[P2]) -> Option<Vec<P2>> {
    let same = |p: P2, q: P2| p.dist(q) < ON;
    let (i, j) = geom::ring_edges(a).enumerate().find_map(|(i, (p, q))| {
        let j = geom::ring_edges(b).position(|(r, s)| same(p, s) && same(q, r))?;
        Some((i, j))
    })?;
    // Round `a` from the edge's end to its start, then round `b` between them.
    let round = a.iter().cycle().skip(i + 1).take(a.len());
    let all: Vec<P2> = round.chain(b.iter().cycle().skip(j + 2).take(b.len().checked_sub(2)?)).copied().collect();
    let ring = corners(&all);
    ((geom::area(&ring) - geom::area(a) - geom::area(b)).abs() < 1.0).then_some(ring)
}

/// The stretches of `ring`'s edges that lie against one of `others`, joined end to end.
pub fn against(ring: &[P2], others: &[&[P2]]) -> Vec<Vec<P2>> {
    let ccw = geom::area(ring) > 0.0;
    let mut runs: Vec<Vec<P2>> = Vec::new();
    for (a, b) in geom::ring_edges(ring) {
        let len = a.dist(b);
        if len <= 0.0 {
            continue;
        }
        let mut ts = vec![0.0, 1.0];
        for (c, e) in others.iter().flat_map(|r| geom::ring_edges(r)) {
            ts.extend(geom::crossing(a, b, c, e));
            ts.extend([c, e].into_iter().filter(|p| geom::dist_to_segment(*p, a, b) < ON).map(|p| geom::param_on_segment(p, a, b)));
        }
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|x, y| (*x - *y) * len < ON);
        let out_of = ((b - a).perp() * if ccw { -1.0 } else { 1.0 }).unit() * PAST;
        for t in ts.windows(2) {
            let &[s, e] = t else { continue };
            let (p, q) = (a + (b - a) * s, a + (b - a) * e);
            if !others.iter().any(|r| geom::contains(r, (p + q) * 0.5 + out_of)) {
                continue;
            }
            match runs.last_mut() {
                Some(run) if run.last().is_some_and(|l| l.dist(p) < 1e-6) => run.push(q),
                _ => runs.push(vec![p, q]),
            }
        }
    }
    runs
}

/// Whether wall `w`'s layers end by what they are made of: a straight, upright one that joins others, each layer of a building
/// material, nothing else shaping it.
fn takes(m: &Model, w: &Wall) -> bool {
    let layers = m.type_layers("wall", &w.type_name);
    w.join
        && w.arc == 0.0
        && w.slant == 0.0
        && w.profile.is_empty()
        && w.plan_profile.is_empty()
        && w.panel_of.is_none()
        && w.solid_cuts.is_empty()
        && w.contacts.is_empty()
        && m.wall_framing(w).is_none()
        && crate::curtain::pattern(m, w).is_none()
        && m.types.wall.get(&w.type_name).is_some_and(|t| t.wall_section.is_none())
        && !layers.is_empty()
        && layers.iter().all(|l| strength(m, l).is_some())
}

/// The priority of a layer's building material; none of a surface.
fn strength(m: &Model, layer: &Layer) -> Option<u16> {
    Some(m.materials.get(&layer.material)?.building.as_ref()?.priority)
}

/// The way across a wall and what lies that way: its layers, the first met first.
fn bands(m: &Model, w: &Wall, through: P2) -> Vec<Band> {
    let left = (w.end - w.start).unit().perp();
    let turned = left.dot(through) < 0.0;
    let from = w.start.dot(through);
    let at = |off: f64| from + if turned { -off } else { off };
    let layers = m.type_layers("wall", &w.type_name);
    let mut out: Vec<Band> = boundaries(m, w)
        .windows(2)
        .zip(layers)
        .filter_map(|(b, layer)| {
            let (a, b) = (at(*b.first()?), at(*b.last()?));
            Some(Band { lo: a.min(b), hi: a.max(b), strong: strength(m, layer)?, function: layer.function })
        })
        .collect();
    out.sort_by(|a, b| a.lo.total_cmp(&b.lo).then(a.hi.total_cmp(&b.hi)));
    out
}

/// The far side of the core of a wall whose layers are `bands`: of its structure, or of all that is no finish.
fn far_side(bands: &[Band]) -> f64 {
    let last = |of: &dyn Fn(&Band) -> bool| bands.iter().rev().find(|b| of(b)).map(|b| b.hi);
    last(&|b| b.function == Function::Structure)
        .or_else(|| last(&|b| b.function != Function::Finish))
        .or_else(|| last(&|_| true))
        .unwrap_or(f64::NEG_INFINITY)
}

/// Where the line of points `e` along `across` meets that of `d` along `through`.
fn meeting(across: P2, e: f64, through: P2, d: f64) -> Option<P2> {
    let det = across.0 * through.1 - across.1 * through.0;
    (det.abs() > 1e-6).then_some(P2((e * through.1 - d * across.1) / det, (d * across.0 - e * through.0) / det))
}

/// Whether no door or window of wall `id` stands between `from` and `to` along it.
fn clear(m: &Model, id: Id, (from, to): (f64, f64)) -> bool {
    let guid: Guid = m.guid(id);
    !m.lookup().referrers(&guid).any(|o| {
        let Some(e @ (Element::Door(o) | Element::Window(o))) = m.elements.get(o) else { return false };
        let (middle, _) = m.opening_middle(o);
        m.opening_type(e).is_none_or(|t| middle - t.width / 2.0 < to && from < middle + t.width / 2.0)
    })
}

/// How wall `w` ends at its start (or `at_end`, its end) at height `z`; none where it ends as it always does.
fn end(m: &Model, (id, w): (Id, &Wall), at_end: bool, index: Option<&Index>, z: f64, shown: &dyn Fn(Id) -> bool) -> Option<End> {
    let stands = |o: &Wall| m.base_z(o) <= z && z < m.top_z(o);
    let (arms, through) = arms(m, id, at_end, index, &stands, true, None);
    let me = arms.iter().find(|a| a.id == id)?;
    let others: Vec<&Arm> = arms.iter().filter(|a| a.id != id).collect();
    if others.is_empty() || others.iter().any(|a| a.butts || !shown(a.id) || !m.wall(a.id).is_some_and(|o| takes(m, o))) {
        return None;
    }
    let cap = end_geometry(m, id, at_end, index, &stands, None).outline;
    let on = me.way * -1.0;
    let seat = |o: P2| {
        let n = o.perp();
        if n.dot(on) < 0.0 { n * -1.0 } else { n }
    };
    if through {
        // The one wall there both ways.
        let mut both = others.iter().filter(|a| others.iter().any(|b| b.id == a.id && b.way.dot(a.way) < 0.0));
        let over = both.next()?;
        if both.any(|a| a.id != over.id) {
            return None;
        }
        return onto(m, over.id, (cap, on, seat(over.way)), 0.0);
    }
    if let [other] = others[..] {
        return corner(m, (me, w), other, cap, on, false);
    }
    // Three walls or four, two of them (or two and two) one wall in two parts.
    let node = if at_end { w.end } else { w.start };
    let partner = |a: &Arm| arms.iter().find(|b| in_line(m, a, b));
    let pairs = arms.iter().filter(|a| partner(a).is_some()).count();
    let loose = arms.len() - pairs;
    if (pairs, loose) == (0, 3) {
        return beside(m, (me, w), &arms, cap, on);
    }
    if !matches!((pairs, loose), (2, 1) | (4, 0)) {
        return None;
    }
    if partner(me).is_some() {
        return Some(End { cap, on, through: on, seat: Seat::Square(node), bands: Vec::new(), core: f64::NEG_INFINITY });
    }
    let over = arms.iter().find(|a| partner(a).is_some())?;
    let mut end = onto(m, over.id, (Vec::new(), on, seat(over.way)), 0.0)?;
    end.cap = cap;
    Some(end)
}

/// Whether the walls of `a` and `b` are one wall in two parts, meeting end to end: of one type, their layers in line.
fn in_line(m: &Model, a: &Arm, b: &Arm) -> bool {
    let (Some(v), Some(w)) = (m.wall(a.id), m.wall(b.id)) else { return false };
    let far = |w: &Wall| w.axis().length();
    let n = a.way.perp();
    a.id != b.id
        && a.way.dot(b.way) < -1.0 + 1e-9
        && v.type_name == w.type_name
        && (if a.at_end { v.end } else { v.start }).dist(if b.at_end { w.end } else { w.start }) < 1e-6
        && far(v).min(far(w)) > 4.0 * a.thick
        && {
            let (x, y) = (bands(m, v, n), bands(m, w, n));
            x.len() == y.len()
                && x.iter().zip(&y).all(|(x, y)| (x.lo - y.lo).abs() < ON && (x.hi - y.hi).abs() < ON && x.strong == y.strong)
        }
}

/// The end of wall `w`, `me`, where three walls meet and two of one type make a corner: those two mitred as if the third weren't
/// there, which ends on the outer side of the one it comes square to.
fn beside(m: &Model, (me, w): (&Arm, &Wall), arms: &[Arm], cap: Vec<P2>, on: P2) -> Option<End> {
    let of = |a: &Arm| m.wall(a.id).map(|w| w.type_name.as_str());
    let turns = |a: &Arm, b: &Arm| a.way.perp().dot(b.way).abs() >= LEAST_TURN;
    let mut pairs = arms.iter().enumerate().flat_map(|(i, a)| arms.iter().skip(i + 1).map(move |b| (a, b)));
    let alike = |(a, b): &(&Arm, &Arm)| a.id != b.id && of(a) == of(b);
    let (a, b) = pairs.clone().find(alike).filter(|(a, b)| turns(a, b))?;
    let third = arms.iter().find(|x| x.id != a.id && x.id != b.id)?;
    if pairs.any(|p| alike(&p) && (p.0.id == third.id || p.1.id == third.id)) {
        return None;
    }
    // The one it comes to from outside the corner, the other going on the way it goes; of two, the squarer.
    let go = third.way * -1.0;
    let through = |over: &Arm| if over.way.perp().dot(go) < 0.0 { over.way.perp() * -1.0 } else { over.way.perp() };
    let outside = |(over, other): &(&Arm, &Arm)| through(over).dot(go) > 0.7 && other.way.dot(through(over)) > 0.7;
    let (over, other) =
        [(a, b), (b, a)].into_iter().filter(outside).max_by(|x, y| through(x.0).dot(go).total_cmp(&through(y.0).dot(go)))?;
    // The third's end lies on it, its own end drawn on round the corner by as much as the other is thick.
    let (o, t) = (m.wall(over.id)?, m.wall(third.id)?);
    let more = other.thick / over.way.perp().dot(other.way).abs() + ON;
    let sides = vec![third.cw, third.ccw];
    let bands = bands(m, o, through(over));
    let near = bands.first()?.lo;
    let at = |p: P2| p + go * ((near - p.dot(through(over))) / go.dot(through(over)));
    let mut end = onto(m, over.id, (sides.into_iter().map(at).collect(), go, through(over)), more)?;
    // The corner of the two is one with nothing in its way.
    let (oa, ob) = (m.wall(a.id)?, m.wall(b.id)?);
    corner(m, (a, oa), b, Vec::new(), a.way * -1.0, true)?;
    corner(m, (b, ob), a, Vec::new(), b.way * -1.0, true)?;
    if t.axis().length() < 4.0 * (third.thick + over.thick) {
        return None;
    }
    if me.id == third.id {
        end.cap = cap;
        return Some(end);
    }
    let (_, mate) = if me.id == a.id { (a, b) } else { (b, a) };
    corner(m, (me, w), mate, cap, on, true)
}

/// The end of a wall on wall `over`'s side, which may go on `more` past its ends.
fn onto(m: &Model, over: Id, (cap, on, through): (Vec<P2>, P2, P2), more: f64) -> Option<End> {
    let o = m.wall(over)?;
    let turn = on.dot(through);
    if turn < LEAST_TURN {
        return None;
    }
    let bands = bands(m, o, through);
    let near = bands.first()?.lo;
    // It ends at that wall's face, not where a third one stops it.
    if cap.iter().any(|p| (p.dot(through) - near).abs() > ON) {
        return None;
    }
    let core = far_side(&bands);
    // An opening there would show what ran on into it.
    let axis = o.axis();
    let along = cap.iter().flat_map(|p| [*p, *p + on * ((core - near) / turn)]).map(|p| axis.project(p).0);
    let (from, to) = along.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), s| (a.min(s), b.max(s)));
    if from <= to && (from < -more || to > axis.length() + more || !clear(m, over, (from, to))) {
        return None;
    }
    Some(End { cap, on, through, seat: Seat::Near, bands, core })
}

/// The end of wall `w`, `me`, at a corner with `other`: both walls are asked the same, so both or neither end by it. `forced`, also
/// where the two are alike and where they aren't mitred now, a third in their way.
fn corner(m: &Model, (me, w): (&Arm, &Wall), other: &Arm, cap: Vec<P2>, on: P2, forced: bool) -> Option<End> {
    let o = m.wall(other.id)?;
    let their = other.way * -1.0;
    let turned = |n: P2, to: P2| if n.dot(to) < 0.0 { n * -1.0 } else { n };
    let (through, across) = (turned(other.way.perp(), on), turned(me.way.perp(), their));
    if on.dot(through) < LEAST_TURN || their.dot(across) < LEAST_TURN {
        return None;
    }
    let (theirs, mine) = (bands(m, o, through), bands(m, w, across));
    let alike = theirs.len() == mine.len()
        && theirs
            .iter()
            .zip(&mine)
            .all(|(a, b)| ((a.hi - a.lo) - (b.hi - b.lo)).abs() < ON && a.strong == b.strong && a.function == b.function);
    if alike && !forced {
        return None;
    }
    let (d, e) = ((theirs.first()?.lo, far_side(&theirs), theirs.last()?.hi), (mine.first()?.lo, far_side(&mine), mine.last()?.hi));
    let at = [meeting(across, e.0, through, d.0)?, meeting(across, e.1, through, d.1)?, meeting(across, e.2, through, d.2)?];
    // Mitred there now, from the corner of their near faces to that of their far ones.
    if !forced {
        let ends = [*cap.first()?, *cap.last()?];
        let is = |a: P2, b: P2| a.dist(at[0]) < ON && b.dist(at[2]) < ON;
        if !is(ends[0], ends[1]) && !is(ends[1], ends[0]) {
            return None;
        }
    }
    // Both long enough, with no opening where they cross.
    let square = [at[0], at[2], meeting(across, e.0, through, d.2)?, meeting(across, e.2, through, d.0)?];
    for (id, w, at_end) in [(me.id, w, me.at_end), (other.id, o, other.at_end)] {
        let axis = w.axis();
        let len = axis.length();
        let back = |p: &P2| if at_end { len - axis.project(*p).0 } else { axis.project(*p).0 };
        let deep = square.iter().map(back).fold(0.0, f64::max) + 1.0;
        if deep > len / 2.0 || !clear(m, id, if at_end { (len - deep, f64::INFINITY) } else { (f64::NEG_INFINITY, deep) }) {
            return None;
        }
    }
    Some(End { cap, on, through, seat: Seat::Corner { across, at }, bands: theirs, core: d.1 })
}

impl End {
    /// `ring` with its end where a layer as `strong` as it is runs on to; none where it has no end here, or none of its own.
    fn run(&self, ring: &[P2], strong: u16) -> Option<Vec<P2>> {
        let n = ring.len();
        let on_cap = |p: &P2| self.cap.windows(2).any(|s| matches!(s, [a, b] if geom::dist_to_segment(*p, *a, *b) < ON));
        let on: Vec<bool> = ring.iter().map(on_cap).collect();
        let count = on.iter().filter(|x| **x).count();
        if count < 2 || count + 2 > n {
            return None;
        }
        // Its corners from the first on the cap on: those there, then the rest.
        let first = (0..n).find(|i| on[*i] && !on[(i + n - 1) % n])?;
        let turned: Vec<P2> = (0..n).filter_map(|k| ring.get((first + k) % n)).copied().collect();
        if (0..count).any(|k| !on[(first + k) % n]) {
            return None;
        }
        let (chain, rest) = turned.split_at(count);
        let (a, b) = (*chain.first()?, *chain.last()?);
        let turn = self.on.dot(self.through);
        let to = |p: P2, d: f64| p + self.on * ((d - p.dot(self.through)) / turn);
        let (p, q) = match &self.seat {
            Seat::Square(node) => {
                let to = |p: P2| p + self.on * (*node - p).dot(self.on);
                (to(a), to(b))
            }
            Seat::Near => {
                let near = self.bands.first()?.lo;
                (to(a, near), to(b, near))
            }
            Seat::Corner { across, at } => {
                let [inner, core, outer] = at.map(|p| (p.dot(*across), p.dot(self.through)));
                let (ea, eb) = (a.dot(*across), b.dot(*across));
                let ((e0, d0), (e1, d1)) = if (ea + eb) / 2.0 <= core.0 { (inner, core) } else { (core, outer) };
                if e1 - e0 < 1e-6 {
                    return None;
                }
                let at = |p: P2, e: f64| to(p, d0 + (d1 - d0) * ((e - e0) / (e1 - e0)).clamp(0.0, 1.0));
                (at(a, ea), at(b, eb))
            }
        };
        let (dp, dq) = (p.dot(self.through), q.dot(self.through));
        // On through every layer weaker than it, from the first it stands in.
        let mut far = f64::NEG_INFINITY;
        for band in self.bands.iter().filter(|b| b.hi > dp.min(dq) + ON) {
            if band.hi > self.core + ON || band.strong >= strong {
                break;
            }
            far = band.hi;
        }
        let mut made = vec![if dp < far { to(p, far) } else { p }];
        if (dp < far) != (dq < far) {
            made.push(p + (q - p) * ((far - dp) / (dq - dp)));
        }
        made.push(if dq < far { to(q, far) } else { q });
        // It must still be a piece of wall: its end past the rest of it.
        let back = rest.iter().map(|p| p.dot(self.on)).fold(f64::NEG_INFINITY, f64::max);
        if made.iter().any(|p| p.dot(self.on) < back + ON) {
            return None;
        }
        made.extend(rest);
        made.dedup_by(|a, b| a.dist(*b) < 1e-6);
        (made.len() >= 3 && geom::area(&made) * geom::area(ring) > 0.0).then_some(made)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_that_share_an_edge_are_one_and_others_stay() {
        let part = |x: f64, w: f64| vec![P2(x, 0.0), P2(x + w, 0.0), P2(x + w, 10.0), P2(x, 10.0)];
        let mut back = part(30.0, 5.0);
        back.reverse();
        let made = stitched(vec![part(0.0, 10.0), back, part(10.0, 20.0), part(50.0, 5.0)]);
        let mut areas: Vec<(usize, f64)> = made.iter().map(|r| (r.len(), geom::area(r))).collect();
        areas.sort_by(|a, b| a.1.total_cmp(&b.1));
        assert_eq!(areas, [(4, 50.0), (4, 350.0)]);
    }
}
