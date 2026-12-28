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
    /// What its body, before anything is cut from it, is one of.
    fn uncut_key(&self, m: &Model) -> Key;
    /// Its body before anything is cut from it.
    fn uncut(&self, m: &Model) -> Vec<Piece>;
    fn placement(&self, m: &Model) -> crate::hosting::Placement;
    /// The elements whose bodies are cut from it.
    fn operators(&self) -> &[crate::model::Guid];
    /// The walls that hold it up, where they reach into it.
    fn supports(&self, _m: &Model) -> Vec<Id> {
        Vec::new()
    }

    /// What its body, its cuts made, is one of.
    fn shape_key(&self, m: &Model) -> Key {
        let mut key = self.uncut_key(m);
        let supports = self.supports(m);
        if !self.operators().is_empty() || !supports.is_empty() {
            // Operands can depend on neighbours, openings, levels and joins.
            // An unrelated edit may preserve the operators, never the placement.
            use std::fmt::Write;
            let _ = write!(key.3, "|{:?}|{:?}|{:?}|{supports:?}", m.cut_state(), self.operators(), self.placement(m));
        }
        key
    }

    /// Its body in its own axes; none where it can't be cut.
    fn body(&self, m: &Model, key: &Key) -> Result<std::sync::Arc<Vec<Piece>>, String>
    where
        Self: Sized,
    {
        let supports = self.supports(m);
        if self.operators().is_empty() && supports.is_empty() {
            return m.derived.shape(m, key, || Ok(std::sync::Arc::new(self.uncut(m))));
        }
        m.derived.cut_shape(m, key, || crate::solid_cuts::subtract(m, self, &supports))
    }
}

impl Built for Component {
    fn uncut_key(&self, m: &Model) -> Key {
        m.uncut_shape_key(self)
    }

    fn uncut(&self, m: &Model) -> Vec<Piece> {
        if self.solid_cuts.is_empty() {
            return m.uncut_pieces(self);
        }
        // Two neighbours may have different operators but still start from
        // the same solid. Subtract on a private copy, never on a shared mesh.
        m.derived
            .shape(m, &m.uncut_shape_key(self), || Ok(std::sync::Arc::new(m.uncut_pieces(self))))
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
    m.component_box(&c.object, &c.type_name, &c.params)
}

const SYMBOL_BYTES: usize = 16 << 20;
// Some(variant) keys the full overrides. None keys exact evaluated inputs
// of the local drawing, independent of the variant that supplied them.
type SymbolKey = (String, Option<String>, String, Option<crate::graphics::Detail>);
type Marks = std::sync::Arc<Vec<crate::object::Tagged>>;

/// Read every branch once per definition. Unanalysed symbols, nested parts
/// and text substitutions keep the full variant key.
fn symbol_inputs(f: &crate::object::ObjectDefinition) -> Option<Vec<String>> {
    if !f.nested.is_empty() || f.symbols.is_empty() || f.symbols.len() > 128 {
        return None;
    }
    if f.types.len() < 2 && !f.allows_overrides() && !f.parameters.iter().any(|p| p.instance) {
        return None;
    }
    let mut names = std::collections::BTreeSet::new();
    let mut left = 8192usize;
    for symbol in &f.symbols {
        if symbol.text.is_some() {
            return None;
        }
        for name in symbol.style.iter().chain(symbol.fill.iter().filter_map(|fill| fill.pattern.as_ref())) {
            left = left.checked_sub(name.len())?;
            names.insert(name.clone());
        }
        for expr in symbol.exprs() {
            left = left.checked_sub(1)?;
            if let crate::object::Expr::Formula(text) = expr {
                left = left.checked_sub(text.len())?;
                if text.chars().count() > crate::object::MAX_FORMULA {
                    return None;
                }
                names.extend(crate::object::names(text).ok()?);
            }
        }
    }
    (names.len() <= 64).then(|| names.into_iter().collect())
}

/// Symbols in object coordinates, for the duration of a single drawing pass.
/// The same input key may be drawn at several detail levels.
#[derive(Default)]
pub(crate) struct Symbols {
    local: BTreeMap<SymbolKey, Marks>,
    inputs: BTreeMap<String, Option<Vec<String>>>,
    bytes: usize,
}

impl Symbols {
    fn projection(
        &mut self,
        c: &Component,
        f: &crate::object::ObjectDefinition,
        values: &BTreeMap<String, crate::object::Val>,
        detail: Option<crate::graphics::Detail>,
    ) -> Option<SymbolKey> {
        use crate::object::Val;
        if !self.inputs.contains_key(&c.object) {
            if self.bytes + (16 << 10) > SYMBOL_BYTES {
                return None;
            }
            let names = symbol_inputs(f);
            let bytes = 192
                + c.object.len()
                + names.as_ref().map_or(0, |names| {
                    names.capacity() * std::mem::size_of::<String>() + names.iter().map(String::capacity).sum::<usize>()
                });
            if self.bytes + bytes > SYMBOL_BYTES {
                return None;
            }
            self.inputs.insert(c.object.clone(), names);
            self.bytes += bytes;
        }
        let names = self.inputs.get(&c.object)?.as_ref()?;
        // Compare resolved local values as well as parameters. Never infer an
        // input from the displayed text, or round a dimension for matching.
        let mut left = 4096usize;
        let mut inputs = Vec::with_capacity(names.len());
        for name in names {
            inputs.push(match values.get(name)? {
                Val::Number(n) => (Some(n.to_bits()), None),
                Val::Text(s) => {
                    left = left.checked_sub(s.len())?;
                    (None, Some(s.as_str()))
                }
            });
        }
        Some((c.object.clone(), None, serde_json::to_string(&inputs).ok()?, detail))
    }

    fn keep(&mut self, key: SymbolKey, marks: &Marks, weight: usize) -> bool {
        let bytes = 192 + key.0.capacity() + key.1.as_ref().map_or(0, String::capacity) + key.2.capacity() + weight;
        if self.bytes + bytes > SYMBOL_BYTES {
            return false;
        }
        self.local.insert(key, marks.clone());
        self.bytes += bytes;
        true
    }

    pub(crate) fn marks(
        &mut self,
        c: &Component,
        f: &crate::object::ObjectDefinition,
        values: &BTreeMap<String, crate::object::Val>,
        detail: Option<crate::graphics::Detail>,
        draw: impl FnOnce() -> Result<Marks, String>,
    ) -> Result<Marks, String> {
        let Ok(params) = serde_json::to_string(&Model::object_overrides(f, &c.params)) else {
            return draw();
        };
        let key = (c.object.clone(), Some(c.type_name.clone()), params, detail);
        if let Some(kept) = self.local.get(&key) {
            return Ok(kept.clone());
        }
        let projection = self.projection(c, f, values, detail);
        if let Some(marks) = projection.as_ref().and_then(|k| self.local.get(k)).cloned() {
            self.keep(key, &marks, 0);
            return Ok(marks);
        }
        let marks = draw()?;
        // A fitting pass only needs the extent. Do not retain a whole
        // project's worth of unique artwork to share its repeated symbols.
        if self.keep(key, &marks, marks_weight(&marks))
            && let Some(alias) = projection
        {
            self.keep(alias, &marks, 0);
        }
        Ok(marks)
    }
}

/// How many bytes `marks` hold, about.
pub(crate) fn marks_weight(marks: &[crate::object::Tagged]) -> usize {
    use crate::object::Mark;
    let held = marks.iter().map(|(mark, _, _)| match mark {
        Mark::Line(line) => 16 * line.len(),
        Mark::Fill { rings, .. } | Mark::Mask(rings) => rings.iter().map(|r| 24 + 16 * r.len()).sum(),
        Mark::Label { text, layout, .. } => 512 + text.len() * 2 + 128 * (layout.runs.len() + layout.paragraphs.len()),
        Mark::Dot { .. } => 0,
    });
    std::mem::size_of_val(marks) + held.sum::<usize>()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::Detail;
    use crate::object::ObjectDefinition;
    use serde_json::json;
    use std::sync::Arc;

    #[test]
    fn symbol_projection_shares_different_heights_but_observes_plan_values_style_and_detail() {
        let m = Model::new("Projections");
        let mut c: Component = serde_json::from_value(json!({
            "object":"Cabinet","variant":"Low","level":m.guid(100000),"at":[0,0]
        }))
        .unwrap();
        let f: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[
                {"name":"Height","value":750,"instance":true},
                {"name":"Span","value":500,"instance":true},
                {"name":"End","formula":"Span + 2"},
                {"name":"Stroke","kind":"linestyle","value":"Solid","instance":true}
            ],
            "types":{"Low":{},"Tall":{"Height":900}},
            "symbols":[{"line":[[0,0],["End",0]],"style":"Stroke"}]
        }))
        .unwrap();
        let mut cache = Symbols::default();
        let mut get = |c: &Component, detail| {
            let v = f.values(&c.type_name, &c.params).unwrap();
            let direct = f.marks_in(&v, detail).unwrap();
            let got = cache.marks(c, &f, &v, Some(detail), || Ok(Arc::new(direct.clone()))).unwrap();
            assert_eq!(got.as_ref(), &direct);
            got
        };
        let low = get(&c, Detail::Fine);
        c.type_name = "Tall".into();
        assert!(Arc::ptr_eq(&low, &get(&c, Detail::Fine)));
        c.params.insert("Height".into(), json!(1400));
        assert!(Arc::ptr_eq(&low, &get(&c, Detail::Fine)));
        c.params.insert("Span".into(), json!(500.0000001));
        let wider = get(&c, Detail::Fine);
        assert!(!Arc::ptr_eq(&low, &wider));
        c.params.insert("Stroke".into(), json!("Dashed"));
        let dashed = get(&c, Detail::Fine);
        assert!(!Arc::ptr_eq(&wider, &dashed));
        assert!(get(&c, Detail::Coarse).is_empty());
        assert!(cache.bytes <= SYMBOL_BYTES);
    }

    #[test]
    fn a_components_marks_are_worked_out_once_for_every_view_until_its_object_or_its_values_change() {
        let mut m = Model::new("Marks");
        let object = |to: i32| -> ObjectDefinition {
            serde_json::from_value(json!({
                "parameters":[{"name":"Span","value":500,"instance":true}],
                "types":{"T":{}},
                "symbols":[{"line":[[0,0],["Span",to]]}]
            }))
            .unwrap()
        };
        m.objects.insert("Part".into(), object(0));
        let mut c: Component = serde_json::from_value(json!({"object":"Part","variant":"T","level":m.guid(100000),"at":[0,0]})).unwrap();
        // How many times they are worked out to draw `c` in a plan of its own.
        let made = std::cell::Cell::new(0);
        let drawn = |m: &Model, c: &Component, detail: Option<Detail>| {
            let values = m.component_values(c).unwrap();
            let f = m.objects.get(&c.object).unwrap();
            let marks = m.kept_marks(c, detail, || {
                made.set(made.get() + 1);
                match detail {
                    Some(d) => f.marks_in(&values, d),
                    None => f.marks_tagged(&values),
                }
            });
            // What a pass draws is them, placed.
            assert_eq!(Components::new(m).marks(c, detail).len(), marks.as_ref().unwrap().len());
            marks.unwrap()
        };
        let first = drawn(&m, &c, Some(Detail::Fine));
        assert!(Arc::ptr_eq(&first, &drawn(&m, &c, Some(Detail::Fine))));
        let copy = m.clone();
        assert!(Arc::ptr_eq(&first, &drawn(&copy, &c, Some(Detail::Fine))), "a copy of the model works them out again");
        assert_eq!(made.get(), 1);
        assert_eq!(drawn(&m, &c, Some(Detail::Coarse)).len(), 0, "another detail level's");
        assert_eq!(drawn(&m, &c, None), first);
        c.params.insert("Span".into(), json!(700));
        assert_ne!(drawn(&m, &c, Some(Detail::Fine)), first, "other values'");
        c.params.clear();
        m.objects.insert("Part".into(), object(9));
        assert_ne!(drawn(&m, &c, Some(Detail::Fine)), first, "its object's before the edit");
    }

    #[test]
    fn symbol_projection_keeps_the_full_key_for_unanalysed_inputs() {
        for symbol in [json!({"line":[[0,0],["Span +",0]]}), json!({"text":{"at":[0,0],"height":2.5,"value":"{Height}"}})] {
            let f = serde_json::from_value(json!({"types":{"T":{},"U":{}},"symbols":[symbol]})).unwrap();
            assert!(symbol_inputs(&f).is_none());
        }
    }

    #[test]
    fn symbol_projection_does_not_guess_missing_inputs_or_exceed_the_pass_budget() {
        let m = Model::new("Preview");
        let c = serde_json::from_value(json!({"object":"Part","variant":"T","level":m.guid(100000),"at":[0,0]})).unwrap();
        let f: ObjectDefinition = serde_json::from_value(json!({
            "types":{"T":{},"U":{}},
            "symbols":[{"line":[[0,0],["if(1,10,Missing)",0]]}]
        }))
        .unwrap();
        let values = BTreeMap::new();
        let draw = || f.marks_tagged(&values).map(Arc::new);
        let mut cache = Symbols::default();
        let first = cache.marks(&c, &f, &values, None, draw).unwrap();
        assert_eq!(cache.local.len(), 1);
        assert!(Arc::ptr_eq(&first, &cache.marks(&c, &f, &values, None, draw).unwrap()));
        let mut full = Symbols { bytes: SYMBOL_BYTES - 1, ..Default::default() };
        assert_eq!(full.marks(&c, &f, &values, None, draw).unwrap(), first);
        assert!(full.inputs.is_empty() && full.local.is_empty());
    }
}
