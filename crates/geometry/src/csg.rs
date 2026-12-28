//! Solids cut from solids, for an object's voids: convex polygons in binary space partitions, as
//! csg.js does it. A tree is built and walked with a worklist rather than by recursion (a smooth
//! surface of many faces makes a tree as deep as it has faces), and everything done is counted
//! against a [`Meter`], so a hostile shape ends in an error, not a hang.

use crate::view3d::P3;
use crate::view3d::add;
use crate::view3d::cross;
use crate::view3d::dot;
use crate::view3d::mul;
use crate::view3d::sub;
use std::borrow::Cow;

mod operation;
pub use operation::{Facets, Operation, operate};

/// A cutter accepts a solid up to the native mesh size. Building and walking
/// its partition must still fit the shared work and split budgets.
pub const MAX_TRIANGLES: usize = 100_000;

/// How near a plane, mm, a point lies on it.
const EPS: f64 = 1e-5;

/// A triangle with less area than this, mm², has no plane worth cutting by.
const SLIVER: f64 = 1e-6;

/// What cutting may cost: corners checked against planes, and polygons split in two.
pub struct Meter {
    work: u64,
    splits: u64,
}

impl Default for Meter {
    fn default() -> Meter {
        Meter { work: 40_000_000, splits: 400_000 }
    }
}

const TOO_MUCH: &str = "it has too many faces to cut: give it fewer sides, or fewer triangles";

impl Meter {
    fn work(&mut self, corners: usize) -> Result<(), String> {
        self.work = self.work.checked_sub(corners as u64 + 1).ok_or(TOO_MUCH)?;
        Ok(())
    }

    /// Rebuilding the BSP preserves exact local subdivisions between sparse
    /// cuts. Reserve most of the budget for batched cuts in dense clusters.
    pub fn batch(&self) -> bool {
        self.work < Self::default().work * 9 / 10 || self.splits < Self::default().splits * 9 / 10
    }

    fn split(&mut self) -> Result<(), String> {
        self.splits = self.splits.checked_sub(1).ok_or(TOO_MUCH)?;
        Ok(())
    }
}

/// A convex polygon, its corners counter-clockwise seen from where its normal `n` points, in the
/// plane of the points `p` where `n · p = w`.
#[derive(Clone)]
struct Poly {
    v: Vec<P3>,
    n: P3,
    w: f64,
    /// Index in the originating mesh, preserved through every partition and reversal.
    source: usize,
}

impl Poly {
    /// A triangle as a polygon; none for one too small to have a plane.
    fn of(t: &[P3; 3]) -> Option<Poly> {
        let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
        let len = dot(n, n).sqrt();
        (len > 2.0 * SLIVER).then(|| {
            let n = mul(n, 1.0 / len);
            Poly { v: t.to_vec(), n, w: dot(n, t[0]), source: 0 }
        })
    }

    fn flip(&mut self) {
        self.v.reverse();
        self.n = mul(self.n, -1.0);
        self.w = -self.w;
    }

    /// Its triangles, fanned from its first corner; those with no area left out.
    fn triangles(&self) -> impl Iterator<Item = [P3; 3]> + '_ {
        let first = self.v.first().copied().unwrap_or_default();
        self.v.windows(2).skip(1).map(move |w| [first, w[0], w[1]]).filter(|[a, b, c]| {
            let n = cross(sub(*b, *a), sub(*c, *a));
            dot(n, n) > (2.0 * SLIVER).powi(2)
        })
    }
}

/// What a plane makes of a polygon.
enum Side {
    /// All of it in the plane, its normal the same way as the plane's (true) or the other.
    On(Poly, bool),
    Front(Poly),
    Back(Poly),
    /// Across it: the part in front and the part behind, either too small to hold gone.
    Across(Option<Poly>, Option<Poly>),
}

/// `p` against the plane `n · x = w`.
fn divide(n: P3, w: f64, p: Poly) -> Side {
    // Most polygons lie wholly on one side. Only a crossing needs individual
    // corner signs, so keep the common path allocation-free.
    let sign = |c: P3| {
        let d = dot(n, c) - w;
        if d > EPS {
            1
        } else if d < -EPS {
            -1
        } else {
            0
        }
    };
    let (mut ahead, mut behind) = (false, false);
    for &v in &p.v {
        let s = sign(v);
        ahead |= s > 0;
        behind |= s < 0;
        if ahead && behind {
            break;
        }
    }
    match (ahead, behind) {
        (false, false) => {
            let same = dot(n, p.n) > 0.0;
            Side::On(p, same)
        }
        (true, false) => Side::Front(p),
        (false, true) => Side::Back(p),
        (true, true) => {
            let (mut front, mut back) = (Vec::new(), Vec::new());
            for (&a, &b) in p.v.iter().zip(p.v.iter().cycle().skip(1)) {
                let (ka, kb) = (sign(a), sign(b));
                if ka != -1 {
                    front.push(a);
                }
                if ka != 1 {
                    back.push(a);
                }
                // One corner in front and the next behind: the edge between them crosses the plane.
                if ka * kb == -1 {
                    let c = add(a, mul(sub(b, a), (w - dot(n, a)) / dot(n, sub(b, a))));
                    front.push(c);
                    back.push(c);
                }
            }
            let part = |v: Vec<P3>| (v.len() >= 3).then_some(Poly { v, n: p.n, w: p.w, source: p.source });
            Side::Across(part(front), part(back))
        }
    }
}

struct Node {
    n: P3,
    w: f64,
    /// The polygons lying in its plane.
    polys: Vec<Poly>,
    front: Option<usize>,
    back: Option<usize>,
}

/// A solid's surface as a tree of planes, in front of each what's outside it, behind what's in.
struct Bsp {
    nodes: Vec<Node>,
}

impl Bsp {
    fn of(tris: &[[P3; 3]], meter: &mut Meter) -> Result<Bsp, String> {
        let mut bsp = Bsp { nodes: Vec::new() };
        bsp.build(tris.iter().filter_map(Poly::of).collect(), meter)?;
        Ok(bsp)
    }

    fn node(first: &Poly) -> Node {
        Node { n: first.n, w: first.w, polys: Vec::new(), front: None, back: None }
    }

    /// `polys` added to the tree: each goes down it as far as the node whose plane it lies in, and
    /// a node is made, on the first polygon there, where it runs off the tree.
    fn build(&mut self, polys: Vec<Poly>, meter: &mut Meter) -> Result<(), String> {
        let Some(first) = polys.first() else { return Ok(()) };
        if self.nodes.is_empty() {
            self.nodes.push(Bsp::node(first));
        }
        let mut stack = vec![(0, polys)];
        let mut spare = Vec::new();
        while let Some((i, mut polys)) = stack.pop() {
            let Some(node) = self.nodes.get_mut(i) else { continue };
            let (mut front, mut back) = (Vec::new(), spare);
            for p in polys.drain(..) {
                meter.work(p.v.len())?;
                match divide(node.n, node.w, p) {
                    Side::On(p, _) => node.polys.push(p),
                    Side::Front(p) => front.push(p),
                    Side::Back(p) => back.push(p),
                    Side::Across(f, b) => {
                        meter.split()?;
                        front.extend(f);
                        back.extend(b);
                    }
                }
            }
            spare = polys;
            for (list, ahead) in [(front, true), (back, false)] {
                let Some(first) = list.first() else { continue };
                let known = self.nodes.get(i).and_then(|x| if ahead { x.front } else { x.back });
                let child = known.unwrap_or_else(|| {
                    let c = self.nodes.len();
                    self.nodes.push(Bsp::node(first));
                    c
                });
                if let Some(node) = self.nodes.get_mut(i) {
                    *(if ahead { &mut node.front } else { &mut node.back }) = Some(child);
                }
                stack.push((child, list));
            }
        }
        Ok(())
    }

    /// The parts of `polys` outside the solid: what ends in front of a leaf stays, what ends behind one is in it.
    fn clip(&self, polys: Vec<Poly>, meter: &mut Meter) -> Result<Vec<Poly>, String> {
        if self.nodes.is_empty() {
            return Ok(polys);
        }
        let mut kept = Vec::new();
        let mut stack = vec![(0, polys)];
        let mut spare = Vec::new();
        while let Some((i, mut polys)) = stack.pop() {
            if polys.is_empty() {
                continue;
            }
            let Some(node) = self.nodes.get(i) else { continue };
            let (mut front, mut back) = (Vec::new(), spare);
            for p in polys.drain(..) {
                meter.work(p.v.len())?;
                match divide(node.n, node.w, p) {
                    Side::On(p, true) | Side::Front(p) => front.push(p),
                    Side::On(p, false) | Side::Back(p) => back.push(p),
                    Side::Across(f, b) => {
                        meter.split()?;
                        front.extend(f);
                        back.extend(b);
                    }
                }
            }
            spare = polys;
            match node.front {
                Some(c) => stack.push((c, front)),
                None => kept.extend(front),
            }
            if let Some(c) = node.back {
                stack.push((c, back));
            }
        }
        Ok(kept)
    }

    /// Its own polygons clipped to what's outside `other`'s solid.
    fn clip_to(&mut self, other: &Bsp, meter: &mut Meter) -> Result<(), String> {
        for node in &mut self.nodes {
            node.polys = other.clip(std::mem::take(&mut node.polys), meter)?;
        }
        Ok(())
    }

    /// Inside out: what was the solid is all that isn't.
    fn invert(&mut self) {
        for node in &mut self.nodes {
            node.polys.iter_mut().for_each(Poly::flip);
            node.n = mul(node.n, -1.0);
            node.w = -node.w;
            std::mem::swap(&mut node.front, &mut node.back);
        }
    }

    fn polygons(&self) -> Vec<Poly> {
        self.nodes.iter().flat_map(|n| n.polys.iter().cloned()).collect()
    }
}

/// The corners of the box round `tris`.
fn bounds(tris: &[[P3; 3]]) -> (P3, P3) {
    tris.iter().flatten().fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(lo, hi), p| {
        (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k])))
    })
}

/// `solid` less what `void` takes of it: each a closed surface of triangles turned outward; what's
/// left, as triangles, none if the void swallows it. A void away from it leaves it as it was.
pub fn subtract(solid: &[[P3; 3]], void: &[[P3; 3]], meter: &mut Meter) -> Result<Vec<[P3; 3]>, String> {
    Cutter::new(void).cut(solid, meter)
}

/// Whether a polygon lies wholly beyond one side of a box.
fn beyond(p: &Poly, lo: P3, hi: P3) -> bool {
    (0..3).any(|k| p.v.iter().all(|q| q[k] > hi[k] + EPS) || p.v.iter().all(|q| q[k] < lo[k] - EPS))
}

/// A solid that others are cut with. Its tree is made once, for the first of them it meets, however many there are: a wall
/// across a railing cuts hundreds of bars.
pub struct Cutter<'a> {
    tris: Cow<'a, [[P3; 3]]>,
    extent: std::sync::OnceLock<(P3, P3)>,
    tree: Option<Bsp>,
    groups: Vec<Group>,
}

// Keep consecutive faces together. Skipping distant groups must change
// neither the order of the closing faces nor the work charged to a cut.
struct Group {
    lo: P3,
    hi: P3,
    cost: usize,
}

const GROUP: usize = 32;

impl Group {
    fn of(nodes: &[Node]) -> Self {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let mut cost = nodes.len();
        for node in nodes {
            cost += node.polys.len();
            for p in node.polys.iter().flat_map(|p| &p.v) {
                for k in 0..3 {
                    if !p[k].is_finite() {
                        lo[k] = f64::NEG_INFINITY;
                        hi[k] = f64::INFINITY;
                    }
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
        Self { lo, hi, cost }
    }
}

impl<'a> Cutter<'a> {
    pub fn new(tris: impl Into<Cow<'a, [[P3; 3]]>>) -> Self {
        Self { tris: tris.into(), extent: std::sync::OnceLock::new(), tree: None, groups: Vec::new() }
    }

    fn extent(&self) -> (P3, P3) {
        *self.extent.get_or_init(|| bounds(&self.tris))
    }

    /// Faces of this cutter, including before its first use.
    pub fn triangles(&self) -> &[[P3; 3]] {
        &self.tris
    }

    /// Whether it was made of these triangles.
    pub fn is(&self, tris: &[[P3; 3]]) -> bool {
        *self.tris == *tris
    }

    fn tree(&mut self, meter: &mut Meter) -> Result<(&Bsp, &[Group]), String> {
        if self.tris.len() > MAX_TRIANGLES {
            return Err(TOO_MUCH.into());
        }
        if self.tree.is_none() {
            self.tree = Some(Bsp::of(&self.tris, meter)?);
        } else if let Some(tree) = &self.tree
            && self.groups.is_empty()
            && tree.nodes.len() >= 192
        {
            self.groups = tree.nodes.chunks(GROUP).map(Group::of).collect();
        }
        Ok((self.tree.as_ref().ok_or(TOO_MUCH)?, &self.groups))
    }

    /// Check operand sizes even for a cut that can be skipped entirely.
    pub fn overlaps(&self, solid: &[[P3; 3]]) -> Result<bool, String> {
        for (what, n) in [("the form cut", solid.len()), ("the void", self.tris.len())] {
            if n > MAX_TRIANGLES {
                return Err(format!("{what} has {n} triangles; it can't have more than {MAX_TRIANGLES} to cut"));
            }
        }
        let ((lo, hi), (a, b)) = (bounds(solid), self.extent());
        Ok(!solid.is_empty() && !self.tris.is_empty() && !(0..3).any(|k| a[k] > hi[k] + EPS || b[k] < lo[k] - EPS))
    }

    /// What is left of `solid`, as [`subtract`] says.
    pub fn cut(&mut self, solid: &[[P3; 3]], meter: &mut Meter) -> Result<Vec<[P3; 3]>, String> {
        if !self.overlaps(solid)? {
            return Ok(solid.to_vec());
        }
        let mut cut = Difference::new(solid, meter)?;
        cut.detailed = false;
        cut.take(self, meter)?;
        Ok(cut.finish())
    }

    /// What of a surface is outside of it, as [`exposed_faces`] says.
    pub fn exposed(&mut self, surface: Vec<[P3; 3]>, meter: &mut Meter, both: bool) -> Result<Vec<[P3; 3]>, String> {
        if surface.is_empty() || self.tris.is_empty() {
            return Ok(surface);
        }
        if surface.len() > MAX_TRIANGLES {
            return Err(TOO_MUCH.into());
        }
        let ((lo, hi), (a, b)) = (bounds(&surface), self.extent());
        if (0..3).any(|k| a[k] > hi[k] + EPS || b[k] < lo[k] - EPS) {
            return Ok(surface);
        }
        let (tree, _) = self.tree(meter)?;
        let mut outside = tree.clip(surface.iter().filter_map(Poly::of).collect(), meter)?;
        if both {
            outside.iter_mut().for_each(Poly::flip);
            outside = tree.clip(outside, meter)?;
            outside.iter_mut().for_each(Poly::flip);
        }
        Ok(outside.iter().flat_map(Poly::triangles).collect())
    }
}

/// Keep the complement between cuts. Each operator adds to the complement,
/// so no intermediate triangulation, coplanar subdivision or rebuild of the
/// target is needed. The work meter is shared over the complete operation.
pub struct Difference {
    outside: Bsp,
    /// The box the solid stands in.
    within: (P3, P3),
    detailed: bool,
}

impl Difference {
    pub fn new(solid: &[[P3; 3]], meter: &mut Meter) -> Result<Self, String> {
        if solid.len() > MAX_TRIANGLES {
            return Err(TOO_MUCH.into());
        }
        let mut a = Bsp::of(solid, meter)?;
        a.invert();
        // A shared tree can grow detailed even if the original host is a
        // box. Clip locally for batches. A single cut opts out above.
        Ok(Self { outside: a, within: bounds(solid), detailed: true })
    }

    pub fn remove(&mut self, void: &[[P3; 3]], meter: &mut Meter) -> Result<(), String> {
        self.take(&mut Cutter::new(void), meter)
    }

    pub fn take(&mut self, void: &mut Cutter, meter: &mut Meter) -> Result<(), String> {
        let a = &mut self.outside;
        let (lo, hi) = void.extent();
        let (b, groups) = void.tree(meter)?;
        if self.detailed {
            // A cutter's infinite partition planes must not split distant
            // bars. Only a polygon overlapping its bounds can lose area.
            for node in &mut a.nodes {
                meter.work(node.polys.len())?;
                let (far, near): (Vec<_>, Vec<_>) = std::mem::take(&mut node.polys).into_iter().partition(|p| beyond(p, lo, hi));
                node.polys = far;
                if !near.is_empty() {
                    node.polys.extend(b.clip(near, meter)?);
                }
            }
        } else {
            a.clip_to(b, meter)?;
        }
        // Of the cutter's own faces only those within the solid close it, and none beyond its box is.
        let (lo, hi) = self.within;
        let mut faces = Vec::new();
        for (i, chunk) in b.nodes.chunks(GROUP).enumerate() {
            if let Some(g) = groups.get(i)
                && (0..3).any(|k| g.lo[k] > hi[k] + EPS || g.hi[k] < lo[k] - EPS)
            {
                meter.work(g.cost - 1)?;
                continue;
            }
            for node in chunk {
                meter.work(node.polys.len())?;
                let mut near: Vec<_> = node.polys.iter().filter(|p| !beyond(p, lo, hi)).cloned().collect();
                if near.is_empty() {
                    continue;
                }
                for _ in 0..2 {
                    near = a.clip(near, meter)?;
                    near.iter_mut().for_each(Poly::flip);
                }
                faces.extend(near);
            }
        }
        a.build(faces, meter)
    }

    pub fn finish(mut self) -> Vec<[P3; 3]> {
        self.outside.invert();
        self.outside.nodes.iter().flat_map(|node| &node.polys).flat_map(Poly::triangles).collect()
    }
}

/// Clip a surface to the outside of a solid without adding closing faces.
/// A co-oriented face survives unless the caller also clips the opposite
/// winding, as for a contact or a reveal already owned by an earlier cut.
pub fn exposed_faces(surface: Vec<[P3; 3]>, cutter: &[[P3; 3]], meter: &mut Meter, both: bool) -> Result<Vec<[P3; 3]>, String> {
    Cutter::new(cutter).exposed(surface, meter, both)
}

/// Whether the boxes of two meshes are apart, or one of them is empty.
fn apart(a: &[[P3; 3]], b: &[[P3; 3]]) -> bool {
    let ((lo, hi), (from, to)) = (bounds(a), bounds(b));
    a.is_empty() || b.is_empty() || (0..3).any(|k| from[k] > hi[k] + EPS || to[k] < lo[k] - EPS)
}

/// What of `solid` lies inside `body`, both closed surfaces turned outward.
pub fn enclosed(solid: &[[P3; 3]], body: &[[P3; 3]], meter: &mut Meter) -> Result<Vec<[P3; 3]>, String> {
    if apart(solid, body) { Ok(Vec::new()) } else { intersect(solid, body, meter) }
}

/// Clip a surface to the inside of a solid without adding closing faces.
pub fn enclosed_faces(surface: &[[P3; 3]], body: &[[P3; 3]], meter: &mut Meter) -> Result<Vec<[P3; 3]>, String> {
    if surface.len().max(body.len()) > MAX_TRIANGLES {
        return Err(TOO_MUCH.into());
    }
    if apart(surface, body) {
        return Ok(Vec::new());
    }
    let mut tree = Bsp::of(body, meter)?;
    tree.invert();
    Ok(tree.clip(surface.iter().filter_map(Poly::of).collect(), meter)?.iter().flat_map(Poly::triangles).collect())
}

/// The common volume of two closed, outward-facing meshes, as a surface. Coordinates are translated
/// close to the origin by the caller for stable plane arithmetic.
pub fn intersect(a: &[[P3; 3]], b: &[[P3; 3]], meter: &mut Meter) -> Result<Vec<[P3; 3]>, String> {
    intersection(a, b, meter, |_| {})
}

/// Also visit the outward-facing portion of the second surface inside the first.
/// A through opening contributes its reveals, but no caps on the wall faces.
pub fn intersection(a: &[[P3; 3]], b: &[[P3; 3]], meter: &mut Meter, mut inside: impl FnMut([P3; 3])) -> Result<Vec<[P3; 3]>, String> {
    if a.len().max(b.len()) > MAX_TRIANGLES {
        return Err(TOO_MUCH.to_string());
    }
    let (mut a, mut b) = (Bsp::of(a, meter)?, Bsp::of(b, meter)?);
    a.invert();
    b.clip_to(&a, meter)?;
    b.invert();
    a.clip_to(&b, meter)?;
    b.clip_to(&a, meter)?;
    let faces = b.polygons();
    // The construction is still inverted. Report the same orientation
    // as the completed intersection so coplanar faces keep their side.
    for [x, y, z] in faces.iter().flat_map(Poly::triangles) {
        inside([x, z, y]);
    }
    a.build(faces, meter)?;
    a.invert();
    Ok(a.polygons().iter().flat_map(Poly::triangles).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box from `lo` to `hi`, its faces turned out.
    fn cuboid(lo: P3, hi: P3) -> Vec<[P3; 3]> {
        let v = |x: usize, y: usize, z: usize| [[lo[0], hi[0]][x], [lo[1], hi[1]][y], [lo[2], hi[2]][z]];
        [
            [v(0, 0, 1), v(1, 0, 1), v(1, 1, 1), v(0, 1, 1)],
            [v(0, 0, 0), v(0, 1, 0), v(1, 1, 0), v(1, 0, 0)],
            [v(0, 0, 0), v(1, 0, 0), v(1, 0, 1), v(0, 0, 1)],
            [v(1, 1, 0), v(0, 1, 0), v(0, 1, 1), v(1, 1, 1)],
            [v(0, 1, 0), v(0, 0, 0), v(0, 0, 1), v(0, 1, 1)],
            [v(1, 0, 0), v(1, 1, 0), v(1, 1, 1), v(1, 0, 1)],
        ]
        .iter()
        .flat_map(|[a, b, c, d]| [[*a, *b, *c], [*a, *c, *d]])
        .collect()
    }

    /// A closed surface's volume: the signed tetrahedra from the origin, positive while it faces out.
    fn volume(tris: &[[P3; 3]]) -> f64 {
        tris.iter().map(|[a, b, c]| dot(*a, cross(*b, *c)) / 6.0).sum()
    }

    /// The surface's area.
    fn area(tris: &[[P3; 3]]) -> f64 {
        tris.iter()
            .map(|[a, b, c]| {
                let n = cross(sub(*b, *a), sub(*c, *a));
                dot(n, n).sqrt() / 2.0
            })
            .sum()
    }

    fn cut(solid: &[[P3; 3]], void: &[[P3; 3]]) -> Vec<[P3; 3]> {
        subtract(solid, void, &mut Meter::default()).unwrap()
    }

    fn check_result(result: &Facets, expected: f64, target: f64, operator: f64) {
        assert_eq!(result.target.len(), result.target_sources.len());
        assert_eq!(result.operator.len(), result.operator_sources.len());
        let actual = volume(&result.target) + volume(&result.operator);
        assert!((actual - expected).abs() < 1e-6, "volume {actual}, expected {expected}");
        for (triangles, expected) in [(&result.target, target), (&result.operator, operator)] {
            let actual = area(triangles);
            assert!((actual - expected).abs() < 1e-6, "surface {actual}, expected {expected}");
        }
        let balance = result.target.iter().chain(&result.operator).fold([0.; 3], |sum, &[a, b, c]| add(sum, cross(sub(b, a), sub(c, a))));
        assert!(dot(balance, balance) < 1e-10, "open boundary {balance:?}");
    }

    #[test]
    fn solid_operation_keeps_source_faces_and_target_finish_on_shared_patches() {
        use Operation::*;
        let a = cuboid([0.; 3], [10.; 3]);
        let b = cuboid([5., 0., 0.], [15., 10., 10.]);
        let normal = |[a, b, c]: [P3; 3]| cross(sub(b, a), sub(c, a));
        for (op, size, target, tool, sense) in
            [(Subtract, 500., 300., 100., -1.), (Intersect, 500., 300., 100., 1.), (Union, 1500., 500., 300., 1.)]
        {
            let result = operate(&a, &b, op, &mut Meter::default()).unwrap();
            check_result(&result, size, target, tool);
            for (faces, indices, source, sign) in
                [(&result.target, &result.target_sources, &a, 1.), (&result.operator, &result.operator_sources, &b, sense)]
            {
                for (&triangle, &i) in faces.iter().zip(indices) {
                    let n = normal(source[i]);
                    assert!(sign * dot(n, normal(triangle)) > 0.);
                    assert!(triangle.iter().all(|&p| dot(sub(p, source[i][0]), n).abs() < EPS));
                }
            }
        }
    }

    #[test]
    fn solid_operation_resolves_coincidence_contacts_empty_and_disjoint_operands() {
        use Operation::*;
        let a = cuboid([0.; 3], [10.; 3]);
        let beside = cuboid([10., 0., 0.], [20., 10., 10.]);
        let away = cuboid([12.; 3], [22.; 3]);
        let apply = |b: &[[P3; 3]], op| operate(&a, b, op, &mut Meter::default()).unwrap();
        for op in [Intersect, Union] {
            check_result(&apply(&a, op), 1000., 600., 0.);
        }
        check_result(&apply(&a, Subtract), 0., 0., 0.);
        check_result(&apply(&beside, Subtract), 1000., 600., 0.);
        check_result(&apply(&beside, Intersect), 0., 0., 0.);
        check_result(&apply(&beside, Union), 2000., 500., 500.);
        check_result(&apply(&away, Union), 2000., 600., 600.);
        check_result(&apply(&[], Intersect), 0., 0., 0.);
        check_result(&operate(&[], &a, Union, &mut Meter::default()).unwrap(), 1000., 0., 600.);
        for op in [Subtract, SubtractUp, SubtractDown] {
            assert_eq!(apply(&away, op).target, a);
        }
    }

    #[test]
    fn solid_operation_sweeps_from_sloping_faces_in_both_directions() {
        let a = cuboid([0.; 3], [10.; 3]);
        let mut ramp = cuboid([0., 0., 2.], [10., 10., 3.]);
        for v in ramp.iter_mut().flatten() {
            v[2] += v[0] * 0.4;
        }
        for (op, size, surface, start) in [(Operation::SubtractUp, 400., 260., 2.), (Operation::SubtractDown, 500., 300., 3.)] {
            let result = operate(&a, &ramp, op, &mut Meter::default()).unwrap();
            check_result(&result, size, surface, 10. * 116f64.sqrt());
            for &i in &result.operator_sources {
                assert!(ramp[i].iter().all(|v| (v[2] - 0.4 * v[0] - start).abs() < EPS));
            }
        }
    }

    #[test]
    fn solid_operation_sweep_preserves_treads_risers_overhangs_and_shafts() {
        let target = cuboid([0.; 3], [10.; 3]);
        let stairs = [cuboid([1., 1., 2.], [5., 9., 3.]), cuboid([5., 1., 5.], [9., 9., 6.])].concat();
        let overlapping = [cuboid([2., 2., 2.], [6., 6., 3.]), cuboid([4., 2., 5.], [8., 6., 6.])].concat();
        let ring = cut(&cuboid([1., 1., 2.], [9., 9., 3.]), &cuboid([4., 4., 0.], [6., 6., 6.]));
        let below = cuboid([2., 2., -3.], [8., 8., -2.]);
        let mut meter = Meter::default();
        let mut run = |op, tool: &[[P3; 3]]| operate(&target, tool, op, &mut meter).unwrap();
        use Operation::*;
        check_result(&run(SubtractUp, &stairs), 584., 536., 296.);
        check_result(&run(SubtractDown, &stairs), 712., 536., 232.);
        check_result(&run(SubtractUp, &overlapping), 832., 576., 172.);
        check_result(&run(SubtractDown, &overlapping), 880., 576., 132.);
        check_result(&run(SubtractUp, &ring), 520., 540., 380.);
        check_result(&run(SubtractDown, &ring), 820., 540., 180.);
        check_result(&run(SubtractUp, &below), 640., 528., 240.);
        check_result(&run(SubtractDown, &below), 1000., 600., 0.);
    }

    #[test]
    fn solid_operation_flight_below_a_slab_uses_model_coordinates() {
        let slab = cuboid([0., 0., 2500.], [6800., 5100., 2700.]);
        let step = cuboid([1200., 1800., 0.], [1480., 3000., 180.]);
        let r = operate(&slab, &step, Operation::SubtractUp, &mut Meter::default()).unwrap();
        let boundary = [r.target, r.operator].concat();
        assert!((volume(&boundary) - (6800. * 5100. - 280. * 1200.) * 200.).abs() < 0.1, "{}", volume(&boundary));
    }

    #[test]
    fn solid_operation_charges_the_shared_meter_and_rejects_nonfinite_geometry() {
        let a = cuboid([0.; 3], [10.; 3]);
        let b = cuboid([2.; 3], [8.; 3]);
        let mut meter = Meter { work: 100, splits: 100 };
        assert!(operate(&a, &b, Operation::SubtractDown, &mut meter).is_err());
        assert!(operate(&a, &[[[f64::NAN; 3]; 3]], Operation::Union, &mut Meter::default()).is_err());
    }

    #[test]
    fn a_void_takes_its_volume_from_the_solid_wherever_it_lies() {
        let slab = cuboid([0.0, 0.0, 0.0], [1000.0, 1000.0, 100.0]);
        // The volume left, and the surface it has, of a slab less a box: through it; flush with its top, as a pocket;
        // at a corner, flush with three of its faces; across a whole side, flush with its top, bottom and front; inside
        // it, a cavity; round it all, nothing.
        for (what, lo, hi, left, surface) in [
            ("through", [400.0, 400.0, -10.0], [600.0, 600.0, 110.0], 1e8 - 4e6, 2.4e6),
            ("a pocket", [400.0, 400.0, 50.0], [600.0, 600.0, 100.0], 1e8 - 2e6, 2.44e6),
            ("a corner", [0.0, 0.0, 0.0], [500.0, 500.0, 50.0], 1e8 - 1.25e7, 2.4e6),
            ("a side", [-10.0, 0.0, 0.0], [1010.0, 300.0, 100.0], 1e8 - 3e7, 1.74e6),
            ("a cavity", [400.0, 400.0, 40.0], [600.0, 600.0, 60.0], 1e8 - 8e5, 2.496e6),
            ("all of it", [-1.0, -1.0, -1.0], [1001.0, 1001.0, 101.0], 0.0, 0.0),
        ] {
            let got = cut(&slab, &cuboid(lo, hi));
            assert!((volume(&got) - left).abs() < 1e-3, "{what}: {} left, not {left}", volume(&got));
            assert!((area(&got) - surface).abs() < 1e-3, "{what}: {} of surface, not {surface}", area(&got));
        }
    }

    #[test]
    fn a_solid_cut_by_itself_is_nothing_and_by_what_is_away_is_as_it_was() {
        let a = cuboid([0.0; 3], [100.0; 3]);
        assert!(cut(&a, &a).is_empty());
        let away = cuboid([500.0; 3], [600.0; 3]);
        assert_eq!(cut(&a, &away), a);
        // Less a box touching it only along a face, it keeps all it has.
        let beside = cuboid([100.0, 0.0, 0.0], [200.0, 100.0, 100.0]);
        assert!((volume(&cut(&a, &beside)) - 1e6).abs() < 1e-3);
    }

    #[test]
    fn a_cut_by_many_faces_runs_on_a_small_stack_and_a_hostile_one_is_refused() {
        // A tube's 512 faces make a tree 512 deep.
        let ring = |z: f64, k: usize, n: usize| {
            let (s, c) = (k as f64 * std::f64::consts::TAU / n as f64).sin_cos();
            [200.0 * c, 200.0 * s, z]
        };
        let n = 256;
        let tube: Vec<[P3; 3]> = (0..n)
            .flat_map(|k| {
                let (a, b, c, d) = (ring(0.0, k, n), ring(0.0, k + 1, n), ring(500.0, k, n), ring(500.0, k + 1, n));
                [[a, b, d], [a, d, c], [[0.0, 0.0, 500.0], c, d], [[0.0, 0.0, 0.0], b, a]]
            })
            .collect();
        let half = cuboid([-1000.0, -1000.0, -10.0], [1000.0, 0.0, 510.0]);
        let (tube2, half2) = (tube.clone(), half.clone());
        let got = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || cut(&tube2, &half2)).unwrap().join().unwrap();
        let whole = volume(&tube);
        assert!((volume(&got) / (whole / 2.0) - 1.0).abs() < 1e-3, "{} of {whole}", volume(&got));
        // Too many triangles, or too little budget, is said, not attempted without end.
        let many = vec![tube[0]; MAX_TRIANGLES + 1];
        assert!(subtract(&many, &half, &mut Meter::default()).unwrap_err().contains(&format!("more than {MAX_TRIANGLES} to cut")));
        let away = cuboid([500., 500., 500.], [600., 600., 600.]);
        let at_limit = &many[..MAX_TRIANGLES];
        assert_eq!(subtract(at_limit, &away, &mut Meter::default()).unwrap(), at_limit);
        let mut poor = Meter { work: 1000, splits: 1000 };
        assert!(subtract(&tube, &half, &mut poor).unwrap_err().contains("too many faces"));
        // Triangles with corners that aren't numbers, or no area, take nothing and don't crash it.
        let odd = [[[f64::NAN; 3]; 3], [[f64::INFINITY; 3]; 3], [[0.0; 3]; 3]];
        assert!(subtract(&odd, &half, &mut Meter::default()).is_ok() && subtract(&half, &odd, &mut Meter::default()).is_ok());
    }

    #[test]
    fn one_detailed_solid_cuts_hundreds_of_bars_for_the_price_of_one_tree() {
        // A round drum across a grille of bars.
        let n = 200;
        let ring = |z: f64, k: usize| {
            let (s, c) = (k as f64 * std::f64::consts::TAU / n as f64).sin_cos();
            [3000. * c, 3000. * s, z]
        };
        let wall: Vec<[P3; 3]> = (0..n)
            .flat_map(|k| {
                let (a, b, c, d) = (ring(0., k), ring(0., k + 1), ring(500., k), ring(500., k + 1));
                [[a, b, d], [a, d, c], [[0., 0., 500.], c, d], [[0., 0., 0.], b, a]]
            })
            .collect();
        let bar = |i: usize| {
            let x = -2800. + i as f64 * 28.;
            cuboid([x, -4000., 100.], [x + 5., 4000., 110.])
        };
        let (mut meter, mut cutter) = (Meter::default(), Cutter::new(&wall));
        for i in 0..200 {
            let bar = bar(i);
            let left = cutter.cut(&bar, &mut meter).unwrap();
            if i % 50 == 7 {
                let mut alone = Meter::default();
                assert_eq!(left, subtract(&bar, &wall, &mut alone).unwrap(), "the same as with a tree of its own");
                let (shared, alone) = (Meter::default().work - meter.work, Meter::default().work - alone.work);
                assert!(shared < alone * (i as u64 + 1) / 2, "{shared} for {} bars, {alone} for one alone", i + 1);
                let x = bar[0][0][0] + 2.5;
                let inside = 2. * (3000f64.powi(2) - x * x).sqrt() * 50.;
                // The ring is of straight sides, up to 0.4 mm inside the circle.
                assert!((volume(&left) - (400_000. - inside)).abs() < 150., "{} of {inside}", volume(&left));
            }
        }
    }

    #[test]
    fn a_clash_cut_discards_contact_and_overlapping_boxes_without_solid_intersection() {
        let transform = |x: f64, y: f64| {
            let k = std::f64::consts::FRAC_1_SQRT_2;
            move |[a, b, z]: P3| [(a - b) * k + x, (a + b) * k + y, z]
        };
        let first = cuboid([0.0, 0.0, 0.0], [1000.0, 50.0, 50.0]);
        let cut = |a: &[[P3; 3]], b: &[[P3; 3]]| super::intersect(a, b, &mut Meter::default()).unwrap();
        let touching = cuboid([0.0, 50.0, 0.0], [1000.0, 100.0, 50.0]);
        assert!(volume(&cut(&first, &touching)).abs() < 1e-5);
        let a: Vec<_> = first.iter().map(|t| t.map(transform(0.0, 0.0))).collect();
        let b: Vec<_> = first.iter().map(|t| t.map(transform(0.0, 100.0))).collect();
        let ((lo_a, hi_a), (lo_b, hi_b)) = (bounds(&a), bounds(&b));
        assert!((0..3).all(|i| lo_a[i] < hi_b[i] && lo_b[i] < hi_a[i]));
        assert!(cut(&a, &b).is_empty());
        let contained = cuboid([100.0, 10.0, 10.0], [200.0, 20.0, 20.0]);
        assert!((volume(&cut(&first, &contained)) - 10_000.0).abs() < 1e-5);
    }
}
