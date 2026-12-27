//! A shell in the model: its layers as solids on its level, and what a plan shows of them.

use super::Frame;
use super::Shell;
use super::turned;
use crate::component_geometry::Built;
use crate::component_geometry::Key;
use crate::curtain::Region;
use crate::curtain::parted;
use crate::geom;
use crate::geom::P2;
use crate::hosting::Placement;
use crate::model::Areas;
use crate::model::Function;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Layer;
use crate::model::Model;
use crate::model::Quantities;
use crate::object::Piece;
use crate::view3d::P3;
use crate::view3d::bounds;
use crate::view3d::cross;
use crate::view3d::sub;
use std::collections::HashMap;
use std::sync::Arc;

/// A silhouette of more lines than this is its hull.
const MAX_LINES: usize = 4096;

/// A face turned up by less than this is upright: the sine of its angle from there.
const UPRIGHT: f64 = 1e-6;

impl Shell {
    /// Its type's layers that have a thickness, each with its place among them and where it starts and ends, mm from the
    /// reference surface; one of no material, and no place, for a type without layers.
    fn skins<'a>(&self, m: &'a Model) -> Vec<(Option<usize>, &'a str, [f64; 2])> {
        let Some(t) = m.types.shell.get(&self.type_name) else { return Vec::new() };
        let mut from = 0.;
        let laid: Vec<_> = t
            .layers
            .iter()
            .enumerate()
            .filter(|(_, l)| l.thickness > 1e-9)
            .map(|(k, l)| {
                let start = from;
                from += l.thickness;
                (Some(k), l.material.as_str(), [start, from])
            })
            .collect();
        if laid.is_empty() { vec![(None, "", [0., t.thickness])] } else { laid }
    }

    /// The layer that holds it up: its thickest of the structure, or the only one it has.
    pub(crate) fn core<'a>(&self, m: &'a Model) -> Option<&'a Layer> {
        let layers = &m.types.shell.get(&self.type_name)?.layers;
        let structure = layers.iter().filter(|l| l.function == Function::Structure).max_by(|a, b| a.thickness.total_cmp(&b.thickness));
        structure.or(if let [one] = layers.as_slice() { Some(one) } else { None })
    }

    /// Its solids before anything is cut from it, in axes that are upright and turned by its `angle`: one for each of
    /// `skins`, its outline from above the first one's.
    fn pieces(&self, m: &Model, skins: &[(Option<usize>, &str, [f64; 2])]) -> Vec<Piece> {
        let (Some((.., [first, _])), Some((.., [_, last]))) = (skins.first(), skins.last()) else { return Vec::new() };
        let depths: Vec<f64> = std::iter::once(*first).chain(skins.iter().map(|(.., [_, to])| *to)).collect();
        let Ok(body) = self.body(m.shell_thickness(self).max(*last), &depths) else { return Vec::new() };
        let leans = self.leans();
        let mut out: Vec<Piece> = body
            .layers
            .into_iter()
            .zip(skins)
            .filter_map(|(tris, (layer, material, _))| {
                let tris: Vec<[P3; 3]> = tris.into_iter().map(|t| t.map(|p| leans.out(p))).collect();
                let [lo, hi] = bounds(tris.iter().flatten().copied())?;
                Some(Piece {
                    caps: tris.len(),
                    tris,
                    surface: false,
                    no_volume: false,
                    shadow: Default::default(),
                    tint: None,
                    texture_map: None,
                    outline: Vec::new(),
                    holes: Vec::new(),
                    bottom: lo[2],
                    top: hi[2],
                    material: (*material).to_string(),
                    round: false,
                    vis: None,
                    layer: *layer,
                })
            })
            .collect();
        let [outline, holes @ ..] = &mut silhouette(out.iter().flat_map(|p| &p.tris))[..] else { return out };
        if let Some(p) = out.first_mut() {
            (p.outline, p.holes) = (std::mem::take(outline), holes.iter_mut().map(std::mem::take).collect());
        }
        out
    }

    /// Whether it lies in one plane: a straight line moved along another.
    fn flat(&self) -> bool {
        matches!(self.sweep, super::Sweep::Extruded { .. }) && self.profile.points.len() == 2 && self.profile.arcs.iter().all(|a| *a == 0.)
    }

    /// What of it follows from its own fields and its type: where it stands is not in it.
    fn own_key(&self) -> String {
        serde_json::to_string(&(
            (&self.profile, &self.sweep, &self.edge, self.edge_angle, self.segments),
            (&self.outline, &self.holes, self.tilt, self.roll),
        ))
        .unwrap_or_default()
    }

    /// Its solid in one, all its layers together, uncut.
    pub(crate) fn whole(&self, m: &Model) -> Result<Arc<Vec<Piece>>, String> {
        let key = ("\0shell whole".to_string(), self.type_name.clone(), self.flip, self.own_key());
        m.derived.shape(m, &key, || Ok(Whole(self).uncut(m)))
    }

    /// Its solid in one, its cuts made.
    fn whole_cut(&self, m: &Model) -> Arc<Vec<Piece>> {
        let whole = Whole(self);
        whole.body(m, &whole.shape_key(m)).unwrap_or_else(|_| Arc::new(whole.uncut(m)))
    }

    /// Its layers as they are left once its cuts are made, in axes that are upright and turned by its `angle`.
    pub fn local_solids(&self, m: &Model) -> Vec<Piece> {
        self.body_in(m).iter().filter(|p| !p.tris.is_empty()).cloned().collect()
    }

    /// The area of all its faces, those its layers touch over left out, mm².
    pub fn surface_area(&self, m: &Model) -> f64 {
        self.whole_cut(m).iter().map(|p| area(&p.tris)).sum()
    }

    /// What it holds, mm³.
    pub fn volume(&self, m: &Model) -> f64 {
        self.whole_cut(m).iter().map(|p| crate::view3d::shell_measures(&p.tris, None).1).sum()
    }

    /// What each of its type's layers holds, mm³.
    pub(crate) fn layer_volumes(&self, m: &Model, layers: usize) -> Vec<f64> {
        let mut out = vec![0.; layers];
        for p in self.body_in(m).iter() {
            if let Some(v) = p.layer.and_then(|k| out.get_mut(k)) {
                *v += crate::view3d::shell_measures(&p.tris, None).1;
            }
        }
        out
    }

    /// What it measures: its reference surface, what its holes take from that, its outline from above and what it holds.
    pub(crate) fn quantities(&self, m: &Model) -> Option<Quantities> {
        let net = self.reference_area(m)?;
        let unpierced = (!self.holes.is_empty()).then(|| Shell { holes: Vec::new(), ..self.clone() }.reference_area(m)).flatten();
        let whole = self.whole(m).ok()?;
        let plan = whole.iter().map(|p| geom::area(&p.outline).abs() - p.holes.iter().map(|h| geom::area(h).abs()).sum::<f64>());
        let areas = Areas { net, openings: unpierced.map_or(0., |all| (all - net).max(0.)) };
        Some(Quantities { areas, plan: Some(plan.sum()), volume: self.volume(m) })
    }

    /// Its outline from above and the holes in it, where it stands.
    pub fn outlines(&self, m: &Model) -> Vec<Vec<P2>> {
        let placed = self.placement(m);
        let Ok(whole) = self.whole(m) else { return Vec::new() };
        whole.iter().map(|p| placed.piece(p)).flat_map(|p| std::iter::once(p.outline).chain(p.holes)).collect()
    }

    /// Its lowest and its highest, mm, what is cut from it still there.
    pub fn span(&self, m: &Model) -> Option<(f64, f64)> {
        let whole = self.whole(m).ok()?;
        let base = m.elevation(self.level) + self.offset;
        whole.first().map(|p| (base + p.bottom, base + p.top))
    }

    /// What of each of its solids a level plane at `z` cuts, in plan.
    pub fn cut_at(&self, m: &Model, z: f64) -> Vec<(Option<usize>, Vec<Vec<P2>>)> {
        let mut out = Vec::new();
        for p in self.solids(m).iter().filter(|p| p.bottom <= z && z < p.top) {
            // Laid on its side, a level plane is an upright one.
            let turned: Vec<[P3; 3]> = p.tris.iter().map(|t| t.map(|[x, y, z]| [x, z, y])).collect();
            let loops = crate::view3d::slice_loops(&turned, P2(0., z), P2(1., 0.)).unwrap_or_default();
            let rings = crate::view3d::regions(&loops);
            if !rings.is_empty() {
                out.push((p.layer, rings));
            }
        }
        out
    }

    /// Its solids where they stand, a layer each, its cuts made.
    pub fn solids(&self, m: &Model) -> Vec<Piece> {
        let placed = self.placement(m);
        self.body_in(m).iter().map(|p| placed.piece(p)).collect()
    }

    /// Its solids in its own upright axes, its cuts made; uncut where that fails.
    fn body_in(&self, m: &Model) -> Arc<Vec<Piece>> {
        Built::body(self, m, &self.shape_key(m)).unwrap_or_else(|_| Arc::new(self.uncut(m)))
    }

    /// The area of its reference surface as it stands, mm²: what is left of it by its outline, its holes and what is cut
    /// from it; an arc of an extruded one's profile is measured as the arc it is.
    pub(crate) fn reference_area(&self, m: &Model) -> Option<f64> {
        let round = self.whole_area();
        let thickness = m.shell_thickness(self);
        let cut = !self.solid_cuts.is_empty() || !self.supports(m).is_empty();
        if self.outline.is_none() && self.holes.is_empty() && !cut && round.is_some() {
            return round;
        }
        // A flat one its outline or a hole goes through aslant has two faces that differ: the middle of them.
        if self.flat() && !(self.outline.is_none() && self.holes.is_empty()) {
            return Some(self.volume(m) / thickness.max(1e-9));
        }
        let laid = |s: &Shell| s.body(thickness, &[0., thickness]).ok().map(|b| b.reference);
        let reference = laid(self)?;
        // As much longer as its arcs are than the panels that stand for them.
        let bent = match round {
            Some(round) => round / area(&laid(&Shell { outline: None, holes: Vec::new(), ..self.clone() })?).max(1e-9),
            None => 1.,
        };
        if !cut {
            return Some(area(&reference) * bent);
        }
        // Of its cut solid, the faces that lie on the reference surface.
        let leans = self.leans();
        let plates: Vec<Plate> = reference.iter().map(|t| Plate::of(t.map(|p| leans.out(p)))).collect();
        let left = self.whole_cut(m);
        let left: Vec<[P3; 3]> = left.iter().flat_map(|p| &p.tris).filter(|t| plates.iter().any(|plate| plate.holds(t))).copied().collect();
        Some(area(&left) * bent)
    }

    /// How it leans, before it is turned about the vertical and moved to its place.
    fn leans(&self) -> Frame {
        Frame { origin: [0.; 3], axes: turned(0., self.tilt, self.roll) }
    }
}

/// A shell as if its type had one layer.
struct Whole<'a>(&'a Shell);

impl Built for Whole<'_> {
    fn shape_key(&self, m: &Model) -> Key {
        let (_, type_name, flip, own) = self.0.shape_key(m);
        ("\0shell whole".to_string(), type_name, flip, own)
    }

    fn uncut(&self, m: &Model) -> Vec<Piece> {
        self.0.pieces(m, &[(None, "", [0., m.shell_thickness(self.0)])])
    }

    fn placement(&self, m: &Model) -> Placement {
        self.0.placement(m)
    }

    fn operators(&self) -> &[Guid] {
        &self.0.solid_cuts
    }

    fn supports(&self, m: &Model) -> Vec<Id> {
        self.0.supports(m)
    }
}

impl Built for Shell {
    fn shape_key(&self, m: &Model) -> Key {
        let mut own = self.own_key();
        let supports = self.supports(m);
        if !self.solid_cuts.is_empty() || !supports.is_empty() {
            use std::fmt::Write;
            let _ = write!(own, "|{:?}|{:?}|{:?}|{supports:?}", m.elements.state(), self.solid_cuts, self.placement(m));
        }
        ("\0shell".to_string(), self.type_name.clone(), self.flip, own)
    }

    fn uncut(&self, m: &Model) -> Vec<Piece> {
        self.pieces(m, &self.skins(m))
    }

    fn placement(&self, m: &Model) -> Placement {
        let at = [self.at.0, self.at.1, m.elevation(self.level) + self.offset];
        Placement { origin: at, axes: turned(self.angle, 0., 0.), upright: true, insertion: at }
    }

    fn operators(&self) -> &[Guid] {
        &self.solid_cuts
    }

    fn supports(&self, m: &Model) -> Vec<Id> {
        crate::walls::shell_supports(m, self)
    }
}

/// Where a tag points at it: the middle of its outline from above.
pub fn middle(m: &Model, s: &Shell) -> Option<P2> {
    let parts = s.whole(m).ok()?;
    let outline = &parts.first()?.outline;
    let P2(x, y) = (outline.len() >= 3).then(|| geom::centroid(outline))?;
    let [x, y, _] = s.placement(m).place([x, y, 0.]);
    Some(P2(x, y))
}

fn area(tris: &[[P3; 3]]) -> f64 {
    tris.iter().map(|[a, b, c]| length(cross(sub(*b, *a), sub(*c, *a))) / 2.).sum()
}

fn length(v: P3) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

/// One triangle of the reference surface: its plane and, in it, itself.
struct Plate {
    corners: [P3; 3],
    normal: P3,
}

impl Plate {
    fn of(corners: [P3; 3]) -> Plate {
        let [a, b, c] = corners;
        Plate { corners, normal: crate::view3d::unit(cross(sub(b, a), sub(c, a))) }
    }

    /// Whether `tri` lies on it: in its plane, its middle within it.
    fn holds(&self, tri: &[P3; 3]) -> bool {
        const NEAR: f64 = 1e-4;
        let [a, b, c] = self.corners;
        let dot = crate::view3d::dot;
        if tri.iter().any(|p| dot(sub(*p, a), self.normal).abs() > NEAR) {
            return false;
        }
        let q: P3 = std::array::from_fn(|i| (tri[0][i] + tri[1][i] + tri[2][i]) / 3.);
        [(a, b), (b, c), (c, a)].iter().all(|(p, r)| dot(cross(sub(*r, *p), sub(q, *p)), self.normal) >= -NEAR * length(sub(*r, *p)))
    }
}

/// The outline of closed solids seen from above, then its holes and what stands apart from it.
fn silhouette<'a>(tris: impl Iterator<Item = &'a [P3; 3]> + Clone) -> Vec<Vec<P2>> {
    let flat = |p: &P3| P2(p[0], p[1]);
    // What faces up covers it all; its rim is where one such face has no other beside it.
    let up: Vec<[P2; 3]> = tris
        .clone()
        .filter(|[a, b, c]| {
            let n = cross(sub(*b, *a), sub(*c, *a));
            n[2] > UPRIGHT * length(n)
        })
        .map(|t| [flat(&t[0]), flat(&t[1]), flat(&t[2])])
        .collect();
    let hull = || vec![geom::hull(tris.clone().flatten().map(flat).collect())];
    let mut sides: HashMap<[i64; 4], (usize, (P2, P2))> = HashMap::new();
    let place = |p: P2| [(p.0 * 1e3).round() as i64, (p.1 * 1e3).round() as i64];
    let key = |a: P2, b: P2| {
        let ([a, b], [c, d]) = (place(a), place(b));
        if (a, b) <= (c, d) { [a, b, c, d] } else { [c, d, a, b] }
    };
    for [a, b, c] in &up {
        for (p, q) in [(*a, *b), (*b, *c), (*c, *a)] {
            sides.entry(key(p, q)).or_insert((0, (p, q))).0 += 1;
        }
    }
    let mut rim: Vec<(P2, P2)> = sides.into_values().filter(|(n, _)| n % 2 == 1).map(|(_, s)| s).collect();
    if rim.is_empty() || rim.len() > MAX_LINES {
        return hull();
    }
    rim.sort_by(|a, b| (a.0.0, a.0.1, a.1.0, a.1.1).partial_cmp(&(b.0.0, b.0.1, b.1.0, b.1.1)).unwrap_or(std::cmp::Ordering::Equal));
    let covered = |p: P2| up.iter().any(|t| geom::contains(t, p));
    // The rims of faces one over another part what is one outline: only what has nothing beside it is the outline's.
    let parts = parted(&rim, 1., covered);
    let mut lines: HashMap<[i64; 4], (usize, (P2, P2))> = HashMap::new();
    for (_, _, a, b) in parts.iter().flat_map(Region::edges) {
        lines.entry(key(a, b)).or_insert((0, (a, b))).0 += 1;
    }
    let mut outer: Vec<(P2, P2)> = lines.into_values().filter(|(n, _)| *n == 1).map(|(_, s)| s).collect();
    outer.sort_by(|a, b| (a.0.0, a.0.1, a.1.0, a.1.1).partial_cmp(&(b.0.0, b.0.1, b.1.0, b.1.1)).unwrap_or(std::cmp::Ordering::Equal));
    let mut whole = parted(&outer, 1., covered);
    whole.sort_by(|a, b| b.area().total_cmp(&a.area()));
    let rings: Vec<Vec<P2>> = whole.iter().flat_map(Region::rings).map(|r| geom::corners(r)).filter(|r| r.len() >= 3).collect();
    if rings.is_empty() { hull() } else { rings }
}
