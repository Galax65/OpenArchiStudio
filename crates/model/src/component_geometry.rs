//! Per-operation reuse of object geometry, bound to an immutable model snapshot.

use crate::geom::P2;
use crate::model::Component;
use crate::model::Id;
use crate::model::Model;
use crate::object::Piece;
use std::collections::BTreeMap;

/// What a shape is the shape of: its object, its type, whether it is mirrored, and the values its object evaluates.
pub type Key = (String, String, bool, String);

/// An element whose body is made in axes of its own and placed: an object's component, or a shell.
pub trait Built {
    /// What its body, its cuts made, is one of.
    fn shape_key(&self, m: &Model) -> Key;
    /// Its body before anything is cut from it.
    fn uncut(&self, m: &Model) -> Vec<Piece>;
    fn placement(&self, m: &Model) -> crate::hosting::Placement;
    /// The elements whose bodies are cut from it.
    fn operators(&self) -> &[crate::model::Guid];
    /// The walls that hold it up, where they reach into it.
    fn supports(&self, _m: &Model) -> Vec<Id> {
        Vec::new()
    }

    /// Its body in its own axes; none where it can't be cut.
    fn body(&self, m: &Model, key: &Key) -> Result<std::sync::Arc<Vec<Piece>>, String>
    where
        Self: Sized,
    {
        m.derived.shape(m, key, || {
            let supports = self.supports(m);
            if self.operators().is_empty() && supports.is_empty() {
                Ok(self.uncut(m))
            } else {
                crate::solid_cuts::subtract(m, self, &supports)
            }
        })
    }
}

impl Built for Component {
    fn shape_key(&self, m: &Model) -> Key {
        m.shape_key(self)
    }

    fn uncut(&self, m: &Model) -> Vec<Piece> {
        if self.solid_cuts.is_empty() {
            return m.uncut_pieces(self);
        }
        // Two neighbours may have different operators but still start from
        // the same solid. Subtract on a private copy, never on a shared mesh.
        m.derived
            .shape(m, &m.uncut_shape_key(self), || Ok(m.uncut_pieces(self)))
            .map(std::sync::Arc::unwrap_or_clone)
            .unwrap_or_else(|_| m.uncut_pieces(self))
    }

    fn placement(&self, m: &Model) -> crate::hosting::Placement {
        m.component_placement(self)
    }

    fn operators(&self) -> &[crate::model::Guid] {
        &self.solid_cuts
    }
}

/// One local object shape and every component that places it. Mirroring and instance parameters
/// are part of the shape key; rotation and translation belong to the placement. The scene finds its copies an element at a
/// time ([`SharedComponents::key`]); the whole set is what the tests hold that to.
#[cfg_attr(not(test), allow(dead_code))]
pub struct SharedComponents {
    pub shapes: Vec<Vec<Piece>>,
    /// Local triangle bounds for each shape, used to bound placed instances without expanding triangles.
    #[cfg_attr(not(test), allow(dead_code))]
    pub bounds: Vec<Option<[[f64; 3]; 2]>>,
    pub instances: Vec<ComponentInstance>,
}

/// A copy of a local shape: `owner`'s, at `at`, its shape's axes taken to `axes` (each square to the others, any length, so a
/// copy may be turned, and stretched along an axis as a run's tube is along its line).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComponentInstance {
    pub owner: Id,
    pub shape: usize,
    pub at: [f64; 3],
    pub axes: [[f64; 3]; 3],
}

impl ComponentInstance {
    /// A component's, where [`Model::component_placement`] puts it.
    pub fn placed(owner: Id, shape: usize, p: &crate::hosting::Placement) -> Self {
        Self { owner, shape, at: p.origin, axes: p.axes }
    }

    /// `p` placed. For a turn this is, to the last bit, `at + (x cos - y sin, x sin + y cos, z)` as a component's pieces are
    /// placed: what the extra terms add is zero.
    pub fn place(&self, p: [f64; 3]) -> [f64; 3] {
        let [a, b, c] = self.axes;
        std::array::from_fn(|i| self.at[i] + p[0] * a[i] + p[1] * b[i] + p[2] * c[i])
    }

    /// A normal (unit) of the shape, of the copy: square to the copy's surfaces however it is stretched.
    pub fn normal(&self, n: [f64; 3]) -> [f64; 3] {
        let [a, b, c] = self.axes;
        let w = |v: [f64; 3]| 1.0 / (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]);
        let (wa, wb, wc) = (n[0] * w(a), n[1] * w(b), n[2] * w(c));
        crate::view3d::unit(std::array::from_fn(|i| a[i] * wa + b[i] * wb + c[i] * wc))
    }

    /// The other way: a normal of the copy, of its shape.
    pub fn local_normal(&self, n: [f64; 3]) -> [f64; 3] {
        let dot = |v: [f64; 3]| v[0] * n[0] + v[1] * n[1] + v[2] * n[2];
        let [a, b, c] = self.axes;
        crate::view3d::unit([dot(a), dot(b), dot(c)])
    }

    /// Whether its axes span space, so a normal can be placed.
    pub fn solid(&self) -> bool {
        self.axes.iter().all(|v| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).is_normal()) && self.at.iter().all(|v| v.is_finite())
    }

    pub fn bounds(&self, local: [[f64; 3]; 2]) -> [[f64; 3]; 2] {
        let mut world = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
        for k in 0..8 {
            let corner = std::array::from_fn(|axis| local[(k >> axis) & 1][axis]);
            let p = self.place(corner);
            for axis in 0..3 {
                world[0][axis] = world[0][axis].min(p[axis]);
                world[1][axis] = world[1][axis].max(p[axis]);
            }
        }
        world
    }
}

impl SharedComponents {
    pub fn key(model: &Model, c: &Component) -> Key {
        model.shape_key(c)
    }

    /// Build each local shape once. No triangles are placed or copied for the instances here.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn new(model: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Self> {
        let mut shapes = Vec::new();
        let mut bounds = Vec::new();
        let mut indices = BTreeMap::new();
        let mut instances = Vec::new();
        for (i, (owner, element)) in model.elements.iter().enumerate() {
            if i % 256 == 0 && cancelled() {
                return None;
            }
            let crate::model::Element::Component(c) = element else { continue };
            let key = Self::key(model, c);
            let shape = match indices.get(&key) {
                Some(&n) => n,
                None => {
                    let n = shapes.len();
                    let pieces = model.component_local_pieces(c);
                    let local = pieces.iter().flat_map(|piece| piece.tris.iter().flatten());
                    let extent = local.fold(None, |state: Option<[[f64; 3]; 2]>, p| {
                        let [mut lo, mut hi] = state.unwrap_or([*p, *p]);
                        for axis in 0..3 {
                            lo[axis] = lo[axis].min(p[axis]);
                            hi[axis] = hi[axis].max(p[axis]);
                        }
                        Some([lo, hi])
                    });
                    bounds.push(extent);
                    shapes.push(pieces);
                    indices.insert(key, n);
                    n
                }
            };
            instances.push(ComponentInstance::placed(*owner, shape, &model.component_placement(c)));
        }
        (!cancelled()).then_some(Self { shapes, bounds, instances })
    }
}

/// The local form envelope of each object and type that components with no values of their own use, found once for a whole
/// pass over the model: most of a project's, each found without a key made for it, and no chunk of the pass finding it again.
pub(crate) type PlainEnvelopes<'a> = std::collections::HashMap<(&'a str, &'a str), Option<[[f64; 3]; 2]>>;

/// [`PlainEnvelopes`] of `components`. None when `cancelled`.
pub fn plain_envelopes<'a>(
    m: &Model,
    components: impl Iterator<Item = &'a Component>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<PlainEnvelopes<'a>> {
    let mut plain = PlainEnvelopes::new();
    for (i, c) in components.filter(|c| c.params.is_empty()).enumerate() {
        if i % 256 == 0 && cancelled() {
            return None;
        }
        plain.entry((c.object.as_str(), c.type_name.as_str())).or_insert_with(|| local_envelope(m, c));
    }
    Some(plain)
}

fn local_envelope(m: &Model, c: &Component) -> Option<[[f64; 3]; 2]> {
    let object = m.objects.get(&c.object)?;
    let values = m.component_values(c).ok()?;
    object.conservative_bounds(&values)
}

type SymbolKey = (String, String, String, Option<crate::graphics::Detail>);

/// Symbols in object coordinates, for the duration of a single drawing pass.
/// The same input key may be drawn at several detail levels.
#[derive(Default)]
pub(crate) struct Symbols {
    local: BTreeMap<SymbolKey, std::sync::Arc<Vec<crate::object::Tagged>>>,
    bytes: usize,
}

impl Symbols {
    pub(crate) fn marks(
        &mut self,
        c: &Component,
        f: &crate::object::ObjectDefinition,
        detail: Option<crate::graphics::Detail>,
        draw: impl FnOnce() -> Result<Vec<crate::object::Tagged>, String>,
    ) -> Result<std::sync::Arc<Vec<crate::object::Tagged>>, String> {
        let Ok(params) = serde_json::to_string(&Model::object_overrides(f, &c.params)) else {
            return draw().map(std::sync::Arc::new);
        };
        let key = (c.object.clone(), c.type_name.clone(), params, detail);
        if let Some(kept) = self.local.get(&key) {
            return Ok(kept.clone());
        }
        let marks = std::sync::Arc::new(draw()?);
        // A fitting pass only needs the extent. Do not retain a whole
        // project's worth of unique artwork to share its repeated symbols.
        use crate::object::Mark;
        let weight = marks
            .iter()
            .map(|(mark, _, _)| match mark {
                Mark::Line(line) => 16 * line.len(),
                Mark::Fill { rings, .. } | Mark::Mask(rings) => rings.iter().map(|r| 24 + 16 * r.len()).sum(),
                Mark::Label { text, layout, .. } => 512 + text.len() * 2 + 128 * (layout.runs.len() + layout.paragraphs.len()),
                Mark::Dot { .. } => 0,
            })
            .sum::<usize>();
        let bytes = 192 + key.0.len() + key.1.len() + key.2.len() + std::mem::size_of_val(marks.as_slice()) + weight;
        if self.bytes + bytes <= 16 << 20 {
            self.local.insert(key, marks.clone());
            self.bytes += bytes;
        }
        Ok(marks)
    }
}

pub struct Components<'a> {
    model: &'a Model,
    pub local: BTreeMap<Key, std::sync::Arc<Vec<Piece>>>,
    /// The heights of the model's components with no values of their own, over their base, by object, type and mirroring:
    /// most of a project's, found without a key made for each.
    plain: std::collections::HashMap<(&'a str, &'a str, bool), (f64, f64)>,
    /// The points of each geometry's triangles that may be its farthest any way across or up ([`Components::extremes`]).
    extremes: BTreeMap<Key, Vec<[f64; 3]>>,
    envelopes: BTreeMap<Key, Option<[[f64; 3]; 2]>>,
    /// Each piece's corners, each once, by geometry: what a tilted copy's heights and outline in plan are found from.
    corners: BTreeMap<Key, Vec<Vec<[f64; 3]>>>,
    symbols: Symbols,
}

impl<'a> Components<'a> {
    pub fn new(model: &'a Model) -> Self {
        Self {
            model,
            local: BTreeMap::new(),
            plain: Default::default(),
            extremes: BTreeMap::new(),
            envelopes: BTreeMap::new(),
            corners: BTreeMap::new(),
            symbols: Symbols::default(),
        }
    }

    /// Place the local marks of the variant in the component's own frame.
    pub fn marks(&mut self, c: &Component, detail: Option<crate::graphics::Detail>) -> Vec<(crate::object::Mark, crate::object::Ink)> {
        self.model.placed_component_marks(c, detail, None, Some(&mut self.symbols))
    }

    /// Supported local form envelopes, placed without building any triangles.
    pub fn envelope(&mut self, c: &Component, plain: &PlainEnvelopes) -> Option<[[f64; 3]; 2]> {
        let model = self.model;
        let local = match plain.get(&(c.object.as_str(), c.type_name.as_str())).filter(|_| c.params.is_empty()) {
            Some(local) => *local,
            None => *self.envelopes.entry(self.key(c)).or_insert_with(|| local_envelope(model, c)),
        };
        match crate::bounds::place_component(model, c, local?) {
            crate::bounds::Bounds::Box(bounds) => Some(bounds),
            _ => None,
        }
    }

    /// [`Components::heights`] of a component of the model's.
    pub fn heights_of(&mut self, c: &'a Component) -> (f64, f64) {
        if !c.params.is_empty() || c.host.is_some() || !c.solid_cuts.is_empty() {
            return self.heights(c);
        }
        let base = self.model.elevation(c.level) + c.offset;
        let key = (c.object.as_str(), c.type_name.as_str(), c.mirrored);
        let (lo, hi) = match self.plain.get(&key) {
            Some(span) => *span,
            None => {
                let span = self.local(c).iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.bottom), hi.max(p.top)));
                self.plain.insert(key, span);
                span
            }
        };
        (base + lo, base + hi)
    }

    fn key(&self, c: &impl Built) -> Key {
        c.shape_key(self.model)
    }

    /// Its pieces in its own axes: kept with the model's copies ([`crate::derived::Derived::shape`]), made once.
    fn local(&mut self, c: &impl Built) -> &[Piece] {
        let model = self.model;
        self.local.entry(self.key(c)).or_insert_with_key(|key| c.body(model, key).unwrap_or_else(|_| std::sync::Arc::new(c.uncut(model))))
    }

    /// The points of its pieces' triangles, where it is placed, that may be the farthest any way: across (along any line
    /// in plan) or up. Those within a micron of the hull of all of them in plan, and the lowest and highest: the same
    /// points [`Components::pieces`] places, by the same sums, so the farthest of them any way is the farthest of every
    /// point of its pieces, to the last bit.
    pub fn extremes(&mut self, c: &impl Built) -> Vec<[f64; 3]> {
        let key = self.key(c);
        if !self.extremes.contains_key(&key) {
            let points: Vec<[f64; 3]> = self.local(c).iter().flat_map(|pc| pc.tris.iter().flatten().copied()).collect();
            let finite = |p: &[f64; 3]| p.iter().all(|v| v.is_finite());
            let hull = crate::geom::hull(points.iter().filter(|p| finite(p)).map(|p| P2(p[0], p[1])).collect());
            let near_hull = |q: P2| match hull.len() {
                0 => true,
                1 => hull.first().is_some_and(|h| h.dist(q) <= 1e-6),
                n => (0..n).any(|i| crate::geom::dist_to_segment(q, hull[i], hull[(i + 1) % n]) <= 1e-6),
            };
            // The lowest and highest, of those that aren't NaN, as `f64::min` and `f64::max` leave NaN out.
            let (low, high) =
                points.iter().filter(|p| !p[2].is_nan()).fold((None, None), |(lo, hi): (Option<[f64; 3]>, Option<[f64; 3]>), p| {
                    (Some(lo.filter(|l| l[2] <= p[2]).unwrap_or(*p)), Some(hi.filter(|h| h[2] >= p[2]).unwrap_or(*p)))
                });
            // And any point not of finite numbers: more points never change the farthest. Each place in plan once.
            let mut kept = crate::view3d::extremes(points.iter().copied().filter(|p| !finite(p) || near_hull(P2(p[0], p[1]))));
            kept.extend(low);
            kept.extend(high);
            self.extremes.insert(key.clone(), kept);
        }
        let placed = c.placement(self.model);
        if !placed.upright {
            // Tilted, the farthest points in plan aren't those of its own plan: every point is.
            return self.local(c).iter().flat_map(|pc| pc.tris.iter().flatten().map(|p| placed.place(*p))).collect();
        }
        self.extremes.get(&key).map(|v| v.iter().map(|p| placed.place(*p)).collect()).unwrap_or_default()
    }

    /// Its geometry's heights over its base, lowest and highest: none (infinity, minus infinity) when it has no pieces.
    pub fn local_heights(&mut self, c: &impl Built) -> (f64, f64) {
        self.local(c).iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.bottom), hi.max(p.top)))
    }

    /// Its pieces' corners, each once ([`Components::corners`]).
    fn corners(&mut self, c: &impl Built) -> &[Vec<[f64; 3]>] {
        let key = self.key(c);
        if !self.corners.contains_key(&key) {
            let corners = self
                .local(c)
                .iter()
                .map(|pc| {
                    let mut bits: Vec<[u64; 3]> = pc.tris.iter().flatten().map(|p| p.map(f64::to_bits)).collect();
                    bits.sort_unstable();
                    bits.dedup();
                    let mut points: Vec<[f64; 3]> = bits.into_iter().map(|b| b.map(f64::from_bits)).collect();
                    // Collected in place, it would keep room for every triangle's.
                    points.shrink_to_fit();
                    points
                })
                .collect();
            self.corners.insert(key.clone(), corners);
        }
        self.corners.get(&key).map_or(&[], Vec::as_slice)
    }

    pub fn heights(&mut self, c: &impl Built) -> (f64, f64) {
        let placed = c.placement(self.model);
        if !placed.upright {
            // Tilted, its lowest and highest corners where it is placed, as [`Placement::piece`] finds them: no triangles
            // placed, no outline found.
            return self
                .corners(c)
                .iter()
                .flatten()
                .map(|p| placed.place(*p)[2])
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
        }
        let base = placed.origin[2];
        self.local(c).iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(base + p.bottom), hi.max(base + p.top)))
    }

    /// Its pieces' outlines in plan, as [`Components::pieces`] places them, without their triangles (upright).
    pub fn outlines(&mut self, c: &impl Built) -> Vec<P2> {
        let placed = c.placement(self.model);
        if !placed.upright {
            // Tilted, each piece's hull in plan of its corners placed, as [`Placement::piece`] finds it: a corner of several
            // triangles once, which the hull, dropping points it already has, comes to the same with.
            let outlines: Vec<P2> = self
                .corners(c)
                .iter()
                .flat_map(|points| {
                    let placed = points.iter().map(|p| placed.place(*p)).filter(|p| p.iter().all(|v| v.is_finite()));
                    crate::geom::hull(placed.map(|p| P2(p[0], p[1])).collect())
                })
                .collect();
            #[cfg(any(test, feature = "oracles"))]
            if crate::oracles::held() {
                assert_eq!(outlines, self.pieces(c).into_iter().flat_map(|p| p.outline).collect::<Vec<_>>());
            }
            return outlines;
        }
        let outlines: Vec<P2> =
            self.local(c).iter().flat_map(|pc| pc.outline.iter().map(|q| placed.place([q.0, q.1, 0.0])).map(|p| P2(p[0], p[1]))).collect();
        #[cfg(any(test, feature = "oracles"))]
        if crate::oracles::held() {
            assert_eq!(outlines, self.pieces(c).into_iter().flat_map(|p| p.outline).collect::<Vec<_>>());
        }
        outlines
    }

    /// Its pieces' plan rings where it is placed: each outline and each hole, without triangles. A tilted component gives
    /// each piece's hull in plan; its holes, which no single projection can be trusted for, are left out. What a plan's
    /// snap is built from, so an object's corners and edges are where the plan draws them.
    pub(crate) fn plan_rings(&mut self, c: &impl Built) -> Vec<Vec<P2>> {
        let placed = c.placement(self.model);
        if !placed.upright {
            return self
                .corners(c)
                .iter()
                .filter_map(|points| {
                    let hull = crate::geom::hull(
                        points
                            .iter()
                            .map(|p| placed.place(*p))
                            .filter(|p| p.iter().all(|v| v.is_finite()))
                            .map(|p| P2(p[0], p[1]))
                            .collect(),
                    );
                    (!hull.is_empty()).then_some(hull)
                })
                .collect();
        }
        let mut rings = Vec::new();
        for piece in self.local(c) {
            for ring in std::iter::once(&piece.outline).chain(&piece.holes) {
                let placed_ring: Vec<P2> = ring
                    .iter()
                    .map(|q| {
                        let p = placed.place([q.0, q.1, 0.0]);
                        P2(p[0], p[1])
                    })
                    .filter(|q| q.0.is_finite() && q.1.is_finite())
                    .collect();
                if placed_ring.len() >= 2 {
                    rings.push(placed_ring);
                }
            }
        }
        rings
    }

    /// Its pieces where it is placed, as the 3D view draws them ([`crate::hosting::Placement::solid`]): no outline in plan.
    pub fn solids(&mut self, c: &impl Built) -> Vec<Piece> {
        let placed = c.placement(self.model);
        self.local(c).iter().map(|pc| placed.solid(pc)).collect()
    }

    pub fn pieces(&mut self, c: &impl Built) -> Vec<Piece> {
        let placed = c.placement(self.model);
        self.local(c).iter().map(|pc| placed.piece(pc)).collect()
    }
}
