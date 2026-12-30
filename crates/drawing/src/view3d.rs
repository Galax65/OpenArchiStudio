//! The 3D view: the model as solids (walls with their doors and windows cut out, floor slabs and
//! ceilings with the shafts through them cut out, door and window panels, columns, stairs' steps, roofs' slopes) in an axonometric projection, as Revit's default 3D view shows it. A
//! depth buffer keeps the nearest surface at each pixel; faces are shaded by how they turn to
//! the light, and an edge is drawn wherever the plane a pixel shows changes, so coplanar faces
//! (joined walls' tops, a face's triangles) read as one. The picture keeps which element each
//! pixel shows, for picking. Sections and elevations use the same pictures, clipped at their
//! line and in hidden line, and cut the same solids.

use crate::geom;
use crate::geom::P2;
use crate::graphics::Look;
use crate::graphics::VisualStyle;
use crate::model::Element;
use crate::model::Id;
use crate::model::Layer;
use crate::model::Model;
use crate::model::TOL;
use crate::paint;
use crate::render::PAPER;
use crate::render::Rgb;
use crate::render::clip;
use crate::texture::Sampler;
use crate::walls;
use crate::walls::Plane;
pub use caps::CapSource;
pub use caps::CapTri;
pub use caps::Caps;
pub use fragments::FragmentStats;
pub use fragments::SectionCache;
pub use openarchistudio_model::view3d::*;
use patch::Part;
pub use patch::Patched;
pub use patch::Under;
pub use picking::PickCandidate;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::OnceLock;

pub mod background;
pub mod cache;

pub mod document;

pub mod gpu;
mod lining;
mod stories;

/// Indexed by the same surface slot as a texture, including matt finishes
/// without an image. The lookup is shared by the CPU and the GPU.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Response {
    color: [u8; 3],
    ambient: u8,
    diffuse: u8,
}

fn responses(m: &Model) -> Vec<Option<Response>> {
    if !m.materials.values().any(|mat| mat.reflectance.is_some()) {
        return Vec::new();
    }
    std::iter::once(None)
        .chain(
            m.materials.values().map(|mat| mat.reflectance.map(|r| Response { color: mat.color, ambient: r.ambient, diffuse: r.diffuse })),
        )
        .collect()
}

/// Interpolate incidence across curved surfaces. Apply the colour of the
/// two light sources after sampling the finish, before shadows and tints.
#[derive(Clone, Copy)]
struct Lighting {
    ambient: P3,
    direct: P3,
}

impl Lighting {
    fn new(look: &Look) -> Self {
        let (ambient, direct) = look.daylight.unwrap_or_default().factors();
        Self { ambient, direct }
    }

    fn reflected(self, response: Option<Response>) -> Self {
        let Some(r) = response else { return self };
        Self {
            ambient: self.ambient.map(|c| c * f64::from(r.ambient) / 100.),
            direct: self.direct.map(|c| c * f64::from(r.diffuse) / 100.),
        }
    }

    fn shade(self, color: Rgb, incidence: f64) -> Rgb {
        let channel = |i: usize, v: u8| (f64::from(v) * (self.ambient[i] + self.direct[i] * incidence)).round() as u8;
        Rgb(channel(0, color.0), channel(1, color.1), channel(2, color.2))
    }
}

/// The smallest picture, in pixels, whose bands the render pool is asked to draw: below it the pool costs more than it saves.
/// Small windows and scenes asked for the pool before, and went without.
const POOL_PIXELS: usize = 64 * 64;

/// How much of the view's pixels a processor picture is made from: all of them at rest, half of them on each axis while the
/// camera moves. A half picture is stretched over the view, so it covers the same model with a quarter of the pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureScale {
    Full,
    Half,
}

impl PictureScale {
    /// The picture's size for a view of `(w, h)` pixels: the same, or half, at least one pixel a side.
    pub fn size(self, (w, h): (u32, u32)) -> (u32, u32) {
        match self {
            PictureScale::Full => (w.max(1), h.max(1)),
            PictureScale::Half => ((w / 2).max(1), (h / 2).max(1)),
        }
    }

    /// Whether this is the view's own size.
    pub fn is_full(self) -> bool {
        self == PictureScale::Full
    }

    /// `cam` looking at the same model through the same lens, but taking a picture of this scale's size.
    fn camera(self, cam: &Camera) -> Camera {
        if self.is_full() {
            return *cam;
        }
        let (w, h) = self.size((cam.width, cam.height));
        let mut scaled = cam.sized(w, h, cam.lens);
        // A parallel camera's scale is pixels per mm, so a smaller picture must take fewer pixels per mm; `sized` keeps it.
        if cam.focal().is_none() {
            scaled.scale = cam.scale * f64::from(w) / f64::from(cam.width.max(1));
        }
        scaled
    }
}

/// Where faces meet.
pub const EDGE: Rgb = Rgb(48, 48, 48);

/// What a level's plane is outlined in.
const DATUM: Rgb = Rgb(60, 100, 150);

/// Room around a fitted model, px.
const MARGIN: f64 = 30.0;

/// How far apart in depth two neighbouring pixels on different planes must be for a silhouette between them: four pixels'
/// worth, more than the slope of any face but one seen nearly edge on.
const OUTLINE_GAP: f64 = 4.0;

/// Where ambient shadows look round a pixel for what rises toward the eye about it: the pixels across from each other at
/// these offsets, on four lines through it at two reaches (the card's `AMBIENT` is the same).
const AMBIENT: [(i32, i32); 8] = [(12, 0), (0, 12), (8, 8), (8, -8), (6, 0), (0, 6), (4, 4), (4, -4)];

/// A neighbour further off in depth than this many pixels' worth a pixel is on something else (in front, or behind), not
/// the corner the pixel is in.
const AMBIENT_REACH: f64 = 4.0;

/// How dark the deepest ambient shadow is: the share of the light it takes.
const AMBIENT_DARK: f64 = 0.6;

/// Retained geometry with per-snapshot appearance. Copying prepared work shares
/// triangle/outline storage; applying paint happens only when making a scene.
#[derive(Clone)]
pub enum Prepared {
    Owned(Solid),
    Shared { geometry: Arc<Solid>, paint: Option<(Rgb, u32)> },
}

impl From<Solid> for Prepared {
    fn from(solid: Solid) -> Self {
        Self::Owned(solid)
    }
}

impl std::ops::Deref for Prepared {
    type Target = Solid;
    fn deref(&self) -> &Solid {
        match self {
            Self::Owned(solid) => solid,
            Self::Shared { geometry, .. } => geometry,
        }
    }
}

impl Prepared {
    /// Whether it is `solid`, painted as it is.
    pub(crate) fn is(&self, solid: &Solid) -> bool {
        match self {
            Self::Owned(own) => own == solid,
            Self::Shared { geometry, paint: None } => **geometry == *solid,
            Self::Shared { .. } => self.painted() == *solid,
        }
    }

    pub fn painted(&self) -> Solid {
        let mut solid = (**self).clone();
        if let Self::Shared { paint: Some((color, tex)), .. } = self {
            match &mut solid {
                Solid::Box { color: c, tex: t, .. }
                | Solid::Slab { color: c, tex: t, .. }
                | Solid::Prism { color: c, tex: t, .. }
                | Solid::Mesh { color: c, tex: t, .. } => (*c, *t) = (*color, *tex),
            }
        }
        solid
    }
}

/// Preserve the uncached renderer's original contiguous storage. Cached preparation
/// may mix owned and shared geometry without converting the full oracle's buffer.
pub enum PreparedSolids {
    Owned(Vec<Solid>),
    Cached(Vec<Prepared>),
}

impl PreparedSolids {
    fn slices(&self, range: std::ops::Range<usize>) -> (&[Solid], &[Prepared]) {
        match self {
            Self::Owned(solids) => (solids.get(range).unwrap_or_default(), &[]),
            Self::Cached(solids) => (&[], solids.get(range).unwrap_or_default()),
        }
    }

    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Owned(solids) => solids.len(),
            Self::Cached(solids) => solids.len(),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Solid> {
        self.in_range(0..self.len())
    }

    /// Where element `id`'s are, they being in the order of the elements that own them.
    pub(crate) fn of_owner(&self, id: Id) -> std::ops::Range<usize> {
        fn of<T>(v: &[T], owner: impl Fn(&T) -> Id, id: Id) -> std::ops::Range<usize> {
            v.partition_point(|s| owner(s) < id)..v.partition_point(|s| owner(s) <= id)
        }
        match self {
            Self::Owned(v) => of(v, Solid::owner, id),
            Self::Cached(v) => of(v, |p| p.owner(), id),
        }
    }

    /// Each of `edits` made: the solids in its range, the ranges in order and apart, replaced by its own.
    pub(crate) fn splice(&mut self, edits: Vec<(std::ops::Range<usize>, Vec<Solid>)>) {
        fn splice<T>(v: &mut Vec<T>, edits: Vec<(std::ops::Range<usize>, Vec<Solid>)>, make: impl Fn(Solid) -> T) {
            // As many as there were, each in place.
            if edits.iter().all(|(r, new)| r.len() == new.len()) {
                for (r, new) in edits {
                    for (slot, s) in v.get_mut(r).unwrap_or_default().iter_mut().zip(new) {
                        *slot = make(s);
                    }
                }
                return;
            }
            // Else all moved once into a list of the new length.
            let grown: usize = edits.iter().map(|(_, new)| new.len()).sum();
            let old = std::mem::take(v);
            let mut out = Vec::with_capacity(old.len() + grown);
            let (mut it, mut at) = (old.into_iter(), 0);
            for (r, new) in edits {
                out.extend(it.by_ref().take(r.start.saturating_sub(at)));
                it.by_ref().take(r.len()).for_each(drop);
                out.extend(new.into_iter().map(&make));
                at = r.end.max(at);
            }
            out.extend(it);
            *v = out;
        }
        match self {
            Self::Owned(v) => splice(v, edits, |s| s),
            Self::Cached(v) => splice(v, edits, Prepared::Owned),
        }
    }

    /// Whether those in `range` are `solids`.
    pub(crate) fn are(&self, range: std::ops::Range<usize>, solids: &[Solid]) -> bool {
        let (owned, cached) = self.slices(range);
        if !owned.is_empty() {
            return owned == solids;
        }
        cached.len() == solids.len() && cached.iter().zip(solids).all(|(p, s)| p.is(s))
    }

    pub(crate) fn in_range(&self, range: std::ops::Range<usize>) -> impl Iterator<Item = &Solid> {
        let (owned, cached) = self.slices(range);
        owned.iter().chain(cached.iter().map(|s| &**s))
    }

    pub(crate) fn painted(&self, range: std::ops::Range<usize>) -> impl Iterator<Item = Solid> {
        let (owned, cached) = self.slices(range);
        owned.iter().cloned().chain(cached.iter().map(Prepared::painted))
    }
}

pub mod caps;

pub mod fragments;
mod mapping;

pub mod patch;

pub mod picking;

pub mod screen;

pub mod tris;

pub mod update;

pub(crate) type PreparedMade = (Vec<Prepared>, Vec<(Id, Vec<P3>)>, Vec<Option<[P3; 2]>>);

/// The corner normals of each triangle of a curved surface, for it to shade smoothly across its
/// facets: the unit normals of that surface's triangles that meet at a corner, averaged by the angle
/// each makes there (so a quad cut into two triangles weighs the same at every corner). A crease keeps
/// its step: only a surface's own triangles are averaged. None for the rest, flat faces among them.
fn corner_normals(tris: &[Tri]) -> Vec<Option<Arc<[P3; 3]>>> {
    corner_normal_values(tris).into_iter().map(|n| n.map(Arc::new)).collect()
}

/// [`corner_normals`], as values.
fn corner_normal_values(tris: &[Tri]) -> Vec<Option<[P3; 3]>> {
    let face = |t: &Tri| unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
    // A corner of a surface, to a micron: its triangles' own corners are a file's roundings of it.
    let at = |key: (Id, usize), p: P3| (key, p.map(|x| (x * 1e3).round() as i64));
    let mut sums: HashMap<((Id, usize), [i64; 3]), P3> = HashMap::new();
    for t in tris {
        let Some(key) = t.curve else { continue };
        let n = face(t);
        if dot(n, n) > 0.5 {
            for k in 0..3 {
                let (p, q, r) = (t.p[k], t.p[(k + 1) % 3], t.p[(k + 2) % 3]);
                let angle = dot(unit(sub(q, p)), unit(sub(r, p))).clamp(-1.0, 1.0).acos();
                let sum = sums.entry(at(key, p)).or_default();
                *sum = add(*sum, mul(n, angle));
            }
        }
    }
    tris.iter()
        .map(|t| {
            let (key, n) = (t.curve?, face(t));
            // Never turned from its own face; where nothing averages, its face's.
            let corner = |p: P3| {
                let m = sums.get(&at(key, p)).map_or([0.0; 3], |s| unit(*s));
                if dot(m, n) > 0.0 { m } else { n }
            };
            (dot(n, n) > 0.5).then(|| t.p.map(corner))
        })
        .collect()
}

/// [`solids`] but the components', and each element's [`extremes`] (a component's from
/// [`crate::component_geometry::Components::extremes`], placed): the points that may be farthest any way. What a section's
/// frame and cut ask of the model, without the components' triangles (a section that cuts one makes its pieces then).
pub fn solids_and_extremes(m: &Model) -> Made {
    solids_and_extremes_cancellable(m, 0, &|| false).unwrap_or_default()
}

pub(crate) fn solids_and_extremes_cancellable(m: &Model, joins: u32, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Made> {
    parts::section(m, joins, cancelled)
}

/// The internal-coordinate boxes of the named elements' 3D geometry. Elements without geometry have no entry.
pub fn bounds_among(m: &Model, among: &BTreeSet<Id>) -> BTreeMap<Id, [P3; 2]> {
    witness_geometry(m, among).into_iter().map(|(id, h)| (id, h.bounds)).collect()
}

/// The solids of `elements`, each element's with its points that may be its farthest, as [`solids_and_extremes`] makes them: a
/// component's points and no solids, another's points only where it has solids.
pub(crate) fn element_solids(m: &Model, elements: &[(Id, &Element)], index: &walls::Index) -> HashMap<Id, (Vec<Solid>, Option<Vec<P3>>)> {
    let part = |chunk: &[(Id, &Element)]| {
        let mut components = crate::component_geometry::Components::new(m);
        let mut out = Vec::with_capacity(chunk.len());
        for &(id, e) in chunk {
            match e {
                Element::Component(_) => out.push((id, (Vec::new(), Some(lazy_points(m, id, e, &mut components))))),
                _ => {
                    let own = parts::with_components(m, &[(id, e)], Some(index), &mut components);
                    let points = (!own.is_empty()).then(|| extremes(own.iter().flat_map(Solid::corners)));
                    out.push((id, (own, points)));
                }
            }
        }
        out
    };
    match (elements.len() >= 256).then(render_pool).flatten() {
        Some(pool) => {
            use rayon::prelude::*;
            pool.install(|| elements.par_chunks(32).map(part).collect::<Vec<_>>()).into_iter().flatten().collect()
        }
        None => part(elements).into_iter().collect(),
    }
}

/// As the full preparation oracle, but supported components supply conservative
/// boxes and empty point slots, marked in the list beside `placed`. Their exact
/// extrema can be resolved by the work.
pub(crate) fn solids_and_extremes_deferred(m: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<(Made, Vec<bool>)> {
    if cancelled() {
        return None;
    }
    m.lookup();
    let elements: Vec<_> = m.elements.iter().map(|(&id, e)| (id, e)).collect();
    let index = walls::Index::new(m);
    if cancelled() {
        return None;
    }
    let plain = crate::component_geometry::plain_envelopes(
        m,
        elements.iter().filter_map(|(_, e)| match e {
            Element::Component(c) => Some(c),
            _ => None,
        }),
        cancelled,
    )?;
    let part = |chunk: &[(Id, &Element)]| -> Option<(Made, Vec<bool>)> {
        let mut components = crate::component_geometry::Components::new(m);
        let (mut solids, mut placed, mut boxes, mut deferred) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for &(id, e) in chunk {
            if cancelled() {
                return None;
            }
            if let Element::Component(c) = e {
                if !m.solid_target(id)
                    && let Some(envelope) = components.envelope(c, &plain)
                {
                    placed.push((id, Vec::new()));
                    boxes.push(Some(envelope));
                    deferred.push(true);
                } else {
                    let points = lazy_points(m, id, e, &mut components);
                    boxes.push(bounds(points.iter().copied()));
                    placed.push((id, points));
                    deferred.push(false);
                }
            } else if !m.solid_target(id)
                && let Some(reach) = lazy_run_box(m, id, e)
            {
                placed.push((id, Vec::new()));
                boxes.push(Some(reach));
                deferred.push(true);
            } else {
                let own = parts::with_components(m, &[(id, e)], Some(&index), &mut components);
                if !own.is_empty() {
                    let points = extremes(own.iter().flat_map(Solid::corners));
                    boxes.push(bounds(points.iter().copied()));
                    placed.push((id, points));
                    deferred.push(false);
                }
                solids.extend(own);
            }
        }
        Some(((solids, placed, boxes), deferred))
    };
    let parts = match (elements.len() >= 1000).then(render_pool).flatten() {
        Some(pool) => {
            use rayon::prelude::*;
            pool.install(|| elements.par_chunks(256).map(part).collect::<Option<Vec<_>>>())?
        }
        None => vec![part(&elements)?],
    };
    let (mut solids, mut placed, mut boxes, mut deferred) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for ((s, p, b), d) in parts {
        if cancelled() {
            return None;
        }
        solids.extend(s);
        placed.extend(p);
        boxes.extend(b);
        deferred.extend(d);
    }
    Some(((solids, placed, boxes), deferred))
}

/// The box of a round run, whose tube is the most a work would hold and whose place alone says where it is: most are hidden,
/// and made only for a view that needs them. None for what isn't one, or has no finite box: made now. A steel tube (a CHS)
/// that may join runs on past its ends to the planes that cut it (`runs::joined_cap`), never farther than the widest arm
/// there is wide: its box takes the widest type of its category in plan round it.
fn lazy_run_box(m: &Model, id: Id, e: &Element) -> Option<[P3; 2]> {
    let r = e.run()?;
    let g = m.run_geom(e)?;
    if !g.round {
        return None;
    }
    let crate::bounds::Bounds::Box([lo, hi]) = crate::bounds::primitive(m, id) else { return None };
    let joins = r.join && crate::runs::joinable(&g) && m.run_type(e).is_some_and(|t| t.profile.is_some());
    let past = match m.types.runs.get(e.category()) {
        Some(types) if joins => types.values().map(|t| t.width).filter(|w| w.is_finite()).fold(0.0, f64::max),
        _ => 0.0,
    };
    Some([[lo[0] - past, lo[1] - past, lo[2]], [hi[0] + past, hi[1] + past, hi[2]]])
}

/// The points that may be farthest of an element whose preparation was deferred, as preparing it would have found them.
pub(crate) fn lazy_points(m: &Model, id: Id, e: &Element, components: &mut crate::component_geometry::Components) -> Vec<P3> {
    match e {
        Element::Component(c) if !m.solid_target(id) => components.extremes(c),
        _ => extremes(lazy_solids(m, id, e, components).iter().flat_map(Solid::corners)),
    }
}

/// The voids of what is on host `id`'s faces that reach it, as [`Model::hosted_voids`] gives them: those whose boxes reach
/// into one of its solids' before anything cuts it (a wall's prisms, a floor's, a ceiling's or a roof's slabs), so an IFC
/// opening is written for a hole there is.
pub fn reaching_voids(m: &Model, id: Id) -> Vec<(Id, Vec<Vec<[P3; 3]>>)> {
    let found = m.hosted_voids(id);
    if found.is_empty() {
        return found;
    }
    let solids = match m.elements.get(id) {
        Some(Element::Wall(_)) => walls::prisms(m, id, true)
            .into_iter()
            .map(|p| Solid::Prism {
                owner: id,
                color: WALL,
                tex: 0,
                ring: p.ring,
                bottom: p.bottom,
                top: p.top,
                curve: p.curve,
                part: 0,
                vis: 0,
            })
            .collect(),
        Some(e) => slab_solids(m, id, e, None),
        None => Vec::new(),
    };
    let boxes: Vec<(P3, P3)> = solids
        .iter()
        .map(|s| {
            let mut made = Vec::new();
            s.tris(&mut made);
            tri_box(&made.into_iter().map(|t| t.p).collect::<Vec<_>>())
        })
        .collect();
    found
        .into_iter()
        .filter_map(|(c, voids)| {
            let voids: Vec<_> = voids
                .into_iter()
                .filter(|v| {
                    let (lo, hi) = tri_box(v);
                    boxes.iter().any(|(a, b)| (0..3).all(|k| lo[k] < b[k] && a[k] < hi[k]))
                })
                .collect();
            (!voids.is_empty()).then_some((c, voids))
        })
        .collect()
}

/// The rings in plan where the level plane at height `z_at(centre)` cuts each void that a component on a face of `host`
/// cuts it with: `z_at` given the middle of the void's box in plan, so a plan finds the hole just inside the face it sees.
pub(crate) fn host_holes(m: &Model, host: Id, z_at: impl Fn(P2) -> Option<f64>) -> Vec<Vec<P2>> {
    visible_host_holes(m, host, z_at, |_| true)
}

pub(crate) fn visible_host_holes(m: &Model, host: Id, z_at: impl Fn(P2) -> Option<f64>, show: impl Fn(Id) -> bool) -> Vec<Vec<P2>> {
    let mut out = Vec::new();
    for (id, voids) in m.hosted_voids(host) {
        if !show(id) {
            continue;
        }
        for v in voids {
            let (lo, hi) = tri_box(&v);
            let Some(z) = z_at(P2((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0)) else { continue };
            if z <= lo[2] || z >= hi[2] {
                continue;
            }
            out.extend(level_slice(&v, z).into_iter().filter(|r| r.len() >= 3));
        }
    }
    out
}

/// A curtain wall's box parts as copies of shapes shared by every wall, each with where its first triangle is among the wall's:
/// a box of one size in one material is one shape, whichever way its wall runs. A mitred bar is drawn from its own triangles.
fn curtain_copies(
    m: &Model,
    id: Id,
    w: &crate::model::Wall,
    keys: &mut HashMap<ShapeKey, usize>,
    shapes: &mut Vec<Vec<[P3; 3]>>,
) -> Vec<(usize, crate::component_geometry::ComponentInstance)> {
    use crate::curtain;
    // The full-detail instancing offsets are only valid for a full
    // curtain. A scheme or a simplified profile has other triangles.
    if m.model_options.model_parts(None).curtain != Default::default() {
        return Vec::new();
    }
    let l = curtain::layout(m, w);
    let f = &l.surface;
    let mut out = Vec::with_capacity(l.parts.len());
    let mut first = 0;
    for piece in l.pieces() {
        let Some(p) = l.parts.get(piece.first) else { continue };
        let Some(s) = l.shapes.get(p.shape as usize) else { continue };
        if s.is_cut() {
            first += s.tris().len();
            continue;
        }
        let key = ShapeKey::Part(curtain_material(m, s).to_string(), piece.size.map(f64::to_bits));
        let shape = *keys.entry(key).or_insert_with(|| {
            let [da, dz, dc] = piece.size.map(|x| x / 2.0);
            let mut tris = Vec::with_capacity(12);
            let local = Frame { o: P2(0.0, 0.0), u: P2(1.0, 0.0), n: P2(0.0, 1.0) };
            local.cuboid(&mut tris, id, (WALL, 0), (-da, da), (-dc, dc), (-dz, dz));
            shapes.push(tris.into_iter().map(|t| t.p).collect());
            shapes.len() - 1
        });
        let [along, up, across] = piece.centre;
        // Along its run, across its face and up it: a slanted wall's parts tilt with it.
        let copy =
            crate::component_geometry::ComponentInstance { owner: id, shape, at: f.at(along, up, across), axes: f.axes(along, p.turn) };
        if copy.solid() {
            out.push((first, copy));
        }
        first += 12;
    }
    out
}

/// Each triangle's plane, as an index the triangles lying in it (within half a millimetre) share;
/// the facets of one curved surface (a curved wall's face, a mesh's curve) share one too.
fn planes(tris: &[Tri]) -> Vec<usize> {
    let mut table = PlaneTable::default();
    tris.iter().map(|t| table.assign(t)).collect()
}

/// A map the scene's making looks up a few times a triangle: hashed in a few instructions a word, as SipHash's guard against
/// keys chosen to collide buys nothing there (a scene's keys are its own geometry's) and costs most of the lookup.
pub(crate) type QuickMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<Quick>>;

/// [`QuickMap`]'s hasher: each word mixed in by a multiply, folded.
#[derive(Clone, Copy, Default)]
pub(crate) struct Quick(u64);

impl std::hash::Hasher for Quick {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for w in words {
            self.write_u64(u64::from_le_bytes(*w));
        }
        for b in rest {
            self.write_u64(u64::from(*b));
        }
    }

    fn write_u64(&mut self, i: u64) {
        let m = u128::from(self.0 ^ i) * 0x9e37_79b9_7f4a_7c15;
        self.0 = (m as u64) ^ ((m >> 64) as u64);
    }

    fn write_u8(&mut self, i: u8) {
        self.write_u64(u64::from(i));
    }

    fn write_u32(&mut self, i: u32) {
        self.write_u64(u64::from(i));
    }

    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64);
    }

    fn write_i64(&mut self, i: i64) {
        self.write_u64(i as u64);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

// Unit normals of exposed faces, in model space.
fn same_orientation(a: P3, b: P3) -> bool {
    dot(a, b) > 1.0 - 1e-9
}

/// The numbers a view's layer combination gives the planes it parts ([`Scene::display_planes`]): by the plane and the group of
/// what lies in it; the last given; and the scene's next plane when they were.
#[derive(Clone, Default)]
struct PlaneGroups {
    by: QuickMap<(u32, (Id, u32)), u32>,
    next: usize,
    from: usize,
}

/// Automatic junctions are confined to construction elements. A library
/// instance, a separate frame or an unconnected roof keeps its own perimeter.
pub(crate) fn construction(m: &Model, id: Id) -> bool {
    match m.elements.get(id) {
        Some(Element::Wall(w)) => w.join && w.panel_of.is_none(),
        Some(Element::Beam(b)) => b.join,
        Some(Element::Floor(_) | Element::Ceiling(_) | Element::Column(_) | Element::StructuralColumn(_)) => true,
        _ => false,
    }
}

/// A zero group is private even between elements on the same layer.
pub(crate) fn junction(look: &Look, owner: Id, automatic: bool) -> (Id, u32) {
    let group = look.intersection_groups.get(&owner).copied().unwrap_or(1);
    if automatic && group != 0 { (0, group) } else { (owner, 0) }
}

/// A plane's normal, its distance and its number.
type NumberedPlane = (P3, f64, usize);

/// What numbers a triangle's surface: the flat face of its element's mesh it belongs to, else the curved surface it is a
/// facet of, else its plane. Kept with a scene so the triangles an edit makes are numbered among those it keeps.
#[derive(Clone, Default)]
pub struct PlaneTable {
    /// Planes by their normal, in cells wider than the tolerance, and a millimetre's slab of distance: each plane's normal,
    /// distance and number.
    found: QuickMap<([i64; 4], Id, u32), Vec<NumberedPlane>>,
    curves: QuickMap<(Id, usize), usize>,
    /// The flat faces a mesh's triangles were grouped into, by the face [`Tri::face`] names.
    faces: QuickMap<(Id, u32), usize>,
    /// The next number to give.
    pub next: usize,
    /// The last few triangles of a curtain wall's part or a framing member, each with its plane's number: a prism's top and
    /// bottom come in turn, so a face's next triangle is two back.
    part: Vec<([P3; 3], usize)>,
}

impl PlaneTable {
    /// The number of `t`'s surface: a curtain wall part's own, else its face's, else its curve's, else that of a plane found before within the tolerance,
    /// else a new one.
    fn assign(&mut self, t: &Tri) -> usize {
        self.assign_face(t, false)
    }

    fn assign_face(&mut self, t: &Tri, automatic: bool) -> usize {
        self.assign_among(None, t, automatic)
    }

    /// A table that adds to `base` without changing it, for an edit's patch ([`patch`]): nothing of its own yet, numbering on
    /// from `base`'s next, and with `base`'s last few parts' triangles.
    fn over(base: &PlaneTable) -> PlaneTable {
        PlaneTable { next: base.next, part: base.part.clone(), ..PlaneTable::default() }
    }

    /// [`assign_face`](Self::assign_face), looking in `base` first where this table lies over it ([`over`](Self::over)): the
    /// number a copy of `base` gives, given before `t` what this table was, which holds only what those added.
    fn assign_among(&mut self, base: Option<&PlaneTable>, t: &Tri, automatic: bool) -> usize {
        // A curtain wall's pieces are each their own: the joint between two in one plane shows, as a mitre from a butt. So is
        // each framing member: a king and its jack, a stud on its plate, never run together. A curtain piece cut to its own face
        // (a shaped wall's, a turned pattern's) is a mesh, whose faces are its own already. A piece's triangles come together,
        // so a triangle goes with one of the few before it if it lies on it and shares an edge: a prism's top and bottom
        // triangles come in turn, and a top's next is two back.
        if (t.curtain_part().is_some() && t.face.is_none()) || crate::object::visibility::framing(t.vis) == Some(true) {
            let same = self.part.iter().rev().find(|(before, _)| {
                let n = cross(sub(before[1], before[0]), sub(before[2], before[0]));
                let shared = t.p.iter().filter(|p| before.contains(p)).count() >= 2;
                let length = dot(n, n).sqrt();
                // Facing the same way: a thin piece's top and bottom share no edge, but its sides' ends might.
                let m = cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0]));
                shared && length > 0.0 && dot(n, m) > 0.0 && t.p.iter().all(|p| (dot(n, sub(*p, before[0])) / length).abs() <= 1e-6)
            });
            let number = same.map_or_else(
                || {
                    self.next += 1;
                    self.next - 1
                },
                |(_, number)| *number,
            );
            if self.part.len() >= 4 {
                self.part.remove(0);
            }
            self.part.push((t.p, number));
            return number;
        }
        // A mesh's own face next: two faces in one plane are two.
        if let Some(f) = t.face.filter(|f| !automatic && *f != REVEAL_FACE && *f != lining::FACE) {
            if let Some(&number) = base.and_then(|b| b.faces.get(&(t.owner, f))) {
                return number;
            }
            let next = &mut self.next;
            return *self.faces.entry((t.owner, f)).or_insert_with(|| {
                *next += 1;
                *next - 1
            });
        }
        if let Some(c) = t.curve {
            if let Some(&number) = base.and_then(|b| b.curves.get(&c)) {
                return number;
            }
            let next = &mut self.next;
            return *self.curves.entry(c).or_insert_with(|| {
                *next += 1;
                *next - 1
            });
        }
        let n = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
        self.next += 1;
        let made = self.next - 1;
        // No area, no plane to share: its own.
        if dot(n, n) < 0.5 {
            return made;
        }
        let d = dot(n, t.p[0]);
        // A plane and its flip are one: each faces where its first ratio that isn't zero is positive.
        let (n, d) = if n.iter().find(|x| x.abs() > 1e-9).is_some_and(|x| *x < 0.0) { (mul(n, -1.0), -d) } else { (n, d) };
        // A match is looked for in the nearer neighbouring cell on each axis and the slabs either side, so the tolerance
        // holds across a cell's edge.
        let cell = n.map(|x| x * 1e4);
        let q = cell.map(|x| x.round() as i64);
        let near = |k: usize| [q[k], q[k] + if cell[k] < q[k] as f64 { -1 } else { 1 }];
        let owner = if automatic { 0 } else { t.owner };
        let slab = d.floor() as i64;
        for a in near(0) {
            for b in near(1) {
                for c in near(2) {
                    for s in slab - 1..=slab + 1 {
                        let key = ([a, b, c, s], owner, t.tex);
                        let mut held = base.and_then(|b| b.found.get(&key)).into_iter().chain(self.found.get(&key)).flatten();
                        let same = held.find(|(m, e, _)| {
                            // Test at the actual face. A minute tilt far from the
                            // origin can shift the intercept by several millimetres.
                            same_orientation(*m, n) && t.p.iter().all(|p| (dot(*m, *p) - e).abs() < FLUSH)
                        });
                        if let Some(&(_, _, id)) = same {
                            self.next -= 1;
                            return id;
                        }
                    }
                }
            }
        }
        self.found.entry(([q[0], q[1], q[2], slab], owner, t.tex)).or_default().push((n, d, made));
        made
    }
}

/// Each element's curved surfaces and flat faces numbered in the order its triangles meet them, so what names one depends
/// on the element alone, never on where its triangles are in the scene: `tris` is one element's.
fn local_surfaces(tris: &mut [Tri]) {
    let mut curves: HashMap<usize, usize> = HashMap::new();
    let mut faces: HashMap<usize, usize> = HashMap::new();
    for t in tris {
        if let Some((owner, k)) = t.curve {
            let n = curves.len();
            t.curve = Some((owner, *curves.entry(k).or_insert(n)));
        }
        if let Some(k) = t.face {
            let n = faces.len();
            t.face = u32::try_from(*faces.entry(k as usize).or_insert(n)).ok();
        }
    }
}

/// A layer's skin, or its element's where the layer has none.
fn over(layer: u32, outer: u32) -> u32 {
    if layer == 0 { outer } else { layer }
}

/// The model's solids split into their material layers, used by the layer oracle tests.
#[cfg(any(test, feature = "oracles"))]
pub fn shaded(m: &Model) -> Vec<Solid> {
    solids(m).into_iter().flat_map(|s| layered(m, s)).collect()
}

fn layered(m: &Model, s: Solid) -> Vec<Solid> {
    layered_with(m, s).into_iter().map(|(s, _)| s).collect()
}

/// [`layered`], each piece with the place of its layer among its type's, none where it has no layers. A wall's layer carries its
/// function in its visibility bits ([`crate::object::visibility::with_layer`]): a view hiding Walls > Finish leaves it out. A
/// framing member is no layer's: Walls > Framing shows and hides it.
pub fn layered_with(m: &Model, s: Solid) -> Vec<(Solid, Option<usize>)> {
    let Some(Element::Wall(w)) = m.elements.get(s.owner()) else { return layers_of(m, s) };
    let layers = m.type_layers("wall", &w.type_name);
    let member = crate::object::visibility::framing(s.vis()) == Some(true);
    let mut out = layers_of(m, s);
    for (solid, k) in out.iter_mut().filter(|_| !member) {
        if let (Some(l), Solid::Mesh { vis, .. } | Solid::Prism { vis, .. }) = (k.and_then(|k| layers.get(k)), solid) {
            *vis = crate::object::visibility::with_layer(*vis, l.function);
        }
    }
    out
}

fn layers_of(m: &Model, s: Solid) -> Vec<(Solid, Option<usize>)> {
    // The final boundary is already split by finish. Clipping each open
    // face group against the native layers can restore a removed surface.
    if m.solid_target(s.owner()) {
        let layer = s.layer();
        return vec![(s, layer)];
    }
    if let Some(k) = s.layer() {
        return vec![(s, Some(k))];
    }
    let layers = match m.elements.get(s.owner()) {
        // A wall drawn in its imported shape is in that shape's materials already.
        Some(e) if e.imported().is_some() && crate::imported::live(m, s.owner()).is_some() => &[],
        Some(Element::Wall(w)) if m.types.wall.get(&w.type_name).is_some_and(|ty| ty.wall_section.is_some()) => &[],
        Some(Element::Wall(w)) => m.type_layers("wall", &w.type_name),
        Some(Element::Floor(f)) => m.type_layers("floor", &f.type_name),
        Some(Element::Roof(r)) => m.type_layers("roof", &r.type_name),
        Some(Element::Ceiling(c)) => m.type_layers("ceiling", &c.type_name),
        _ => &[],
    };
    let total: f64 = layers.iter().map(|l| l.thickness).sum();
    if total <= 0.0 {
        return vec![(s, None)];
    }
    // At a return, a layer's exposed end and a painted face can cover the
    // same plane. Group them by the named surface, never just by RGB.
    let wall = m.wall(s.owner()).is_some();
    let surface = |l: &Layer| {
        if !wall {
            return skin(m, &l.material);
        }
        let name = m
            .materials
            .get(&l.material)
            .and_then(|v| v.building.as_ref())
            .map(|b| b.finish.as_str())
            .filter(|name| !name.is_empty() && m.materials.contains_key(*name));
        skin(m, name.unwrap_or(&l.material))
    };
    let colour = |l: &Layer, or: Rgb| m.materials.get(&l.material).map_or(or, |x| Rgb(x.color[0], x.color[1], x.color[2]));
    // A framing member is in its own material, in the structure layer it stands in.
    if crate::object::visibility::framing(s.vis()) == Some(true) {
        let layer = match m.elements.get(s.owner()) {
            Some(Element::Wall(w)) => crate::framing::structure(m, w).map(|(k, _)| k),
            Some(Element::Floor(f)) => crate::framing::floor::structure(m, f).map(|(k, _)| k),
            Some(Element::Roof(r)) => crate::framing::roof::structure(m, r).map(|(k, _)| k),
            _ => None,
        };
        return vec![(s, layer)];
    }
    match s {
        Solid::Slab { owner, color, tex, face, rise } => {
            let mut out = Vec::new();
            let mut above = 0.0;
            for (k, l) in layers.iter().enumerate() {
                let r = rise * l.thickness / total;
                if r > 1e-9 {
                    let lift = rise - above - r;
                    let face = face.iter().map(|p| [p[0], p[1], p[2] + lift]).collect();
                    let slab = Solid::Slab { owner, color: colour(l, color), tex: over(surface(l), tex), face, rise: r };
                    out.push((slab, Some(k)));
                }
                above += r;
            }
            out
        }
        // A shaped floor's or roof's over a level underside: from the top down, the layers above its variable one following
        // its top, those below it level over its underside, and the variable one between.
        Solid::Prism { owner, color, tex, ring, bottom, top, curve: None, part, vis } if let Some(v) = m.variable_under(owner) => {
            let depth = top.z - bottom.z;
            let b = crate::model::Variable::bounds(Some(v), layers, depth);
            // Where layer `k` starts, from the top down: over the variable layer, under the top; under it, over the bottom.
            let at = |k: usize| {
                let from_top = b.get(k).copied().unwrap_or(depth);
                if k <= v.index { Plane { z: top.z - from_top, ..top } } else { Plane { z: bottom.z + (depth - from_top), ..bottom } }
            };
            layers
                .iter()
                .enumerate()
                .filter(|(_, l)| l.thickness > 1e-9 || l.variable)
                .map(|(k, l)| {
                    let prism = Solid::Prism {
                        owner,
                        color: colour(l, color),
                        tex: over(surface(l), tex),
                        ring: ring.clone(),
                        bottom: at(k + 1),
                        top: at(k),
                        curve: None,
                        part,
                        vis,
                    };
                    (prism, Some(k))
                })
                .collect()
        }
        // A framed floor's piece, level, cut at its structure layer ([`framed_floor`]): each layer the part of it between the
        // heights that layer lies at.
        Solid::Prism { owner, color, tex, ring, bottom, top, curve: None, part, vis }
            if bottom.g == P2(0.0, 0.0)
                && top.g == P2(0.0, 0.0)
                && let Some(Element::Floor(f)) = m.elements.get(owner)
                && m.floor_framing(f).is_some() =>
        {
            let z = crate::framing::floor::heights(m, f);
            layers
                .iter()
                .enumerate()
                .filter_map(|(k, l)| {
                    let (lo, hi) = (z.get(k + 1)?.max(bottom.z), z.get(k)?.min(top.z));
                    (hi - lo > 1e-6).then(|| {
                        let (bottom, top) = (Plane::flat(lo), Plane::flat(hi));
                        let (color, tex) = (colour(l, color), over(surface(l), tex));
                        (Solid::Prism { owner, color, tex, ring: ring.clone(), bottom, top, curve: None, part, vis }, Some(k))
                    })
                })
                .collect()
        }
        // A framed roof's piece, cut at its structure layer parallel to its slope ([`framed_roof`]): each layer the part of it
        // between the planes that layer lies between, found from the slab piece of the roof it lies over.
        Solid::Prism { owner, color, tex, ring, bottom, top, curve: None, part, vis }
            if let Some(Element::Roof(r)) = m.elements.get(owner)
                && m.roof_framing(r).is_some()
                && let Some((under, rise)) = crate::framing::roof::under_at(m, r, geom::centroid(&ring), bottom.g) =>
        {
            let c = geom::centroid(&ring);
            let (b, t) = (bottom.at(c) - under.at(c), top.at(c) - under.at(c));
            let shares = crate::framing::roof::shares(m, r);
            layers
                .iter()
                .enumerate()
                .filter_map(|(k, l)| {
                    let (lo, hi) = (b.max(rise * shares.get(k + 1)?), t.min(rise * shares.get(k)?));
                    (hi - lo > 1e-6).then(|| {
                        let (bottom, top) = (Plane { z: under.z + lo, g: under.g }, Plane { z: under.z + hi, g: under.g });
                        let (color, tex) = (colour(l, color), over(surface(l), tex));
                        (Solid::Prism { owner, color, tex, ring: ring.clone(), bottom, top, curve: None, part, vis }, Some(k))
                    })
                })
                .collect()
        }
        // Separate eave bearings can put a slope's upper and lower ridges
        // at different stations. A single layer fills each resulting prism
        // exactly, including where an attached wall has trimmed it.
        Solid::Prism { owner, color, tex, ring, bottom, top, curve, part, vis }
            if let Some(Element::Roof(r)) = m.elements.get(owner)
                && !r.pivot_offsets.is_empty()
                && let [l] = layers =>
        {
            let (color, tex) = (colour(l, color), over(surface(l), tex));
            vec![(Solid::Prism { owner, color, tex, ring, bottom, top, curve, part, vis }, Some(0))]
        }
        // A wall's piece a door's or a window's voids cut, or a lofted wall's (slanted, or joined to a slanted one at an end):
        // each layer the part of it between two of the wall's boundaries, as a prism's are; a lofted wall's leaning with its
        // faces as it rises and run on past its ends, which move as it does ([`walls::slant::layer_slab`]). Should cutting
        // fail, the piece in one.
        Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis, part }
            if matches!(m.elements.get(owner), Some(Element::Wall(_))) =>
        {
            // The one layer of a wall is all of it.
            let mut thick = layers.iter().enumerate().filter(|(_, l)| l.thickness > 1e-9);
            if let (Some((k, l)), None) = (thick.next(), thick.next()) {
                let (color, tex) = (colour(l, color), over(surface(l), tex));
                let layer = Solid::Mesh { owner, color, tex, tris, caps: 0, round: false, shared: false, cut, vis, part };
                return vec![(if shared { shared_faces(m, layer) } else { layer }, Some(k))];
            }
            let lofted = walls::slant::lofted(m, owner, None);
            let lines = if lofted { Default::default() } else { walls::layer_lines_kept(m, owner) };
            let (lo, hi) = tri_box(&tris);
            let mut meter = crate::csg::Meter::default();
            let mut out = Vec::new();
            for (k, l) in layers.iter().enumerate().filter(|(_, l)| l.thickness > 1e-9) {
                let slab: Vec<[P3; 3]> = if lofted {
                    let Some(slab) = walls::slant::layer_slab(m, owner, k, [lo, hi]) else { continue };
                    slab
                } else {
                    let (Some(a), Some(b)) = (lines.get(k), lines.get(k + 1)) else { continue };
                    let ring: Vec<P2> = a.iter().chain(b.iter().rev()).copied().collect();
                    if ring.len() < 3 || geom::area(&ring).abs() < 1e-6 {
                        continue;
                    }
                    let mut slab = Vec::new();
                    Solid::Prism {
                        owner,
                        color,
                        tex,
                        ring,
                        bottom: Plane::flat(lo[2] - 1.0),
                        top: Plane::flat(hi[2] + 1.0),
                        curve: None,
                        part: 0,
                        vis: 0,
                    }
                    .tris(&mut slab);
                    slab.into_iter().map(|t| t.p).collect()
                };
                let inside = crate::csg::subtract(&tris, &slab, &mut meter).and_then(|outside| {
                    if outside.is_empty() { Ok(tris.clone()) } else { crate::csg::subtract(&tris, &outside, &mut meter) }
                });
                let Ok(inside) = inside else {
                    return vec![(Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis, part }, None)];
                };
                if !inside.is_empty() {
                    let (color, tex) = (colour(l, color), over(surface(l), tex));
                    let layer = Solid::Mesh { owner, color, tex, tris: inside, caps: 0, round: false, shared: false, cut, vis, part };
                    out.push((if shared { shared_faces(m, layer) } else { layer }, Some(k)));
                }
            }
            out
        }
        // A floor's, a ceiling's or a roof's piece the voids of what is on its faces cut: each layer the piece within that layer
        // of its uncut solids, in its material. Should cutting fail, the piece in one.
        Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis, part }
            if let Some(e @ (Element::Floor(_) | Element::Ceiling(_) | Element::Roof(_))) = m.elements.get(owner) =>
        {
            let (lo, hi) = tri_box(&tris);
            let mut meter = crate::csg::Meter::default();
            let mut out = Vec::new();
            for (layer, place) in slab_solids(m, owner, e, None).into_iter().flat_map(|whole| layers_of(m, whole)) {
                let mut made = Vec::new();
                layer.tris(&mut made);
                let Some(first) = made.first() else { continue };
                let (layer_color, layer_tex) = (first.color, first.tex);
                let slab: Vec<[P3; 3]> = made.into_iter().map(|t| t.p).collect();
                let (a, b) = tri_box(&slab);
                if !(0..3).all(|c| a[c] < hi[c] && lo[c] < b[c]) {
                    continue;
                }
                let inside = crate::csg::subtract(&tris, &slab, &mut meter).and_then(|outside| {
                    if outside.is_empty() { Ok(tris.clone()) } else { crate::csg::subtract(&tris, &outside, &mut meter) }
                });
                let Ok(inside) = inside else {
                    return vec![(Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis, part }, None)];
                };
                if !inside.is_empty() {
                    out.push((
                        Solid::Mesh {
                            owner,
                            color: layer_color,
                            tex: layer_tex,
                            tris: inside,
                            caps: 0,
                            round: false,
                            shared: false,
                            cut,
                            vis,
                            part,
                        },
                        place,
                    ));
                }
            }
            out
        }
        // Across the wall from its exterior face in, each layer between two of its boundaries; the
        // outermost and innermost reach whatever lies past them.
        Solid::Prism { owner, color, tex, ring, bottom, top, curve, part: tag, vis } => {
            let Some(w) = m.wall(owner) else {
                return vec![(Solid::Prism { owner, color, tex, ring, bottom, top, curve, part: tag, vis }, None)];
            };
            let (axis, b) = (w.axis(), walls::boundaries(m, w));
            let off = |q: P2| axis.project(q).1;
            let n = layers.len();
            layers
                .iter()
                .enumerate()
                .filter(|(_, l)| l.thickness > 1e-9)
                .filter_map(|(k, l)| {
                    let mut part = ring.clone();
                    if let Some(hi) = b.get(k).filter(|_| k > 0) {
                        part = geom::clip(&part, |q| hi - off(q));
                    }
                    if let Some(lo) = b.get(k + 1).filter(|_| k + 1 < n) {
                        part = geom::clip(&part, |q| off(q) - lo);
                    }
                    (part.len() >= 3 && geom::area(&part).abs() > 1e-6).then(|| {
                        let prism = Solid::Prism {
                            owner,
                            color: colour(l, color),
                            tex: over(surface(l), tex),
                            ring: part,
                            bottom,
                            top,
                            curve,
                            part: tag,
                            vis,
                        };
                        (prism, Some(k))
                    })
                })
                .collect()
        }
        other => vec![(other, None)],
    }
}

/// Paint laid on the faces of elements: each triangle on a painted face takes the material it's painted, its colour and its
/// texture, in place of what its type is made of.
fn painted(m: &Model, tris: &mut [Tri], faces: &[&'static str]) {
    let owners: BTreeSet<Id> = tris.iter().map(|t| t.owner).collect();
    let paints: HashMap<Id, &serde_json::Map<String, serde_json::Value>> =
        owners.into_iter().filter_map(|id| Some((id, m.elements.get(id)?.params()?.get(paint::KEY)?.as_object()?))).collect();
    if paints.is_empty() {
        return;
    }
    // skin numbers follow the catalogue's order. Resolve a paint once
    // instead of walking the catalogue for every triangle on the face.
    let mut resolved = HashMap::new();
    for (t, face) in tris.iter_mut().zip(faces) {
        let Some(name) = paints.get(&t.owner).and_then(|p| p.get(*face)).and_then(|v| v.as_str()) else { continue };
        if let Some((color, tex)) = *resolved.entry(name).or_insert_with(|| {
            let [r, g, b] = m.materials.get(name)?.color;
            Some((Rgb(r, g, b), skin(m, name)))
        }) {
            (t.color, t.tex) = (color, tex | (t.tex & PART));
        }
    }
}

/// About how much memory a triangle of the 3D view takes, all told, where it is its element's own: the scene's (its points,
/// plane, normals and face), the card's vertices and picking, and what making them holds a while. A copy of a shape takes
/// [`BYTES_PER_COPIED_TRIANGLE`]. Measured on the annotated towers of 10 and 100 storeys (1.5 and 14.5 GB at the peak, the
/// model apart) with each class's triangles as [`triangles_of`] counts them.
pub const BYTES_PER_TRIANGLE: u64 = 500;

/// About how much a triangle of a component or a run whose type has others takes: a scene holds each copy of a shape once,
/// and the card draws it from its shape.
pub const BYTES_PER_COPIED_TRIANGLE: u64 = 120;

/// About how many triangles an element of each kind makes: a component (an object's copy) 114 and a run 96 on the tower, a
/// wall 161 (a framed one its members' too), the rest a dozen.
fn triangles_of(m: &Model, e: &Element) -> u64 {
    match e {
        Element::Component(_) => 120,
        // A framed wall's members are boxes of 12 triangles each, about 30 of them on a 4 m wall with a window.
        Element::Wall(w) if m.wall_framing(w).is_some() => 160 + 30 * 12,
        Element::Wall(_) => 160,
        e if e.run().is_some() => 100,
        Element::Rebar(_) => 100,
        _ => 12,
    }
}

/// About how many bytes a 3D view of the whole of `m` takes ([`BYTES_PER_TRIANGLE`]; a component or a run whose type others
/// have too [`BYTES_PER_COPIED_TRIANGLE`], as copies of one shape are held once). A 3D view always holds every element: this
/// is what it tells the user it needs, never a reason to leave any out.
pub fn estimate(m: &Model) -> u64 {
    // What a component or a run is a copy of, as near as its element says.
    fn kind(e: &Element) -> Option<(&str, &str)> {
        match e {
            Element::Component(c) => Some((c.object.as_str(), c.type_name.as_str())),
            e => e.run().map(|r| ("", r.type_name.as_str())),
        }
    }
    let mut kinds: HashMap<(&str, &str), u32> = HashMap::new();
    for e in m.elements.values() {
        if let Some(k) = kind(e) {
            *kinds.entry(k).or_default() += 1;
        }
    }
    m.elements
        .values()
        .map(|e| {
            let copied = kind(e).and_then(|k| kinds.get(&k)).is_some_and(|n| *n > 1);
            triangles_of(m, e).saturating_mul(if copied { BYTES_PER_COPIED_TRIANGLE } else { BYTES_PER_TRIANGLE })
        })
        .fold(0u64, u64::saturating_add)
}

/// The names a triangle's face has, as paint names them; a scene holds each triangle's as its place here.
const FACE_NAMES: [&str; 6] = ["", "exterior", "interior", "top", "bottom", "all"];

/// Each triangle's face, as paint names them (`exterior`, `interior`, `top`, `bottom`, `all`, or none), a byte each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Faces(Vec<u8>);

impl Faces {
    /// Triangle `i`'s face, `""` where it has none.
    pub fn get(&self, i: usize) -> Option<&'static str> {
        self.0.get(i).map(|k| FACE_NAMES.get(usize::from(*k)).copied().unwrap_or(""))
    }

    /// Triangle `i`'s face as it is held: its place in [`FACE_NAMES`].
    fn code(&self, i: usize) -> u8 {
        self.0.get(i).copied().unwrap_or(0)
    }

    /// The faces of `range`, as they are held.
    fn codes(&self, range: std::ops::Range<usize>) -> Option<&[u8]> {
        self.0.get(range)
    }

    fn extend_codes(&mut self, codes: &[u8]) {
        self.0.extend_from_slice(codes);
    }
}

impl Extend<&'static str> for Faces {
    fn extend<I: IntoIterator<Item = &'static str>>(&mut self, names: I) {
        self.0.extend(names.into_iter().map(|f| FACE_NAMES.iter().position(|n| *n == f).and_then(|k| u8::try_from(k).ok()).unwrap_or(0)));
    }
}

impl FromIterator<&'static str> for Faces {
    fn from_iter<I: IntoIterator<Item = &'static str>>(names: I) -> Faces {
        let mut out = Faces::default();
        out.extend(names);
        out
    }
}

/// A plane's number, as a triangle holds it.
fn plane_number(k: usize) -> u32 {
    u32::try_from(k).unwrap_or(u32::MAX)
}

/// A scene being made, an element at a time ([`Scene::new_among_cancellable`]).
struct Making {
    tris: tris::Tris,
    planes: Vec<u32>,
    smooth: Vec<Option<Arc<[P3; 3]>>>,
    faces: Faces,
    shared: tris::Shared,
    placements: Vec<(usize, crate::component_geometry::ComponentInstance)>,
    spans: Vec<Span>,
    skins: Vec<Option<Sampler>>,
    table: PlaneTable,
    keys: HashMap<ShapeKey, usize>,
    shapes: Vec<Vec<[P3; 3]>>,
}

impl Making {
    fn empty(m: &Model) -> Self {
        Self {
            tris: Default::default(),
            planes: Vec::new(),
            smooth: Vec::new(),
            faces: Faces::default(),
            shared: Default::default(),
            placements: Vec::new(),
            spans: Vec::new(),
            skins: vec![None; m.materials.len() + 1],
            table: PlaneTable::default(),
            keys: HashMap::new(),
            shapes: Vec::new(),
        }
    }
    /// Its lists held at their lengths, the scene made: grown an element at a time, a list keeps up to as much again spare.
    fn shrink_to_fit(&mut self) {
        self.tris.shrink_to_fit();
        self.planes.shrink_to_fit();
        self.smooth.shrink_to_fit();
        self.faces.0.shrink_to_fit();
        self.placements.shrink_to_fit();
        self.spans.shrink_to_fit();
    }

    /// An element's triangles made [`ready`], put after those put before: their textures found, their planes numbered and
    /// their corner normals shared as the whole scene's are, and each copy of a shape among them held once. What it does
    /// depends on what was put before, so elements are put one at a time, in their order.
    fn one(&mut self, m: &Model, ready: Ready) {
        let Ready { id, tris: own, faces, normals, bounds, textures } = ready;
        skins_of(m, &mut self.skins, &textures);
        tris::room_for(&mut self.planes, own.len());
        tris::room_for(&mut self.smooth, own.len());
        tris::room_for(&mut self.faces.0, own.len());
        let automatic = construction(m, id);
        self.planes.extend(own.iter().map(|t| plane_number(self.table.assign_face(t, automatic))));
        let shared = &mut self.shared;
        self.smooth.extend(normals.into_iter().map(|n| shared.normal_values(n)));
        self.faces.extend_codes(&faces);
        let start = self.tris.len();
        let copies = m.elements.get(id).map(|e| update::copies_in(m, id, e, &own, &mut self.keys, &mut self.shapes)).unwrap_or_default();
        let len = own.len();
        self.tris.extend_from(&tris::Tris::compact(own, &copies, &self.shapes, &mut self.shared), 0..len);
        self.placements.extend(copies.into_iter().map(|(first, copy)| (start + first, copy)));
        self.spans.push(Span { id, at: start..start + len, bounds });
    }
}

/// An element's triangles as far as they are its own business, made on any thread: their surfaces numbered in the element,
/// their faces named and painted, their corner normals found and the box round them.
struct Ready {
    id: Id,
    tris: Vec<Tri>,
    /// Each triangle's face, as [`Faces`] holds it.
    faces: Vec<u8>,
    normals: Vec<Option<[P3; 3]>>,
    bounds: [P3; 2],
    textures: BTreeSet<u32>,
}

/// Element `id`'s triangles as every picture draws them, a section's of what can show as the whole scene's: a slab's without
/// the faces its pieces meet at, each with its own numbers of its curved surfaces and flat faces.
fn outer_surfaces(m: &Model, id: Id, own: &mut Vec<Tri>) {
    if matches!(m.elements.get(id), Some(Element::Floor(_))) {
        exterior_slab_faces(own);
    }
    local_surfaces(own);
}

/// A through opening leaves the wall as the owner of its material and
/// visibility. A curved soffit also names the insert that cut it, so even an
/// empty doorway (no object solids) can be selected on that surface.
fn surface_owner(t: &Tri, look: &Look) -> Id {
    match t.curve {
        Some((insert, _)) if insert != t.owner && look.shows(insert) => insert,
        _ => t.owner,
    }
}

/// Allocated after local face numbering. Each plane of a finished reveal
/// has its own geometric plane number, independent of the cutter's faces.
const REVEAL_FACE: u32 = u32::MAX;

fn opening_returns(m: &Model, id: Id, tris: &mut [Tri], faces: &[&str]) {
    let Some(w) = m.wall(id) else { return };
    let host = m.guid(id);
    let axis = w.axis();
    let finish = m.elements.get(id).and_then(|e| e.params()).and_then(|p| p.get(paint::KEY)).and_then(|p| {
        let name = p.get("interior")?.as_str()?;
        if p.get("exterior")?.as_str()? != name {
            return None;
        }
        let [r, g, b] = m.materials.get(name)?.color;
        Some((Rgb(r, g, b), skin(m, name)))
    });
    let mut openings = Vec::new();
    for insert in m.lookup().referrers(&host) {
        let Some(e @ (Element::Window(o) | Element::Door(o))) = m.elements.get(insert) else { continue };
        if o.host != host {
            continue;
        }
        let Some(mut h) = walls::hole(m, w, e, o) else { continue };
        openings.push((insert, h));
        let middle = (h.bottom + h.top) * 0.5;
        if matches!(e, Element::Window(_)) && finish.is_some() {
            // A stepped or splayed reveal can be wider than the frame on both sides.
            for [x, y, z] in m.opening_voids(e).into_iter().flatten().flatten() {
                let s = axis.project(P2(x, y)).0;
                h.s0 = h.s0.min(s);
                h.s1 = h.s1.max(s);
                h.bottom = h.bottom.min(z);
                h.top = h.top.max(z);
            }
        }
        let r = (h.s1 - h.s0) * 0.5;
        let centre = h.s0 + r;
        let spring = h.top - r;
        for (t, face) in tris.iter_mut().zip(faces) {
            if !face.is_empty() || t.owner != id {
                continue;
            }
            let points = t.p.map(|[x, y, z]| (axis.project(P2(x, y)).0, z));
            if !points.iter().all(|&(s, z)| s >= h.s0 - TOL && s <= h.s1 + TOL && z >= h.bottom - TOL && z <= h.top + TOL) {
                continue;
            }
            // Only the inside of the opening inherits a continuous finish.
            // Exclude the end, top and base of the wall itself.
            let normal = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
            let along = axis.tangent(centre);
            let facing = normal[0] * along.0 + normal[1] * along.1;
            let (s, z) = points[0];
            if facing * (centre - s) + normal[2] * (middle - z) <= 0. {
                continue;
            }
            if let Some((color, tex)) = finish {
                (t.color, t.tex) = (color, tex | (t.tex & PART));
                if matches!(e, Element::Window(_)) {
                    // A cutter can leave several mesh face numbers on a
                    // single painted reveal. Group by its geometric plane.
                    t.face = Some(REVEAL_FACE);
                    t.curve = None;
                }
            }
            // Boolean cuts can split a chord into many slivers. Join those
            // facets across T-junctions only on the semicircle, leaving flat
            // jambs, the spring line and corners of rectangular holes intact.
            if r > TOL
                && spring >= h.bottom - TOL
                && normal[2] < -1e-4
                && points.iter().all(|&(s, z)| z >= spring - TOL && ((s - centre).hypot(z - spring) - r).abs() <= (0.002 * r).max(TOL))
            {
                t.curve = Some((insert, 0));
                t.face = None;
            }
        }
    }
    lining::mark(m, id, w, &openings, tris, faces);
}

/// Apply the same topology and paint operations to complete and incremental scenes.
/// Neighbours must only be invalidated if these final triangles differ.
fn prepare_triangles(m: &Model, rules: &HashMap<Id, Rule>, id: Id, own: &mut Vec<Tri>) -> Vec<&'static str> {
    outer_surfaces(m, id, own);
    let faces: Vec<&'static str> = own.iter().map(|t| rules.get(&t.owner).map_or("", |r| r.face(&t.p))).collect();
    painted(m, own, &faces);
    opening_returns(m, id, own, &faces);
    faces
}

/// [`Ready`] of an element's triangles `own`, whose owner is `id`.
fn ready(m: &Model, rules: &HashMap<Id, Rule>, id: Id, mut own: Vec<Tri>) -> Ready {
    let faces = prepare_triangles(m, rules, id, &mut own);
    let normals = corner_normal_values(&own);
    let bounds = bounds(own.iter().flat_map(|t| t.p)).unwrap_or_default();
    let textures = textures(&own);
    Ready { id, tris: own, faces: Faces::from_iter(faces).0, normals, bounds, textures }
}

/// The elements of `solids`, each [`ready`], in their order: one element's triangles are those of its solids that come one
/// after another, and an element whose solids come in two runs is put twice, as it always was.
fn ready_all(m: &Model, solids: Vec<Solid>) -> Vec<Ready> {
    let rules = rules_of(m, solids.iter().map(Solid::owner));
    let mut out = Vec::new();
    let mut element: Vec<Tri> = Vec::new();
    let put = |tris: Vec<Tri>, out: &mut Vec<Ready>| {
        let mut tris = tris;
        while !tris.is_empty() {
            let owner = tris.first().map_or(0, |t| t.owner);
            let n = tris.iter().take_while(|t| t.owner == owner).count();
            let rest = tris.split_off(n);
            out.push(ready(m, &rules, owner, tris));
            tris = rest;
        }
    };
    for solid in solids.into_iter().flat_map(|s| layered(m, s)) {
        if element.first().is_some_and(|t| t.owner != solid.owner()) {
            put(std::mem::take(&mut element), &mut out);
        }
        solid.tris(&mut element);
    }
    put(element, &mut out);
    out
}

/// `solids` in runs of about `n` elements each, cut only where one element's solids end and another's begin.
fn by_elements(solids: Vec<Solid>, n: usize) -> Vec<Vec<Solid>> {
    let (mut out, mut run, mut owners) = (Vec::new(), Vec::new(), 0);
    for s in solids {
        if run.last().is_some_and(|l: &Solid| l.owner() != s.owner()) {
            owners += 1;
            if owners >= n {
                out.push(std::mem::take(&mut run));
                owners = 0;
            }
        }
        run.push(s);
    }
    if !run.is_empty() {
        out.push(run);
    }
    out
}

/// The model as triangles, each with its plane, and its corner normals where it's a curve's: what
/// every picture of it is drawn from.
pub struct Scene {
    joins: u32,
    model_options_id: Option<crate::ids::Guid>,
    options: Option<crate::model_options::Revision>,
    story_mask: std::sync::Mutex<Option<Arc<crate::graphics::StoryMask>>>,
    pub tris: tris::Tris,
    pub planes: Vec<u32>,
    pub smooth: Vec<Option<Arc<[P3; 3]>>>,
    pub faces: Arc<Faces>,
    /// What equal copies and curves share, held once, so an edit's are shared with the rest.
    shared: tris::Shared,
    /// Each texture the scene uses, by id. A textured triangle lies across its plane as [`basis`] says.
    pub skins: Vec<Option<Sampler>>,
    responses: Vec<Option<Response>>,
    /// Each element's pattern frame — where its top's model pattern starts and how far it is turned, degrees
    /// counter-clockwise — so the texture a ground shows in 3D turns with the pattern a plan draws.
    pub frames: BTreeMap<Id, [f64; 3]>,
    /// Only ranges that override the normal world-space texture projection.
    mappings: mapping::Maps,
    /// The edges a wireframe draws, found when one is first asked for.
    edges: OnceLock<Vec<(usize, [P3; 2])>>,
    /// Its triangles in a hierarchy of boxes, in runs, made when a pick first asks ([`screen`]): what is near a pixel.
    near: OnceLock<screen::Near>,
    /// The masses, which a section's picture leaves out: it outlines where its line cuts them.
    pub masses: BTreeSet<Id>,
    /// Each level's plane: its name, and the corners of its extent at its elevation.
    pub levels: Vec<(Id, String, [P3; 4])>,
    /// Each scope box's twelve edges, drawn as lines over the picture as a level's are ([`box_marks`]).
    pub boxes: Vec<(Id, Vec<[P3; 2]>)>,
    /// The scans point clouds place, drawn as dots over the surfaces.
    pub scans: Vec<Scan>,
    /// The components whose triangles are a shape of [`Scene::shapes`] placed, exactly: where in `tris` the copy starts, and
    /// how it is placed. A card draws each shape once and places it for each copy.
    pub placements: Vec<(usize, crate::component_geometry::ComponentInstance)>,
    /// Each component shape's triangles in its object's own axes, in the order a copy's are in `tris`.
    pub shapes: Vec<Vec<[P3; 3]>>,
    /// What each shape is the shape of, so a copy an edit makes finds its own.
    pub shape_keys: HashMap<ShapeKey, usize>,
    /// Each element's run of triangles and the box round them, in the elements' order: what an edit replaces.
    pub spans: Vec<Span>,
    /// What numbered the planes, so an edit numbers its triangles' among them.
    pub table: PlaneTable,
    /// The scene this one is an edit's patch over ([`patch`]): the model is that one without what is gone, and this one.
    pub under: Option<Under>,
}

/// An element's triangles in a scene: where they are in its `tris`, and the box round them.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub id: Id,
    pub at: std::ops::Range<usize>,
    bounds: [P3; 2],
}

impl Span {
    /// A quick rejection before testing the triangles against a section box.
    pub fn bounds_overlap(&self, (lo, hi): (P3, P3)) -> bool {
        (0..3).all(|k| self.bounds[0][k] <= hi[k] && self.bounds[1][k] >= lo[k])
    }
}

/// What a shape of a scene is the shape of: an object's variant, mirrored or not, with the values its object evaluates; or the
/// tube the round runs of a material are.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShapeKey {
    Object(crate::component_geometry::Key),
    Tube(String),
    /// A curtain wall's box part: its material, and its size to the last bit.
    Part(String, [u64; 3]),
}

/// Each element's run of `tris`, in their order: an element's triangles are made together.
fn spans_of(tris: impl IntoIterator<Item = Tri>) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    // The span being found: its first triangle's place, owner and the box so far.
    let mut open: Option<(usize, Id, [P3; 2])> = None;
    let mut i = 0;
    for t in tris {
        match &mut open {
            Some((_, owner, b)) if *owner == t.owner => {
                for q in t.p {
                    *b = [std::array::from_fn(|k| b[0][k].min(q[k])), std::array::from_fn(|k| b[1][k].max(q[k]))];
                }
            }
            _ => {
                if let Some((at, id, bounds)) = open.take() {
                    out.push(Span { id, at: at..i, bounds });
                }
                open = Some((i, t.owner, bounds(t.p.into_iter()).unwrap_or_default()));
            }
        }
        i += 1;
    }
    if let Some((at, id, bounds)) = open {
        out.push(Span { id, at: at..i, bounds });
    }
    out
}

/// A triangle of the scene as a file takes it ([`Scene::facets`]).
pub struct Facet {
    pub owner: Id,
    pub corners: [P3; 3],
    /// Unit, at the corners: the curve's where the triangle is on a curved surface, else its own, turned out as its corners wind.
    /// All zero for a triangle with no area.
    pub normals: [P3; 3],
    /// As the view shades it.
    pub color: Rgb,
    /// How see-through, percent: as much as its material, or the view makes it.
    pub clearness: u8,
}

/// A scan as a point cloud places it: its points and colours (shared with the model's), and where they go.
#[derive(Clone)]
pub struct Scan {
    owner: Id,
    points: Arc<Vec<[f32; 3]>>,
    colours: Option<Arc<Vec<[u8; 3]>>>,
    /// Each point's intensity, 0 to 255, if its file had one.
    intensity: Option<Arc<Vec<u8>>>,
    /// Its middle in the model, and the cosine and sine of its turn.
    at: P3,
    turn: (f64, f64),
    /// The corners of the box round its points in the model, for fitting the view to it.
    pub corners: [P3; 8],
    /// Its intensities' ranks ([`crate::cloud::Cloud::intensity_levels`]).
    stretch: Arc<[u8; 256]>,
    /// How much of what lies behind it its own transparency lets show, percent.
    clearness: u8,
    /// How far under the model's heights its placed points are: a card's section turns the scene about a point at a height.
    sunk: f64,
}

impl Scan {
    fn place(&self, p: [f32; 3]) -> P3 {
        let (x, y, (cos, sin)) = (f64::from(p[0]), f64::from(p[1]), self.turn);
        [self.at[0] + x * cos - y * sin, self.at[1] + x * sin + y * cos, self.at[2] + f64::from(p[2])]
    }
}

impl Scan {
    /// How much of what lies behind it shows through its points, percent: its own transparency, or the view's for it, the more.
    pub(crate) fn alpha(&self, plain: bool, look: &Look) -> u8 {
        let view = if plain { 0 } else { look.transparency(self.owner) };
        self.clearness.max(view).min(100)
    }

    /// How `look` colours this scan's points, worked out once for a picture.
    fn paint<'a>(&'a self, plain: bool, look: &'a Look) -> Paint<'a> {
        let colour = if plain { crate::graphics::ScanColour::default() } else { look.scan_colour(self.owner) };
        let (foot, head) = self.corners.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), c| (lo.min(c[2]), hi.max(c[2])));
        let low = colour.low.map_or(foot, |z| z - self.sunk);
        let high = colour.high.map_or(head, |z| z - self.sunk);
        Paint { scan: self, by: colour.by, low, high, plain, look }
    }
}

/// How a view colours one scan's points ([`crate::graphics::ScanColour`]): what it colours them by, the heights its ramp runs
/// between, and the view's own colour over them.
pub(crate) struct Paint<'a> {
    scan: &'a Scan,
    by: crate::graphics::ScanBy,
    low: f64,
    high: f64,
    plain: bool,
    look: &'a Look,
}

impl Paint<'_> {
    /// Point `i`'s colour, placed at `at`: by its height, its intensity or its own (the grey of one with none); the view's,
    /// unless it gives none.
    fn colour(&self, i: usize, at: P3) -> Rgb {
        use crate::graphics::ScanBy;
        let grey = Rgb(crate::cloud::GREY, crate::cloud::GREY, crate::cloud::GREY);
        let own = || self.scan.colours.as_ref().and_then(|c| c.get(i)).map_or(grey, |c| Rgb(c[0], c[1], c[2]));
        let base = match self.by {
            ScanBy::Elevation if self.high > self.low => crate::graphics::ramp((at[2] - self.low) / (self.high - self.low)),
            ScanBy::Elevation => crate::graphics::ramp(0.5),
            ScanBy::Intensity => self
                .scan
                .intensity
                .as_ref()
                .and_then(|l| l.get(i))
                .map_or_else(own, |&v| crate::graphics::intensity_colour(v, &self.scan.stretch)),
            ScanBy::Normal => own(),
        };
        if self.plain { base } else { self.look.surface(self.scan.owner, base) }
    }
}

/// The first pixel of the dot a point seen at `(x, y, z)` draws, [`DOT`] pixels each way from it, in a picture of `(w, h)`; none
/// where none of it is in the picture.
fn dot_at((x, y, z): (f64, f64, f64), (w, h): (usize, usize)) -> Option<(i64, i64)> {
    let half = DOT as f64 / 2.0;
    let (x0, y0) = ((x - half).round(), (y - half).round());
    (x0 > -(DOT as f64) && y0 > -(DOT as f64) && x0 < w as f64 && y0 < h as f64 && z.is_finite()).then_some((x0 as i64, y0 as i64))
}

/// Whether all that changed from `before` to `after` is the section box of the default 3D view: then its scene and its mesh are
/// as they were, a box being asked of them when they are drawn and picked.
pub fn differs_only_in_section_box(before: &Model, after: &Model) -> bool {
    let crate::ids::Changed::Ids(changed) = after.changed_since(before) else { return false };
    let views = [before.default_3d(), after.default_3d()];
    changed.iter().all(|id| views.contains(&Some(*id)))
        && Look::of_3d(before).with_section_box(None) == Look::of_3d(after).with_section_box(None)
}

/// Whether the 3D view draws `after` from the scene and the mesh it made of `before`: what changed is only what neither reads
/// (3D views and the dimensions in them: a camera view's eye and target written back as the hand lets it be, a camera view
/// made, a 3D dimension placed), and the default 3D view looks as it did but for its section box, which a picture asks of
/// them as it is drawn.
pub fn scene_kept(before: &Model, after: &Model) -> bool {
    scene_kept_in(before, after, None)
}

/// [`scene_kept`] for the 3D view `view` (a camera view, or the default one when none): what changed is only what neither its
/// scene nor its mesh reads, and that view looks as it did but for its section box.
pub fn scene_kept_in(before: &Model, after: &Model, view: Option<Id>) -> bool {
    let crate::ids::Changed::Ids(changed) = after.changed_since(before) else { return false };
    let unseen = |m: &Model, id: Id| m.elements.get(id).is_none_or(|e| matches!(e, Element::View3D(_) | Element::Dimension3D(_)));
    changed.iter().all(|id| unseen(before, *id) && unseen(after, *id))
        && Look::of_3d_view(before, view).with_section_box(None) == Look::of_3d_view(after, view).with_section_box(None)
}

/// A point's nearness as a number whose order is the nearness's, the nearest the least.
fn near_key(z: f32) -> u32 {
    let b = z.to_bits();
    let ordered = if b >> 31 == 1 { !b } else { b | 0x8000_0000 };
    !ordered
}

/// The nearness a [`near_key`] was made of.
fn from_near_key(k: u32) -> f32 {
    let ordered = !k;
    f32::from_bits(if ordered >> 31 == 1 { ordered & 0x7FFF_FFFF } else { !ordered })
}

/// What [`raster_points`] kept at a pixel: the point's nearness, colour and scan's slot; none where no point was.
fn unkey(key: u64) -> Option<(f32, Rgb, usize)> {
    (key != u64::MAX).then(|| {
        let c = (key >> 8) as u32;
        (from_near_key((key >> 32) as u32), Rgb((c >> 16) as u8, (c >> 8) as u8, c as u8), (key & 0xFF) as usize)
    })
}

/// The points of `scans` (each with its slot among the scene's scans and its step) a picture of `(w, h)` from `cam` keeps, as
/// one number at each pixel: the nearest point's nearness, colour and slot ([`unkey`]), drawn side by side on the render pool
/// with an atomic least. Scans past the 256th slot are drawn by the last one's. A cancelled picture's is left as it got.
fn raster_points(
    scans: &[(usize, &Scan, usize)],
    (cam, clip, cut): (&Camera, Option<&Clip>, Option<&Boxed>),
    (w, h): (usize, usize),
    (plain, look): (bool, &Look),
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Vec<u64> {
    use rayon::prelude::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    const CHUNK: usize = 1 << 15;
    let pixels: Vec<AtomicU64> = (0..w * h).map(|_| AtomicU64::new(u64::MAX)).collect();
    let k = cam.projector();
    let jobs: Vec<(usize, &Scan, usize, usize)> = scans
        .iter()
        .flat_map(|&(n, scan, step)| (0..scan.points.len()).step_by(CHUNK * step.max(1)).map(move |from| (n, scan, step.max(1), from)))
        .collect();
    let draw = |&(n, scan, step, from): &(usize, &Scan, usize, usize)| {
        if cancelled() {
            return;
        }
        let paint = scan.paint(plain, look);
        let slot = n.min(255) as u64;
        for i in (from..(from + CHUNK * step).min(scan.points.len())).step_by(step) {
            let Some(p) = scan.points.get(i) else { break };
            let at = scan.place(*p);
            if cut.is_some_and(|b| !b.holds(at)) {
                continue;
            }
            let (x, y, z) = k.at(at);
            if clip.is_some_and(|c| z > c.near || c.far.is_some_and(|f| z < c.near - f) || x < c.x.0 || x > c.x.1 || y < c.y.0 || y > c.y.1)
            {
                continue;
            }
            let Some((x0, y0)) = dot_at((x, y, z), (w, h)) else { continue };
            let Rgb(r, g, b) = paint.colour(i, at);
            let key = u64::from(near_key(z as f32)) << 32 | u64::from(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)) << 8 | slot;
            for py in y0.max(0)..(y0 + DOT as i64).min(h as i64) {
                for px in x0.max(0)..(x0 + DOT as i64).min(w as i64) {
                    if let Some(cell) = pixels.get(py as usize * w + px as usize) {
                        cell.fetch_min(key, Ordering::Relaxed);
                    }
                }
            }
        }
    };
    match (w * h >= POOL_PIXELS).then(render_pool).flatten() {
        Some(pool) => pool.install(|| jobs.par_iter().for_each(draw)),
        None => jobs.iter().for_each(draw),
    }
    pixels.into_iter().map(AtomicU64::into_inner).collect()
}

/// How much eye-dome lighting darkens: Potree's 300 at a strength of 1.
const DOME: f64 = 300.0;

/// How lit each pixel of a picture whose depths are `depth` is by eye-dome lighting, 0 to 1: of its four neighbours two pixels
/// off, how far (in the log of the distance from the eye) it lies behind those nearer, averaged, and shaded by `exp(-DOME x)`.
/// A depth is nearness as a picture keeps it: `d² / a - d` in perspective, with the eye `eye` from the target, else mm toward
/// the camera, where the distance is taken from an eye `span` mm before the nearest thing in the picture (ten widths of the
/// view, so a surface's slope across it isn't a step). A pixel with nothing at it, or whose neighbours all lie behind it, is
/// lit whole.
pub fn eye_dome(depth: &[f32], (w, h): (usize, usize), eye: Option<f64>, span: f64) -> Vec<f32> {
    let near = depth.iter().copied().filter(|z| z.is_finite()).fold(f32::NEG_INFINITY, f32::max);
    // The distance from the eye, mm, which the log is taken of.
    let far = |z: f32| -> Option<f64> {
        if !z.is_finite() {
            return None;
        }
        let z = f64::from(z);
        let a = match eye {
            Some(e) if z + e > 0.0 => e * e / (z + e),
            Some(_) => return None,
            None => f64::from(near) - z + span.max(1.0),
        };
        (a > 0.0).then(|| a.ln())
    };
    let logs: Vec<Option<f64>> = depth.iter().map(|&z| far(z)).collect();
    let mut out = vec![1.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let k = y * w + x;
            let Some(Some(me)) = logs.get(k) else { continue };
            let (mut sum, mut n) = (0.0, 0);
            for (dx, dy) in [(2_i64, 0_i64), (-2, 0), (0, 2), (0, -2)] {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                    continue;
                }
                n += 1;
                if let Some(Some(them)) = logs.get(ny as usize * w + nx as usize) {
                    sum += (me - them).max(0.0);
                }
            }
            if n > 0 {
                out[k] = (-(sum / f64::from(n)) * DOME).exp() as f32;
            }
        }
    }
    out
}

/// The most points a picture draws, as Revit's density does: past it, every so many of each scan's.
pub const DRAWN: usize = 2_000_000;

/// How wide a point is drawn, px.
pub(crate) const DOT: usize = 2;

/// Which of `total` points a picture draws: every one of so many.
pub(crate) fn every(total: usize) -> usize {
    total.div_ceil(DRAWN).max(1)
}

/// The normal's height over a face that a paving's pattern is projected in plan over: more up than this, the pattern
/// lies in plan and runs over the whole graded surface, cut only where the ground folds steeply under it.
pub const PAVED: f64 = 0.5;

/// Each element's pattern frame: where its top's model pattern starts in plan, and how far it is turned, degrees
/// counter-clockwise — the frame `fill_pattern` draws it in, so a ground's texture turns with it.
fn pattern_frames(m: &Model) -> BTreeMap<Id, [f64; 3]> {
    let frame = |origin: P2, angle: f64| [origin.0, origin.1, angle];
    m.elements
        .iter()
        .filter_map(|(id, e)| match e {
            Element::Floor(f) => Some((*id, frame(f.pattern_origin, f.pattern_angle))),
            Element::Toposolid(t) => Some((*id, frame(t.pattern_origin, t.pattern_angle))),
            _ => None,
        })
        .collect()
}

/// Two unit vectors across a triangle's plane, the way a texture's across and up lie on it, and the triangle's normal. A
/// face that lies flat, or gently enough (a ground's), takes the plan's own: east and north, so one paving runs unbroken
/// across a fold, as the pattern a plan draws does. Any steeper face, a wall's or a pitch past [`PAVED`], has across level
/// (to the right of someone looking at it) and up going up it.
fn basis(t: &Tri, turn: f64) -> [P3; 3] {
    let n = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
    if n[2] > PAVED {
        // The plan's axes, turned by the element's pattern angle: degrees counter-clockwise, as `fill_pattern` draws it.
        let (s, c) = turn.to_radians().sin_cos();
        return [[c, s, 0.0], [-s, c, 0.0], n];
    }
    let level = cross([0.0, 0.0, 1.0], n);
    let across = if dot(level, level) < 1e-4 { [1.0, 0.0, 0.0] } else { unit(level) };
    [across, unit(cross(n, across)), n]
}

/// Whether `p` is inside `look`'s section box, or there is none.
fn kept(look: &Look, p: P3) -> bool {
    look.section_box().is_none_or(|(lo, hi)| (0..3).all(|k| p[k] >= lo[k] - TOL && p[k] <= hi[k] + TOL))
}

/// A face of the model under a pixel ([`Scene::face_at`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub at: P3,
    pub normal: P3,
    pub owner: Id,
    pub tris: Vec<[P3; 3]>,
}

/// Where a level's name goes in a 3D view: a vertical plane, unseen, past the right end of its
/// plane's far edges and in line with the one that ends there, lettered with the name. It is where an
/// elevation marker (an annotation object, later) will stand.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelHead {
    pub level: Id,
    pub name: String,
    /// Along its foot, then up its far side: on the level's elevation, and its lettering's height above.
    pub corners: [P3; 4],
}

/// How tall a level's name is lettered in 3D, px; and the room round it.
const HEAD_TEXT: f32 = 11.0;

const HEAD_PAD: f32 = 3.0;

/// The rows of pixels a job of the software picture draws.
const RASTER_ROWS: usize = 32;

/// A triangle as the software picture projects it.
struct Projected {
    id: u32,
    masked: bool,
    lining: bool,
    p: [(f64, f64, f64); 3],
    area: f64,
    x: (usize, usize),
    y: (usize, usize),
    corners: Option<[f64; 3]>,
}

impl Scene {
    /// The box round every triangle of the scene: what the 3D view draws its work plane over, without making the model's solids
    /// again ([`Model::model_box`]). None for a scene of nothing.
    pub fn bounds(&self) -> Option<(P3, P3)> {
        let mut spans = self.runs().map(|(_, s)| s.bounds);
        let first = spans.next()?;
        Some(spans.fold((first[0], first[1]), |(lo, hi), [a, b]| {
            (std::array::from_fn(|i| lo[i].min(a[i])), std::array::from_fn(|i| hi[i].max(b[i])))
        }))
    }

    /// The elements the scene draws, each once: what a 3D view may offer as a candidate.
    pub fn ids(&self) -> impl Iterator<Item = Id> + '_ {
        self.runs().map(|(_, s)| s.id)
    }

    /// The box each of `ids` takes in the scene, round its triangles: what moves in a tool's preview, another person's selection
    /// outlined in a Co-Work session's 3D view. An element the scene doesn't draw has none. Read from the elements' spans, which
    /// hold those boxes in the order of ids: a preview asks on every frame, and a big scene has millions of triangles.
    pub fn boxes(&self, ids: &HashSet<Id>) -> BTreeMap<Id, (P3, P3)> {
        let found = |id: &Id| {
            let (_, span) = self.run(*id)?;
            (!span.at.is_empty()).then_some((*id, (span.bounds[0], span.bounds[1])))
        };
        let boxes: BTreeMap<Id, (P3, P3)> = ids.iter().filter_map(found).collect();
        // Their twin, which tests hold them to: the boxes of the triangles.
        #[cfg(any(test, feature = "oracles"))]
        if crate::oracles::held() {
            let mut walked: BTreeMap<Id, (P3, P3)> = BTreeMap::new();
            for t in self.every_tri().filter(|t| ids.contains(&t.owner)) {
                let (lo, hi) = walked.entry(t.owner).or_insert(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]));
                for (k, v) in t.p.iter().flat_map(|p| p.iter().enumerate()) {
                    (lo[k], hi[k]) = (lo[k].min(*v), hi[k].max(*v));
                }
            }
            assert_eq!(boxes, walked, "the spans' boxes aren't those round their elements' triangles");
        }
        boxes
    }

    // The scene is shared by views. Only split its construction planes
    // when the current layer combination actually separates their owners.
    fn display_planes(&self, look: &Look) -> std::borrow::Cow<'_, [u32]> {
        self.display_planes_over(look, None).0
    }

    /// [`display_planes`](Self::display_planes), and the numbers it gave; those of a patch numbered on from `over`'s, what the
    /// mesh it is drawn over was given, so that a plane both have is one.
    fn display_planes_over(&self, look: &Look, over: Option<&PlaneGroups>) -> (std::borrow::Cow<'_, [u32]>, PlaneGroups) {
        let mut groups = match over.filter(|g| !g.by.is_empty()) {
            Some(g) => g.clone(),
            None => PlaneGroups { by: QuickMap::default(), from: self.table.next, next: self.table.next.max(self.planes.len()) },
        };
        if look.intersection_groups.is_empty() && groups.by.is_empty() {
            return ((&self.planes[..]).into(), groups);
        }
        let mut planes = self.planes.clone();
        // The planes the patch alone has, put past the numbers given over it.
        let (by, mut next) = (&mut groups.by, groups.next);
        if !by.is_empty() {
            let (from, past) = (groups.from, next + 1);
            for p in planes.iter_mut().filter(|p| **p as usize >= from) {
                *p = plane_number(*p as usize - from + past);
            }
            next = past + self.table.next.saturating_sub(from);
        }
        let mut prev = None;
        let mut key = (0, 1);
        for (t, p) in self.tris.iter().zip(&mut planes) {
            if prev != Some(t.owner) {
                prev = Some(t.owner);
                key = junction(look, t.owner, true);
            }
            if key != (0, 1) {
                *p = *by.entry((*p, key)).or_insert_with(|| {
                    next += 1;
                    plane_number(next)
                });
            }
        }
        groups.next = next;
        (planes.into(), groups)
    }

    pub fn new(m: &Model) -> Scene {
        Self::new_cancellable(m, &|| false).unwrap_or_else(|| Self::bare(Vec::new()))
    }

    /// True if the same model can supply this view without re-cutting the solids.
    pub fn fits(&self, m: &Model, look: &Look) -> bool {
        self.joins == look.joins
            && self.model_options_id == look.model_options_id
            && self.options.as_ref().is_some_and(|o| o.is_for(m, look.model_options_id))
    }

    pub fn for_look(m: &Model, look: &Look) -> Scene {
        Self::for_look_cancellable(m, look, &|| false).unwrap_or_else(|| Self::bare(Vec::new()))
    }

    pub fn for_look_cancellable(m: &Model, look: &Look, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Scene> {
        let snapshot = m.with_geometry_options(look.model_options_id);
        let mut scene = Self::new_among_cancellable(snapshot.as_ref(), None, look.joins, cancelled)?;
        scene.model_options_id = look.model_options_id;
        Some(scene)
    }

    /// Build a view snapshot, releasing superseded work between its expensive stages.
    pub fn new_cancellable(m: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Scene> {
        Self::new_among_cancellable(m, None, 0, cancelled)
    }

    /// The scene of the elements `among` names (none: every one), each as the whole scene has it: what a 3D view of a model too
    /// big for the memory there is holds ([`stream`]).
    pub(crate) fn new_among_cancellable(
        m: &Model,
        among: Option<&BTreeSet<Id>>,
        joins: u32,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Scene> {
        Self::new_among_on(m, among, joins, cancelled, render_pool())
    }

    /// [`Scene::new_among_cancellable`], each batch's triangles made on `pool`'s threads, or on this one: the same scene, to
    /// the bit, either way.
    pub fn new_among_on(
        m: &Model,
        among: Option<&BTreeSet<Id>>,
        joins: u32,
        cancelled: &(dyn Fn() -> bool + Sync),
        pool: Option<&rayon::ThreadPool>,
    ) -> Option<Scene> {
        if cancelled() {
            return None;
        }
        let snapshot = m.with_geometry_options(None);
        let m = snapshot.as_ref();
        let mut made = Making::empty(m);
        // A batch at a time, its elements' triangles made, their faces named and painted, on every core; then put in their
        // order on this one, their planes numbered and each copy of a shape among them held once. The whole scene's triangles,
        // and its solids, are never all made at once.
        // The last element of a batch waits for the next, which may go on with it; and a batch's elements are put while the next
        // batch's are made ready.
        let mut carried: Vec<Solid> = Vec::new();
        let mut waiting: Vec<Vec<Ready>> = Vec::new();
        let make = |solids: Vec<Solid>| -> Vec<Vec<Ready>> {
            let runs = by_elements(solids, 48);
            match pool {
                Some(pool) if runs.len() > 1 => {
                    use rayon::prelude::*;
                    pool.install(|| runs.into_par_iter().with_max_len(1).map(|run| ready_all(m, run)).collect())
                }
                _ => runs.into_iter().map(|run| ready_all(m, run)).collect(),
            }
        };
        let put = |made: &mut Making, ready: Vec<Vec<Ready>>| {
            for r in ready.into_iter().flatten() {
                made.one(m, r);
            }
        };
        parts::by_batch(m, among, joins, cancelled, |batch| {
            let mut solids = std::mem::take(&mut carried);
            solids.extend(batch);
            let last = solids.last().map(Solid::owner);
            let cut = solids.iter().rposition(|s| Some(s.owner()) != last).map_or(0, |k| k + 1);
            carried = solids.split_off(cut);
            if cancelled() {
                return;
            }
            let before = std::mem::take(&mut waiting);
            waiting = match pool {
                Some(pool) => pool.install(|| rayon::join(|| put(&mut made, before), || make(solids)).1),
                None => {
                    put(&mut made, before);
                    make(solids)
                }
            };
        })?;
        if cancelled() {
            return None;
        }
        put(&mut made, waiting);
        put(&mut made, make(carried));
        made.shrink_to_fit();
        if cancelled() {
            return None;
        }
        Self::finish_scene(m, joins, made, cancelled)
    }

    fn finish_scene(m: &Model, joins: u32, made: Making, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Scene> {
        let (masses, levels, scans) = whole_model(m, made.spans.iter().map(|s| s.bounds));
        let mappings = mapping::Maps::for_scene(m, &made.spans, &made.tris, &made.skins, cancelled)?;
        Some(Scene {
            joins,
            model_options_id: None,
            options: Some(crate::model_options::Revision::of(m)),
            story_mask: Default::default(),
            tris: made.tris,
            planes: made.planes,
            smooth: made.smooth,
            faces: Arc::new(made.faces),
            shared: made.shared,
            skins: made.skins,
            responses: responses(m),
            frames: pattern_frames(m),
            mappings,
            masses,
            levels,
            boxes: scope_boxes(m),
            scans,
            edges: OnceLock::new(),
            near: OnceLock::new(),
            placements: made.placements,
            shapes: made.shapes,
            shape_keys: made.keys,
            spans: made.spans,
            table: made.table,
            under: None,
        })
    }

    /// The scene a section's or an elevation's picture through `cam` and `clip` is drawn from, of what `look` shows: only
    /// what can show in it, each element whole. Its picture is hidden line, so the scene holds the triangles, their faces and
    /// their planes, not the textures and smooth normals a shaded view needs. What it leaves out:
    /// - what lies outside the picture, before the line (cut away) or past the far clip;
    /// - what lies strictly behind what hides it: walls, floors, roofs, ceilings, doors, windows and columns are drawn into
    ///   a depth buffer first (as the picture draws them, clipped as it is), kept as tiles of their farthest depth, and an
    ///   element whose box is nearer than none of the tiles it covers can win no pixel of the picture.
    ///
    /// Every pixel of its picture is what the whole scene's is: what is left out was behind, and the rest are drawn in the
    /// order they are in the whole scene.
    pub fn section(m: &Model, work: Work<'_>, cam: &Camera, clip: &Clip, look: &Look) -> Scene {
        Self::section_cancellable(m, work, cam, clip, look, &|| false).unwrap_or_else(|| Self::bare(Vec::new()))
    }

    pub(crate) fn section_cancellable(
        m: &Model,
        work: Work<'_>,
        cam: &Camera,
        clip: &Clip,
        look: &Look,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Scene> {
        let tris = Self::section_tris(m, work, (cam, clip, look), None, cancelled)?;
        Self::section_of(m, tris, cancelled)
    }

    /// The triangles of [`Scene::section`]'s scene, in the order of their elements; with `again`, made from those of the scene
    /// of the same picture before an edit and where on the screen the edit is (each box of what it made again, before and
    /// after; [`SectionAgain`]): what may show there made again, and every other element's triangles kept. What showed
    /// nowhere there shows as it did, and the rest, whatever it is, is drawn into the depths as the whole scene draws it: each
    /// pixel is the whole scene's.
    pub(crate) fn section_tris(
        m: &Model,
        (solids, ranges, placed, boxes): Work<'_>,
        (cam, clip, look): (&Camera, &Clip, &Look),
        again: Option<SectionAgain<'_>>,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Vec<Tri>> {
        if cancelled() {
            return None;
        }
        // An element's box, round the points that may be its farthest, and where its solids are; a component's are made only
        // if it shows. None for what the look doesn't show, or a mass.
        let boxed = |id: Id, b: &Option<[P3; 2]>| -> Option<Boxed3> {
            let e = m.elements.get(id);
            (look.shows(id) && !matches!(e, Some(Element::Mass(_)))).then(|| {
                let at = match e {
                    Some(Element::Component(_)) => 0..0,
                    _ => ranges.get(&id).cloned().unwrap_or(0..0),
                };
                (id, *b, at)
            })
        };
        let own = |id: Id, at: &std::ops::Range<usize>| solids.painted(at.clone()).filter(move |s| s.owner() == id && s.seen_in(look));
        let (w, h) = (cam.width.clamp(1, MAX_SIDE) as usize, cam.height.clamp(1, MAX_SIDE) as usize);
        let project = cam.projector();
        let make = |(id, _, at): &Boxed3, components: &mut crate::component_geometry::Components, tris: &mut Vec<Tri>| {
            section_object(m, *id, at.clone(), solids, look, components, tris);
        };
        if let Some(again) = again {
            // Only those that may lie where the edit is on the screen.
            let near: Vec<Boxed3> = again
                .candidates
                .iter()
                .filter_map(|id| {
                    let at = placed.binary_search_by_key(id, |(id, _)| *id).ok()?;
                    boxed(*id, boxes.get(at)?)
                })
                .collect();
            let screens: Vec<Option<[f64; 6]>> = near.iter().map(|(_, b, _)| b.as_ref().and_then(|b| Tiles::screen(&project, b))).collect();
            return again.tris(m, (&near, &screens), (w, h), (clip, &project), &make, cancelled);
        }
        // Each element's box, and where its solids are.
        let listed: Vec<_> = placed.iter().zip(boxes).collect();
        let boxes: Vec<Boxed3> = in_order(&listed, |((id, _), b)| boxed(*id, b)).into_iter().flatten().collect();
        // The occluders drawn, as the picture draws them.
        let hides = |id: Id| {
            matches!(
                m.elements.get(id),
                Some(
                    Element::Wall(_)
                        | Element::Floor(_)
                        | Element::Roof(_)
                        | Element::Ceiling(_)
                        | Element::Door(_)
                        | Element::Window(_)
                        | Element::Column(_)
                        | Element::StructuralColumn(_)
                )
            )
        };
        // Each box on the screen, once.
        let screens: Vec<Option<[f64; 6]>> = in_order(&boxes, |(_, b, _)| b.as_ref().and_then(|b| Tiles::screen(&project, b)));
        // The occluders nearest first, drawn in batches each twice the last; before each, those already behind what is
        // drawn are left out: behind part of the depths, they are behind all of them, and the nearest at every pixel is
        // what it would be with them.
        let mut tiles = Tiles::of(vec![f32::NEG_INFINITY; w * h], w, h);
        let nearest = |i: &usize| screens.get(*i).copied().flatten().map_or(f64::INFINITY, |s| s[5]);
        let mut pending: Vec<usize> =
            in_order(&boxes, |(id, ..)| hides(*id)).into_iter().enumerate().filter_map(|(i, hiding)| hiding.then_some(i)).collect();
        pending.sort_by(|a, b| nearest(b).total_cmp(&nearest(a)).then(a.cmp(b)));
        let (mut batch, mut hit, mut lit) = (256, vec![u32::MAX; w * h], vec![0.0; w * h]);
        while !pending.is_empty() {
            if cancelled() {
                return None;
            }
            let rest = pending.split_off(batch.min(pending.len()));
            let groups: Vec<&[usize]> = pending.chunks(TRIS_AT_ONCE).collect();
            let made = in_order(&groups, |group| {
                let mut tris = Vec::new();
                for &i in *group {
                    if cancelled() {
                        return None;
                    }
                    let Some((id, _, at)) = boxes.get(i) else { continue };
                    if tiles.may_show_on(clip, screens.get(i).and_then(Option::as_ref)) {
                        let mut outer = Vec::new();
                        for solid in own(*id, at).flat_map(|s| layered(m, s)) {
                            solid.tris(&mut outer);
                        }
                        outer_surfaces(m, *id, &mut outer);
                        tris.append(&mut outer);
                    }
                }
                Some(tris)
            });
            let mut occluders = Vec::with_capacity(made.iter().flatten().map(Vec::len).sum());
            for tris in made {
                occluders.extend(tris?);
            }
            Scene::bare(occluders).raster_cancellable(
                (cam, Some(clip), None),
                (w, h),
                |_| true,
                None,
                &|_| None,
                None,
                (&mut tiles.depth, &mut hit, &mut lit),
                cancelled,
            );
            tiles.refresh();
            pending = rest.into_iter().filter(|i| tiles.may_show_on(clip, screens.get(*i).and_then(Option::as_ref))).collect();
            batch *= 2;
        }
        // What can show, in the order of the elements.
        let screened: Vec<_> = boxes.iter().zip(&screens).collect();
        let kept: Vec<&Boxed3> =
            in_order(&screened, |(b, s)| tiles.may_show_on(clip, s.as_ref()).then_some(*b)).into_iter().flatten().collect();
        let groups: Vec<&[&Boxed3]> = kept.chunks(TRIS_AT_ONCE).collect();
        let made = in_order(&groups, |group| {
            let mut components = crate::component_geometry::Components::new(m);
            let mut tris = Vec::new();
            for b in group.iter().copied() {
                if cancelled() {
                    return None;
                }
                make(b, &mut components, &mut tris);
            }
            Some(tris)
        });
        let mut tris = Vec::with_capacity(made.iter().flatten().map(Vec::len).sum());
        for part in made {
            tris.extend(part?);
        }
        Some(tris)
    }

    /// A section's scene of `tris` ([`Scene::section_tris`]): their faces and planes.
    pub(crate) fn section_of(m: &Model, tris: Vec<Tri>, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Scene> {
        if cancelled() {
            return None;
        }
        let rules: HashMap<Id, Rule> = rules_of(m, tris.iter().map(|t| t.owner));
        let faces: Vec<&'static str> = in_order(&tris, |t| rules.get(&t.owner).map_or("", |r| r.face(&t.p)));
        if cancelled() {
            return None;
        }
        let mut tris = tris;
        painted(m, &mut tris, &faces);
        let mut table = PlaneTable::default();
        let planes = tris.iter().map(|t| plane_number(table.assign_face(t, construction(m, t.owner)))).collect();
        if cancelled() {
            return None;
        }
        Some(Scene {
            planes,
            faces: Arc::new(faces.into_iter().collect()),
            // Hidden line: no textures, so no frames for them.
            scans: scans_of(m),
            ..Scene::bare(tris)
        })
    }

    fn response(&self, t: &Tri, color: Rgb) -> Option<Response> {
        let r = (*self.responses.get(t.texture() as usize)?)?;
        // A graphic override is independent of the finish it replaces.
        (color == t.color && [color.0, color.1, color.2] == r.color).then_some(r)
    }

    /// Its triangles, as a list.
    pub(crate) fn into_tris(self) -> Vec<Tri> {
        self.tris.into_list()
    }

    /// Its triangles, as a list, the scene kept.
    #[cfg(any(test, feature = "oracles"))]
    pub fn tris_list(&self) -> Vec<Tri> {
        self.tris.clone().into_list()
    }

    /// The scene turned `degrees` counter-clockwise about the vertical through `about`, and moved so `about` is at the origin:
    /// what a card draws a section or an elevation from, looking along an axis of the model, so the section's clip is a box
    /// ([`card_view`]). Each triangle keeps its plane's number, worked out before it was turned, so a turn's rounding never parts
    /// a face in two and draws an edge across it; copies are left as triangles of their own.
    pub fn turned(mut self, about: P3, degrees: f64) -> Scene {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let spin = move |v: P3| [v[0] * cos - v[1] * sin, v[0] * sin + v[1] * cos, v[2]];
        let turn = move |p: P3| spin(sub(p, about));
        self.mappings.turn(turn, spin);
        let tris: Vec<Tri> = std::mem::take(&mut self.tris)
            .into_list()
            .into_iter()
            .map(|mut t| {
                t.p = t.p.map(turn);
                t
            })
            .collect();
        self.tris = tris.into();
        for n in self.smooth.iter_mut().flatten() {
            *n = Arc::new(n.map(spin));
        }
        for scan in &mut self.scans {
            scan.at = turn(scan.at);
            let (c, s) = scan.turn;
            scan.turn = (c * cos - s * sin, s * cos + c * sin);
            scan.corners = scan.corners.map(turn);
            scan.sunk += about[2];
        }
        for (_, _, corners) in &mut self.levels {
            *corners = corners.map(turn);
        }
        self.placements.clear();
        self.shapes.clear();
        self.shape_keys.clear();
        self.spans.clear();
        self.story_mask = Default::default();
        self.edges = OnceLock::new();
        self.near = OnceLock::new();
        self
    }

    /// A scene of `tris` alone: no planes, faces, textures, smooth normals, levels or scans.
    pub fn bare(tris: Vec<Tri>) -> Scene {
        Scene {
            joins: 0,
            model_options_id: None,
            options: None,
            story_mask: Default::default(),
            tris: tris.into(),
            planes: Vec::new(),
            smooth: Vec::new(),
            faces: Arc::default(),
            shared: tris::Shared::default(),
            skins: Vec::new(),
            responses: Vec::new(),
            frames: BTreeMap::new(),
            mappings: Default::default(),
            masses: BTreeSet::new(),
            levels: Vec::new(),
            boxes: Vec::new(),
            scans: Vec::new(),
            edges: OnceLock::new(),
            near: OnceLock::new(),
            placements: Vec::new(),
            shapes: Vec::new(),
            shape_keys: HashMap::new(),
            spans: Vec::new(),
            table: PlaneTable::default(),
            under: None,
        }
    }
}

/// The samplers of the textures among `tris` that `skins` hasn't yet.
fn skins_for(m: &Model, skins: &mut [Option<Sampler>], tris: &[Tri]) {
    skins_of(m, skins, &textures(tris));
}

/// The textures `tris` use, by id.
fn textures(tris: &[Tri]) -> BTreeSet<u32> {
    tris.iter().map(Tri::texture).filter(|t| *t > 0).collect()
}

/// The samplers of the textures `used` that `skins` hasn't yet.
fn skins_of(m: &Model, skins: &mut [Option<Sampler>], used: &BTreeSet<u32>) {
    for &id in used {
        let found = m.materials.values().nth(id as usize - 1);
        if let (Some(x), Some(slot @ None)) = (found, skins.get_mut(id as usize)) {
            *slot = x.texture.as_ref().and_then(|t| Sampler::new(t, x.color, &m.images));
        }
    }
}

/// What a scene takes of the whole model, not of each element's triangles: the masses, each level's plane, and the scans. A
/// level with no extent of its own spans the model's ([`Model::model_extent`]), found from the boxes round each element's
/// triangles, which hold the corners of its solids.
#[allow(clippy::type_complexity)]
fn whole_model(m: &Model, boxes: impl Iterator<Item = [P3; 2]> + Clone) -> (BTreeSet<Id>, Vec<(Id, String, [P3; 4])>, Vec<Scan>) {
    let masses = m.elements.iter().filter(|(_, e)| matches!(e, Element::Mass(_))).map(|(id, _)| *id).collect();
    let default = std::cell::OnceCell::new();
    let extent = || m.model_extent_of(boxes.clone().flat_map(patch::plan_corners));
    let levels = m
        .levels()
        .into_iter()
        .map(|(id, l)| {
            let [lo, hi] = l.extent.unwrap_or_else(|| *default.get_or_init(extent));
            let z = l.elevation;
            (id, l.name.clone(), [[lo.0, lo.1, z], [hi.0, lo.1, z], [hi.0, hi.1, z], [lo.0, hi.1, z]])
        })
        .collect();
    (masses, levels, scans_of(m))
}

/// Each of `m`'s scope boxes and its twelve edges, which a 3D view draws as lines, never as a solid.
pub(crate) fn scope_boxes(m: &Model) -> Vec<(Id, Vec<[P3; 2]>)> {
    m.rare(crate::scope_box::CATEGORY)
        .into_iter()
        .filter_map(|id| match m.elements.get(id) {
            Some(Element::ScopeBox(b)) => Some((id, b.edges())),
            _ => None,
        })
        .collect()
}

/// The scope box of `m` whose edge pixel `at` of the picture through `cam` is within `reach` pixels of, of those `look` shows,
/// cut by its section box, and how near the camera that point of the edge is (nearness as [`Camera::project`] gives it).
/// An edge is a line a pixel wide and dashed, too fine to click on its pixels, so a click near it picks it, whole, as Revit's
/// does; the nearest edge wins. Whether something in front hides it there is the caller's to weigh, against the surface the
/// picture shows at `at`.
pub fn box_at(m: &Model, cam: &Camera, look: &Look, at: (f64, f64), reach: f64) -> Option<(Id, f64)> {
    if look.style() == VisualStyle::Wireframe {
        return None;
    }
    let cut = look.section_box();
    let at = P2(at.0, at.1);
    let mut best: Option<(f64, Id, f64)> = None;
    for (id, edges) in scope_boxes(m) {
        if !look.shows(id) || crate::link::is_linked(id) {
            continue;
        }
        for [a, b] in edges {
            let Some([a, b]) = cut.map_or(Some([a, b]), |bx| within(a, b, bx)) else { continue };
            let Some([a, b]) = cam.in_front(a, b) else { continue };
            let (pa, pb) = (cam.project(a), cam.project(b));
            let (p, q) = (P2(pa.0, pa.1), P2(pb.0, pb.1));
            if !(p.0.is_finite() && p.1.is_finite() && q.0.is_finite() && q.1.is_finite()) {
                continue;
            }
            let d = geom::dist_to_segment(at, p, q);
            let long = (q - p).dot(q - p);
            let t = if long > 1e-12 { ((at - p).dot(q - p) / long).clamp(0.0, 1.0) } else { 0.0 };
            if d <= reach && best.is_none_or(|(e, ..)| d < e) {
                best = Some((d, id, pa.2 + (pb.2 - pa.2) * t));
            }
        }
    }
    best.map(|(_, id, z)| (id, z))
}

/// The colour a scope box's edges have in a 3D view, as a plan's: Visibility/Graphics' colour over it.
const SCOPE_BOX: Rgb = Rgb(112, 80, 160);

/// How a 3D view draws a scope box's edges: its colour, how many pixels wide (1 or 2), and its dash, pixels on and off
/// (empty: solid).
#[derive(Clone, Debug, PartialEq)]
pub struct BoxStyle {
    pub color: Rgb,
    pub wide: u8,
    pub dash: Vec<f64>,
}

/// Scope box `id`'s style in a view of `look`: dash-dot and fine, as a plan draws it, unless the view's Visibility/Graphics
/// gives its projection lines a colour, a weight or a pattern (the Scope Boxes category's, or the box's own).
pub(crate) fn box_style(look: &Look, id: Id) -> BoxStyle {
    let (weight, dash) = look.projection_line(id);
    let dash = match dash {
        Some(crate::graphics::Dash::Solid) => Vec::new(),
        Some(crate::graphics::Dash::Dashed) => vec![8.0, 4.0],
        Some(crate::graphics::Dash::Dotted) => vec![2.0, 4.0],
        None => vec![12.0, 3.0, 2.0, 3.0],
    };
    BoxStyle { color: look.edge(id, SCOPE_BOX), wide: if weight.is_some_and(|p| p.0 >= 4) { 2 } else { 1 }, dash }
}

/// The marks of each of `boxes` that `style` gives a style: its edges, dashed on screen as the style says, as much of each as
/// is in front of the eye and, with a section box `cut`, inside it. A box has no head: a mark's head is its first corner.
pub(crate) fn box_marks(
    boxes: &[(Id, Vec<[P3; 2]>)],
    cam: &Camera,
    cut: Option<(P3, P3)>,
    style: &dyn Fn(Id) -> Option<BoxStyle>,
) -> Vec<LevelMarks> {
    // Past this many dashes along an edge (one seen from very near), it is drawn whole.
    const MOST: f64 = 2000.0;
    let mut marks = Vec::new();
    for (id, edges) in boxes {
        let Some(s) = style(*id) else { continue };
        let mut lines = Vec::new();
        for [a, b] in edges {
            let Some([a, b]) = cut.map_or(Some([*a, *b]), |bx| within(*a, *b, bx)) else { continue };
            let Some([a, b]) = cam.in_front(a, b) else { continue };
            let (pa, pb) = (cam.project(a), cam.project(b));
            let long = (pb.0 - pa.0).hypot(pb.1 - pa.1);
            let period: f64 = s.dash.iter().sum();
            if s.dash.len() < 2 || !long.is_finite() || period <= 0.0 || long / period > MOST {
                lines.push(([a, b], s.wide));
                continue;
            }
            let at = |t: f64| add(a, mul(sub(b, a), (t / long).clamp(0.0, 1.0)));
            let (mut t, mut k) = (0.0, 0);
            while t < long {
                let step = s.dash[k % s.dash.len()];
                if k % 2 == 0 {
                    lines.push(([at(t), at(t + step)], s.wide));
                }
                t += step;
                k += 1;
            }
        }
        let first = edges.first().map_or([0.0; 3], |[a, _]| *a);
        marks.push(LevelMarks { id: *id, color: s.color, lines, head: [first; 4] });
    }
    marks
}

/// How many elements a thread makes the triangles of at a time.
const TRIS_AT_ONCE: usize = 256;

/// `f` of each item, in their order, on the render threads when there are enough to pay for it: the same list either way.
fn in_order<T: Sync, U: Send>(items: &[T], f: impl Fn(&T) -> U + Sync) -> Vec<U> {
    match (items.len() >= 1000).then(render_pool).flatten() {
        Some(pool) => {
            use rayon::prelude::*;
            pool.install(|| items.par_iter().map(&f).collect())
        }
        None => items.iter().map(f).collect(),
    }
}

/// What a section's scene is made of, as `render::SectionWork` holds it: the model's solids but the components', where each
/// element's are among them, and each element's farthest points ([`extremes`]).
pub(crate) type Work<'a> = (&'a PreparedSolids, &'a HashMap<Id, std::ops::Range<usize>>, &'a [(Id, Vec<P3>)], &'a [Option<[P3; 2]>]);

/// An element, the box round it (none where it isn't known) and where its solids are in the list (a component's are made
/// only when it shows).
type Boxed3 = (Id, Option<[P3; 2]>, std::ops::Range<usize>);

/// How [`Scene::section_tris`] makes an element's triangles.
type MakeTris<'a> = dyn Fn(&Boxed3, &mut crate::component_geometry::Components, &mut Vec<Tri>) + Sync + 'a;

/// What a section's picture before an edit was made of, and where the edit is: what [`Scene::section_tris`] makes the same
/// picture's scene from after it.
pub(crate) struct SectionAgain<'a> {
    /// The triangles of its scene, in the order of their elements.
    pub(crate) old: Vec<Tri>,
    /// The boxes of what the edit made again, before and after.
    pub(crate) regions: &'a [[P3; 2]],
    /// What the edit made again.
    pub(crate) made: &'a BTreeSet<Id>,
    /// Every element that may show where on the screen the edit is, and maybe more (what the edit made again among them).
    pub(crate) candidates: &'a BTreeSet<Id>,
}

impl SectionAgain<'_> {
    /// The scene's triangles: of each element that may show where on the screen the edit is (of `boxes`, its candidates), as
    /// the scene makes them; of every other, what the scene before held of it.
    fn tris(
        self,
        m: &Model,
        (boxes, screens): (&[Boxed3], &[Option<[f64; 6]>]),
        (w, h): (usize, usize),
        (clip, project): (&Clip, &Projector),
        make: &MakeTris<'_>,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Vec<Tri>> {
        // Where on the screen the edit is: where it can't be told, everywhere.
        let everywhere = [f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY];
        let rects: Vec<[f64; 6]> = self.regions.iter().map(|r| Tiles::screen(project, r).unwrap_or(everywhere)).collect();
        let meets = |s: &[f64; 6], r: &[f64; 6]| s[0] <= r[1] + 1.0 && r[0] - 1.0 <= s[1] && s[2] <= r[3] + 1.0 && r[2] - 1.0 <= s[3];
        // Nothing drawn yet: where the picture, its crop, the line and the far clip let it show.
        let open = Tiles::of(vec![f32::NEG_INFINITY; w * h], w, h);
        let listed: Vec<(&Boxed3, &Option<[f64; 6]>)> = boxes.iter().zip(screens).collect();
        let fresh: Vec<bool> = in_order(&listed, |((id, ..), s)| {
            let there = self.made.contains(id) || s.as_ref().is_none_or(|s| rects.iter().any(|r| meets(s, r)));
            there && open.may_show_on(clip, s.as_ref())
        });
        if cancelled() {
            return None;
        }
        let made: Vec<&Boxed3> = boxes.iter().zip(&fresh).filter(|(_, f)| **f).map(|(b, _)| b).collect();
        let groups: Vec<&[&Boxed3]> = made.chunks(TRIS_AT_ONCE).collect();
        let made = in_order(&groups, |group| {
            let mut components = crate::component_geometry::Components::new(m);
            let mut each = Vec::with_capacity(group.len());
            for b in group.iter().copied() {
                if cancelled() {
                    return None;
                }
                let mut tris = Vec::new();
                make(b, &mut components, &mut tris);
                each.push(tris);
            }
            Some(each)
        });
        let made = made.into_iter().collect::<Option<Vec<Vec<Vec<Tri>>>>>()?.into_iter().flatten();
        let ids: Vec<Id> = boxes.iter().zip(&fresh).filter(|(_, f)| **f).map(|((id, ..), _)| *id).collect();
        // What is left out of the triangles before: what the edit made again, and what is made again here; in order.
        let mut gone: Vec<Id> = self.made.iter().chain(&ids).copied().collect();
        gone.sort_unstable();
        let mut fresh = ids.into_iter().zip(made).peekable();
        let mut gone = gone.into_iter().peekable();
        let mut out = Vec::with_capacity(self.old.len());
        for t in self.old {
            // What is made again before it, in the order of the elements.
            while let Some((_, tris)) = fresh.next_if(|(id, _)| *id <= t.owner) {
                out.extend(tris);
            }
            while gone.next_if(|g| *g < t.owner).is_some() {}
            if gone.peek() != Some(&t.owner) {
                out.push(t);
            }
        }
        out.extend(fresh.flat_map(|(_, tris)| tris));
        (!cancelled()).then_some(out)
    }
}

/// One owner's triangles for a section, including components and runs resolved on demand.
fn section_object(
    m: &Model,
    id: Id,
    at: std::ops::Range<usize>,
    solids: &PreparedSolids,
    look: &Look,
    components: &mut crate::component_geometry::Components,
    tris: &mut Vec<Tri>,
) {
    let made: Vec<Solid> = match m.elements.get(id) {
        Some(e @ Element::Component(_)) => lazy_solids(m, id, e, components),
        Some(e) if at.is_empty() && e.run().is_some() => lazy_solids(m, id, e, components),
        _ => solids.painted(at).filter(|s| s.owner() == id && s.seen_in(look)).collect(),
    };
    let mut own = Vec::new();
    for solid in made.into_iter().flat_map(|s| layered(m, s)) {
        solid.tris(&mut own);
    }
    outer_surfaces(m, id, &mut own);
    tris.append(&mut own);
}

/// A picture's depth buffer as tiles of [`Tiles::SIDE`] px, each keeping its farthest depth: what an element must be nearer
/// than somewhere to show.
struct Tiles {
    far: Vec<f32>,
    depth: Vec<f32>,
    across: usize,
    w: usize,
    h: usize,
}

impl Tiles {
    const SIDE: usize = 8;
    /// The most pixels an element is tested over one by one.
    const PIXELS: usize = 1024;

    fn of(depth: Vec<f32>, w: usize, h: usize) -> Tiles {
        let across = w.div_ceil(Self::SIDE);
        let mut far = vec![f32::INFINITY; across * h.div_ceil(Self::SIDE)];
        for (k, d) in depth.iter().enumerate() {
            let t = (k / w) / Self::SIDE * across + (k % w) / Self::SIDE;
            if let Some(f) = far.get_mut(t) {
                *f = f.min(*d);
            }
        }
        Tiles { far, depth, across, w, h }
    }

    /// Box `b` through `project`: across, down and toward the camera, each lowest and highest; none where a corner isn't
    /// of finite numbers.
    fn screen(project: &Projector, b: &[P3; 2]) -> Option<[f64; 6]> {
        let corners = (0..8).map(|k| [b[k & 1][0], b[(k >> 1) & 1][1], b[(k >> 2) & 1][2]]).map(|p| project.at(p));
        let mut s = [f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY];
        for (x, y, z) in corners {
            if !(x.is_finite() && y.is_finite() && z.is_finite()) {
                return None;
            }
            s = [s[0].min(x), s[1].max(x), s[2].min(y), s[3].max(y), s[4].min(z), s[5].max(z)];
        }
        Some(s)
    }

    /// The farthest depth of each tile again, after more was drawn into the depths.
    fn refresh(&mut self) {
        self.far.iter_mut().for_each(|f| *f = f32::INFINITY);
        for (k, d) in self.depth.iter().enumerate() {
            let t = (k / self.w) / Self::SIDE * self.across + (k % self.w) / Self::SIDE;
            if let Some(f) = self.far.get_mut(t) {
                *f = f.min(*d);
            }
        }
    }

    /// Whether what lies in a box, `s` on the screen ([`Tiles::screen`]; none, and it may), may win a pixel of a picture
    /// through `clip`: it lies in the picture, past the line and before the far clip, and somewhere nearer than the
    /// farthest depth of a tile it covers. Depths are toward the camera, a pixel kept where a surface is nearer than what it
    /// has; a margin covers the rounding of a triangle's depth from its corners' and of the depths kept as `f32`.
    fn may_show_on(&self, clip: &Clip, s: Option<&[f64; 6]>) -> bool {
        let Some(&[x0, x1, y0, y1, z0, z1]) = s else { return true };
        let slack = |z: f64| 1e-3 + 1e-6 * z.abs();
        // Outside the picture, or its crop; cut away before the line; past the far clip.
        let (w, h) = (self.w as f64, self.h as f64);
        if x1 < -1.0
            || y1 < -1.0
            || x0 > w + 1.0
            || y0 > h + 1.0
            || x1 < clip.x.0 - 1.0
            || x0 > clip.x.1 + 1.0
            || y1 < clip.y.0 - 1.0
            || y0 > clip.y.1 + 1.0
        {
            return false;
        }
        if z0 > clip.near + slack(z0) || clip.far.is_some_and(|f| z1 < clip.near - f - slack(z1)) {
            return false;
        }
        // The pixels whose middles it may cover (a pixel is drawn where its middle is in a triangle, to a hair): none, and it shows
        // nowhere.
        let first = |v: f64| (v - 0.5 - 1e-3).ceil().max(0.0);
        let last = |v: f64, n: usize| (v - 0.5 + 1e-3).floor().min(n as f64 - 1.0);
        let (px0, px1, py0, py1) = (first(x0), last(x1, self.w), first(y0), last(y1, self.h));
        if px0 > px1 || py0 > py1 {
            return false;
        }
        let (px0, px1, py0, py1) = (px0 as usize, px1 as usize, py0 as usize, py1 as usize);
        let nearer = |f: f32| z1 + slack(z1) >= f64::from(f);
        // By tile first: nearer than none of its tiles' farthest depths, it is behind everywhere.
        let (tx0, tx1, ty0, ty1) = (px0 / Self::SIDE, px1 / Self::SIDE, py0 / Self::SIDE, py1 / Self::SIDE);
        if !(ty0..=ty1).any(|ty| (tx0..=tx1).any(|tx| self.far.get(ty * self.across + tx).is_none_or(|f| nearer(*f)))) {
            return false;
        }
        // Small, then pixel by pixel: a tile it touches may hold what it is behind and, beside it, what it isn't.
        if (px1 - px0 + 1) * (py1 - py0 + 1) > Self::PIXELS {
            return true;
        }
        (py0..=py1).any(|y| (px0..=px1).any(|x| self.depth.get(y * self.w + x).is_none_or(|d| nearer(*d))))
    }
}

/// The scans the model's point clouds place.
fn scans_of(m: &Model) -> Vec<Scan> {
    m.rare("pointcloud")
        .iter()
        .filter_map(|id| {
            let Some(Element::PointCloud(pc)) = m.elements.get(*id).filter(|e| matches!(e, Element::PointCloud(pc) if pc.visible)) else {
                return None;
            };
            let cloud = m.clouds.get(&pc.cloud)?;
            let (points, colours, intensity) = (cloud.shared_points(), cloud.shared_colours(), cloud.shared_intensity());
            let (lo, hi) = m.cloud_box(*id)?;
            let corners = std::array::from_fn(|k| std::array::from_fn(|axis| if k >> axis & 1 == 0 { lo[axis] } else { hi[axis] }));
            let (sin, cos) = pc.angle.to_radians().sin_cos();
            let at = [pc.at.0, pc.at.1, m.elevation(pc.level) + pc.offset];
            Some(Scan {
                owner: *id,
                points,
                colours,
                intensity,
                at,
                turn: (cos, sin),
                corners,
                stretch: cloud.intensity_levels(),
                clearness: pc.transparency.min(100),
                sunk: 0.0,
            })
        })
        .collect()
}

/// The points of the model's indexed scans that a picture reads below the top the project holds ([`scan_detail`]).
#[derive(Default)]
pub struct Detail {
    scans: Vec<Scan>,
    /// The nodes it would draw that weren't read: a picture made from what's cached.
    pub missing: usize,
}

impl Detail {
    /// How many points it holds.
    pub fn points(&self) -> usize {
        self.scans.iter().map(|s| s.points.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.scans.is_empty()
    }

    /// Its points as `mesh`'s dots, of the elements the mesh draws, coloured as `look` colours them.
    pub fn dots(&self, mesh: &gpu::Mesh, look: &Look) -> Vec<gpu::Dot> {
        let plain = look.is_plain();
        let mut out = Vec::with_capacity(self.points());
        for scan in &self.scans {
            let Some(owner) = mesh.owners.iter().position(|o| o.id == scan.owner) else { continue };
            let paint = scan.paint(plain, look);
            for (i, p) in scan.points.iter().enumerate() {
                let at = scan.place(*p);
                let Rgb(r, g, b) = paint.colour(i, at);
                out.push(gpu::Dot { at, color: u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16, owner: owner as u32 + 1 });
            }
        }
        out
    }
}

/// The scans with an index open, and the nodes picked of them: which scan (by its place there) and which node.
type Chosen = (Vec<(Scan, Arc<crate::cloud::lod::Indexed>)>, Vec<(usize, usize)>);

/// The points of the model's indexed scans `cam` sees below the top the project holds, as `look` shows them: of each scan, the
/// nodes of its index whose points are more than [`crate::cloud::lod::SPREAD`] px apart in the picture's parent, ranked across
/// every scan by how big they are on the screen, no more than `most` points among them all. With `load`, a node not yet read is read; without, it's counted `missing`.
fn chosen(m: &Model, cam: &Camera, look: &Look, most: usize) -> Chosen {
    let scans = scans_of(m);
    let look = stories::for_scans(look, &scans);
    let plain = look.is_plain();
    let scans: Vec<(Scan, Arc<crate::cloud::lod::Indexed>, &crate::model::PointCloud)> = scans
        .into_iter()
        .filter(|s| plain || look.shows(s.owner))
        .filter_map(|s| {
            let Some(Element::PointCloud(pc)) = m.elements.get(s.owner) else { return None };
            let ix = m.clouds.get(&pc.cloud)?.indexed()?.clone();
            Some((s, ix, pc))
        })
        .collect();
    if scans.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let k = cam.projector();
    let (w, h) = (f64::from(cam.width), f64::from(cam.height));
    let section = if plain { None } else { look.section_box() };
    // What each scan's node shows on the screen: none where the picture or the section box doesn't, else how many pixels a
    // millimetre takes at its nearest.
    let seens: Vec<Box<crate::cloud::lod::Seen<'_>>> = scans
        .iter()
        .map(|(_, _, pc)| {
            let place = m.cloud_place(pc);
            Box::new(move |lo: [f64; 3], hi: [f64; 3]| -> Option<f64> {
                let corners: [P3; 8] =
                    std::array::from_fn(|c| place(std::array::from_fn(|a| (if c >> a & 1 == 0 { lo[a] } else { hi[a] }) as f32)));
                if let Some((blo, bhi)) = section {
                    let (clo, chi) = corners.iter().fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(l, h), p| {
                        (std::array::from_fn(|a| l[a].min(p[a])), std::array::from_fn(|a| h[a].max(p[a])))
                    });
                    if (0..3).any(|a| chi[a] < blo[a] || clo[a] > bhi[a]) {
                        return None;
                    }
                }
                let nearest = corners.iter().map(|p| k.ahead(*p)).fold(f64::INFINITY, f64::min);
                let ahead = corners.iter().map(|p| k.ahead(*p)).fold(f64::NEG_INFINITY, f64::max);
                if ahead <= NEAR {
                    return None;
                }
                if nearest > NEAR {
                    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
                    for p in &corners {
                        let (x, y, _) = k.at(*p);
                        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                    }
                    if x1 < 0.0 || y1 < 0.0 || x0 > w || y0 > h {
                        return None;
                    }
                }
                Some(k.px_per_mm(nearest.max(NEAR)))
            }) as Box<crate::cloud::lod::Seen<'_>>
        })
        .collect();
    // One budget for them all, the nodes taken by how big they are on the screen whichever scan they're of.
    let asked: Vec<(&crate::cloud::lod::Indexed, &crate::cloud::lod::Seen<'_>)> =
        scans.iter().zip(&seens).map(|((_, ix, _), seen)| (ix.as_ref(), seen.as_ref())).collect();
    let picked = crate::cloud::lod::select(&asked, most);
    drop(asked);
    drop(seens);
    (scans.into_iter().map(|(s, ix, _)| (s, ix)).collect(), picked)
}

pub fn scan_detail(m: &Model, cam: &Camera, look: &Look, most: usize, load: bool) -> Detail {
    let (scans, picked) = chosen(m, cam, look, most);
    let mut out = Detail::default();
    for (k, i) in picked {
        let Some((scan, ix)) = scans.get(k) else { continue };
        match if load { ix.fetch(i) } else { ix.cached(i) } {
            Some(p) => out.scans.push(Scan {
                points: Arc::clone(&p.points),
                colours: p.colours.clone(),
                intensity: p.intensity.clone(),
                ..scan.clone()
            }),
            None if !ix.settled(i) => out.missing += 1,
            None => {}
        }
    }
    out
}

/// A node of a scan's index a 3D picture wants ([`scan_wanted`]): the point cloud it's of, its index and its number there.
#[derive(Clone)]
pub struct Want {
    pub owner: Id,
    pub index: Arc<crate::cloud::lod::Indexed>,
    pub node: usize,
    scan: Scan,
}

impl Want {
    /// Which node it is, of all the indexes open: what a cache of them keys it by.
    pub fn key(&self) -> (u64, usize) {
        (self.index.uid(), self.node)
    }
}

/// The nodes of the model's indexed scans a picture from `cam` wants, most needed first, ranked across every scan as
/// [`scan_detail`] ranks them, no more than `most` points: what a view streams, reading what it hasn't on threads of its own and
/// drawing what it has. Nothing is read here.
pub fn scan_wanted(m: &Model, cam: &Camera, look: &Look, most: usize) -> Vec<Want> {
    let (scans, picked) = chosen(m, cam, look, most);
    picked
        .into_iter()
        .filter_map(|(k, node)| {
            let (scan, ix) = scans.get(k)?;
            Some(Want { owner: scan.owner, index: Arc::clone(ix), node, scan: scan.clone() })
        })
        .collect()
}

/// A node's points as a card draws them ([`node_dots`]): each a place within the node's box in the model, quantized to 16 bits
/// along each axis from `min` by `step` (mm, from the mesh's origin), and its colour as the view gives it. Six words of 16 bits a
/// point and a colour of 32: `words` holds `x | y << 16`, `z`, `colour` for each.
pub struct NodeDots {
    pub owner: Id,
    pub min: [f32; 3],
    pub step: [f32; 3],
    pub words: Vec<u32>,
    pub count: u32,
}

/// Node `want`'s points `points`, placed as its scan is and coloured as `look` colours them, for a card whose mesh is about
/// `origin`.
pub fn node_dots(look: &Look, origin: P3, want: &Want, points: &crate::cloud::lod::Points) -> NodeDots {
    let scan = Scan {
        points: Arc::clone(&points.points),
        colours: points.colours.clone(),
        intensity: points.intensity.clone(),
        ..want.scan.clone()
    };
    let paint = scan.paint(look.is_plain(), look);
    let placed: Vec<P3> = scan.points.iter().map(|p| scan.place(*p)).collect();
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in &placed {
        for a in 0..3 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    let step: [f64; 3] = std::array::from_fn(|a| ((hi[a] - lo[a]) / 65535.0).max(1e-6));
    let mut words = Vec::with_capacity(placed.len() * 3);
    for (i, p) in placed.iter().enumerate() {
        let q: [u32; 3] = std::array::from_fn(|a| ((p[a] - lo[a]) / step[a]).round().clamp(0.0, 65535.0) as u32);
        let Rgb(r, g, b) = paint.colour(i, *p);
        words.extend([q[0] | q[1] << 16, q[2], u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16]);
    }
    NodeDots {
        owner: want.owner,
        min: std::array::from_fn(|a| (lo[a] - origin[a]) as f32),
        step: step.map(|v| v as f32),
        count: placed.len() as u32,
        words,
    }
}

impl Scene {
    /// How many triangles `look` shows: the number [`facets`](Self::facets) yields.
    pub fn shown(&self, look: &Look) -> usize {
        let look = self.look_in_stories(look);
        let look = look.as_ref();

        let plain = look.is_plain();
        self.tris.iter().filter(|t| (plain || t.seen_in(look)) && look.forms_show(t.vis, false)).count()
    }

    /// The triangles `look` shows, in the scene's order and as a picture shades them, for a file to hold: what the card's mesh
    /// is made of, less the textures and the edges.
    pub fn facets<'a>(&'a self, look: &'a Look) -> impl Iterator<Item = Facet> + 'a {
        let bound = self.look_in_stories(look);
        let plain = bound.is_plain();
        self.tris.iter().enumerate().filter_map(move |(i, t)| {
            let look = bound.as_ref();
            if !(plain || t.seen_in(look)) || !look.forms_show(t.vis, false) {
                return None;
            }
            let face = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
            let curve = self.smooth.get(i).and_then(Option::as_deref);
            // A curve's corners shade across their facets; one that comes out to nothing takes the triangle's own.
            let normals = std::array::from_fn(|k| {
                let n = curve.map_or(face, |n| unit(n[k]));
                if dot(n, n) > 0.5 { n } else { face }
            });
            Some(Facet { owner: t.owner, corners: t.p, normals, color: t.surface(look), clearness: t.alpha(look).min(100) })
        })
    }

    /// A view of the whole model from `azimuth` and `elevation` (degrees), fitted into the picture.
    pub fn fit(&self, azimuth: f64, elevation: f64, width: u32, height: u32) -> Camera {
        self.fit_in(azimuth, elevation, width, height, &Look::default())
    }

    /// A view of what `look` shows of the model, fitted into the picture: built geometry and its levels,
    /// with scans included only when no built geometry is shown.
    pub fn fit_in(&self, azimuth: f64, elevation: f64, width: u32, height: u32, look: &Look) -> Camera {
        let cam = Camera { azimuth, elevation, scale: 1.0, target: [0.0; 3], width, height, lens: None };
        self.fit_from(cam, look)
    }

    fn fitting_points<'a>(&'a self, look: &'a Look) -> impl Iterator<Item = P3> + 'a {
        let built = self.every_tri().any(|t| look.shows(t.owner));
        let solids = self.every_tri().filter(|t| t.seen_in(look)).flat_map(|t| t.p);
        let levels = self.levels.iter().filter(|(id, ..)| look.shows(*id)).flat_map(|(.., c)| *c);
        let scans = self.every_scan().iter().filter(move |s| !built && look.shows(s.owner)).flat_map(|s| s.corners);
        solids.chain(levels).chain(scans)
    }

    /// Frame the selected solids in the existing scene. The temporary box
    /// affects the camera calculation only, never the displayed section.
    pub fn fit_selected(&self, cam: Camera, look: &Look, ids: &[Id]) -> Camera {
        let look = self.look_in_stories(look);
        let look = look.as_ref();

        // Clip the faces, not just their boxes. A diagonal wall can miss
        // the section entirely even if its box spans both sides of it.
        let projector = Camera { lens: None, ..cam }.projector();
        let region = ids.iter().filter_map(|&id| {
            let (scene, span) = self.run(id)?;
            let tris = scene.tris.iter_from(span.at.start).take(span.at.len()).filter(|t| t.seen_in(look));
            let section = look.section_box().filter(|(a, b)| (0..3).any(|i| span.bounds[0][i] < a[i] || span.bounds[1][i] > b[i]));
            let Some(bx) = section else { return bounds(tris.flat_map(|t| t.p)) };
            if !span.bounds_overlap(bx) {
                return None;
            }
            let mut extent: Option<[P3; 2]> = None;
            for tri in tris {
                document::cut(tri.p, Some(bx), &projector, |p| extent = bounds(extent.into_iter().flatten().chain(p)));
            }
            extent
        });
        let Some([lo, hi]) = bounds(region.flatten()) else { return cam };
        self.fit_from(cam, &look.clone().with_section_box(Some((lo, hi))))
    }

    /// What `look` shows of the model, fitted into `cam`'s picture from where it looks and through its lens: in perspective,
    /// with the eye as far back as lets all of it in.
    pub fn fit_from(&self, cam: Camera, look: &Look) -> Camera {
        let look = self.look_in_stories(look);
        let look = look.as_ref();

        let fitted = self.fit_parallel(Camera { lens: None, ..cam }, look);
        let Some(lens) = cam.lens else { return fitted };
        let cam = Camera { lens: Some(lens), ..fitted };
        let Some(f) = cam.focal() else { return cam };
        // All of it within a ball round the target, and the ball within the narrower side of the picture.
        let reach = if let Some((lo, hi)) = look.section_box() {
            let diagonal = sub(hi, lo);
            dot(diagonal, diagonal).sqrt() * 0.5
        } else {
            self.fitting_points(look).map(|p| dot(sub(p, cam.target), sub(p, cam.target)).sqrt()).fold(1000.0, f64::max)
        };
        let half = (f64::from(cam.width.min(cam.height)) / 2.0 - MARGIN).max(1.0);
        let d = reach.max(1e-9) / (half / f).atan().sin().max(1e-9);
        Camera { scale: (f / d).clamp(1e-6, 50.0), ..cam }
    }

    fn fit_parallel(&self, cam: Camera, look: &Look) -> Camera {
        let (width, height) = (cam.width, cam.height);
        let mut cam = Camera { elevation: cam.elevation.clamp(-89.0, 89.0), scale: 1.0, target: [0.0; 3], ..cam };
        let room = |px: u32| (f64::from(px) - 2.0 * MARGIN).max(1.0);
        // Fit the extent the architect picked, including its handles.
        // Hidden geometry and level heads outside the cut can be far away.
        if let Some(section) = look.section_box()
            && let Some((target, w, h)) = extent(&cam, &box_corners(section))
        {
            cam.target = target;
            cam.scale = (room(width) / w.max(1e-9)).min(room(height) / h.max(1e-9)).clamp(1e-6, 50.0);
            return cam;
        }
        // The points gone through as they come, never gathered: a big scene's would be gigabytes.
        let Some((target, w, h)) = extent_of(&cam, || self.fitting_points(look)) else {
            cam.scale = room(width).min(room(height)) / 10_000.0;
            return cam;
        };
        cam.target = target;
        cam.scale = (room(width) / w.max(1000.0)).min(room(height) / h.max(1000.0)).clamp(1e-6, 50.0);
        // The levels' names take room at the scale that gives: fitted again with their heads.
        let heads: Vec<P3> = self.level_heads(&cam).into_iter().filter(|h| look.shows(h.level)).flat_map(|h| h.corners).collect();
        if let Some((target, w, h)) = extent_of(&cam, || self.fitting_points(look).chain(heads.iter().copied())) {
            cam.target = target;
            cam.scale = (room(width) / w.max(1000.0)).min(room(height) / h.max(1000.0)).clamp(1e-6, 50.0);
        }
        cam
    }

    /// Each level's head as `cam` sees it: see [`LevelHead`].
    /// The elements a selection box between pixels `a` and `b` of the picture through `cam` picks, of those `look` shows: from
    /// the left (`crossing` false) those wholly inside it, from the right those it touches too. As Revit's, it goes by where
    /// the model is, not what's in front: what lies behind something else is boxed as well.
    pub fn in_box(&self, cam: &Camera, a: (f64, f64), b: (f64, f64), crossing: bool, look: &Look) -> Vec<Id> {
        let look = self.look_in_stories(look);
        let look = look.as_ref();

        let (lo, hi) = (P2(a.0.min(b.0), a.1.min(b.1)), P2(a.0.max(b.0), a.1.max(b.1)));
        let inside = |q: P2| q.0 >= lo.0 && q.0 <= hi.0 && q.1 >= lo.1 && q.1 <= hi.1;
        let corners = [lo, P2(hi.0, lo.1), hi, P2(lo.0, hi.1)];
        // Whether triangle `t`, on screen, overlaps the box: a corner of either in the other, or an edge of each across.
        let touches = |t: &[P2; 3]| {
            t.iter().any(|q| inside(*q))
                || corners.iter().any(|c| geom::contains(t, *c))
                || geom::ring_edges(t).any(|(p, q)| {
                    geom::ring_edges(&corners).any(|(c, d)| {
                        geom::line_intersection(p, q, c, d).is_some_and(|x| {
                            let on = |a: P2, b: P2| geom::dist_to_segment(x, a, b) <= 1e-9 * a.dist(b).max(1.0);
                            on(p, q) && on(c, d)
                        })
                    })
                })
        };
        // Each element: whether all of it is inside, and whether any of it is.
        let mut seen: BTreeMap<Id, (bool, bool)> = BTreeMap::new();
        let projector = cam.projector();
        let section = look.section_box();
        for t in self.every_tri().filter(|t| t.seen_in(look) && !crate::link::is_linked(t.owner)) {
            let mut visit = |points: [P3; 3]| {
                let on = points.map(|p| {
                    let (x, y, _) = cam.project(p);
                    P2(x, y)
                });
                if on.iter().any(|q| !(q.0.is_finite() && q.1.is_finite())) {
                    return;
                }
                let e = seen.entry(t.owner).or_insert((true, false));
                *e = (e.0 && on.iter().all(|q| inside(*q)), e.1 || (crossing && touches(&on)) || on.iter().any(|q| inside(*q)));
            };
            if section.is_some() {
                document::cut(t.p, section, &projector, visit);
            } else {
                visit(t.p);
            }
        }
        // The levels, which are lines and a head over the picture rather than surfaces: by what of them is drawn, as Revit
        // boxes them, the far edges of each plane and its head.
        let shown = |id: Id| look.shows(id).then_some((Rgb(0, 0, 0), false));
        for marks in level_marks(&self.levels, cam, &shown) {
            let head = marks.head.iter().copied();
            let ends = marks.lines.iter().filter(|(_, w)| *w == 2).flat_map(|([a, b], _)| [*a, *b]);
            let on: Vec<P2> = head
                .chain(ends)
                .map(|p| {
                    let (x, y, _) = cam.project(p);
                    P2(x, y)
                })
                .collect();
            if on.is_empty() || on.iter().any(|q| !(q.0.is_finite() && q.1.is_finite())) {
                continue;
            }
            let all = on.iter().all(|q| inside(*q));
            let any = on.iter().any(|q| inside(*q)) || (crossing && on.chunks(2).any(|s| s.len() == 2 && touches(&[s[0], s[1], s[1]])));
            seen.insert(marks.id, (all, any));
        }
        seen.into_iter().filter(|(_, (all, any))| if crossing { *any } else { *all }).map(|(id, _)| id).collect()
    }

    /// The triangle of what `look` shows nearest the camera at pixel `at`, and how near (as `project` says): none where
    /// nothing is, or only what the section box cuts away.
    pub fn hit(&self, cam: &Camera, at: (f64, f64), look: &Look) -> Option<(f64, usize)> {
        let look = self.look_in_stories(look);
        let look = look.as_ref();

        match self.hit_near(cam, at, look) {
            Some(hit) => hit,
            None => self.hit_among(cam, at, look, 0..self.tris.len()),
        }
    }

    /// [`hit`](Self::hit) among every triangle: the twin tests hold the hierarchy's to.
    #[cfg(any(test, feature = "oracles"))]
    pub fn hit_every(&self, cam: &Camera, at: (f64, f64), look: &Look) -> Option<(f64, usize)> {
        let look = self.look_in_stories(look);
        let look = look.as_ref();

        self.hit_among(cam, at, look, 0..self.tris.len())
    }

    /// The nearest triangle at pixel `at` of `among`, in order, that `look` shows.
    fn hit_among(&self, cam: &Camera, at: (f64, f64), look: &Look, among: impl Iterator<Item = usize>) -> Option<(f64, usize)> {
        let mut best: Option<(f64, usize)> = None;
        let k = cam.projector();
        for i in among {
            if let Some(z) = self.covers((cam, &k), at, look, i)
                && best.is_none_or(|(d, j)| self.hit_depth(i, z) > self.hit_depth(j, d))
            {
                best = Some((z, i));
            }
        }
        best
    }

    /// How near the camera triangle `i` is at pixel `at`, where it covers it and `look` shows it there (none else): the test
    /// a pick makes of each triangle.
    fn covers(&self, (cam, k): (&Camera, &Projector), at: (f64, f64), look: &Look, i: usize) -> Option<f64> {
        self.depth_at(cam, &self.projected(k, look, i)?, at, look)
    }

    /// Triangle `i`'s corners as `k` projects them, where `look` shows it and it is no linked model's.
    fn projected(&self, k: &Projector, look: &Look, i: usize) -> Option<[(f64, f64, f64); 3]> {
        let t = self.tris.get(i).filter(|t| t.seen_in(look) && !crate::link::is_linked(t.owner))?;
        Some(t.p.map(|p| k.at(p)))
    }

    /// How near the camera the triangle whose corners project to `q` is at pixel `at`, where it covers it and `look` keeps
    /// what is there.
    fn depth_at(&self, cam: &Camera, q: &[(f64, f64, f64); 3], at: (f64, f64), look: &Look) -> Option<f64> {
        geom::depth_at(*q, at).filter(|z| kept(look, cam.at_depth(at, *z)))
    }

    /// The face of the model at pixel `at` through `cam`, of what `look` shows: where on it, which way it faces (toward the
    /// camera), whose it is, and its triangles: the element's triangles in that face, which two faces in one plane are two
    /// of. As a work plane is set on a surface.
    pub fn face_at(&self, cam: &Camera, at: (f64, f64), look: &Look) -> Option<Face> {
        let look = self.look_in_stories(look);
        let look = look.as_ref();

        // The first of as near ones, by element, as each scene's are.
        let owner = |scene: &Scene, i: usize| scene.tris.get(i).map(|t| t.owner);
        let mut found: Option<(f64, usize, &Scene)> = None;
        for part in self.parts(look) {
            if let Some((z, i)) = part.scene.hit(cam, at, &part.look)
                && found.is_none_or(|(d, j, scene)| z > d || z == d && owner(part.scene, i) < owner(scene, j))
            {
                found = Some((z, i, part.scene));
            }
        }
        let (z, i, scene) = found?;
        let t = scene.tris.get(i)?;
        let n = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
        let (back, ..) = cam.axes();
        let normal = if dot(n, back) < 0.0 { mul(n, -1.0) } else { n };
        let plane = scene.planes.get(i).copied();
        // A scene of no elements' runs (a bare one) is gone through whole.
        let run = scene.span(t.owner).map_or(0..scene.tris.len(), |s| s.at.clone());
        let tris = scene
            .tris
            .iter_from(run.start)
            .zip(scene.planes.get(run).unwrap_or_default())
            .filter(|(o, k)| o.owner == t.owner && o.face == t.face && Some(**k) == plane)
            .map(|(o, _)| o.p)
            .collect();
        Some(Face { at: cam.at_depth(at, z), normal, owner: t.owner, tris })
    }

    /// The corner of what `look` shows nearest pixel `at`, within `reach` pixels, that the camera sees (nothing nearer hides
    /// it): what a picked point snaps to, as a dimension's ends snap to corners in plan. A corner of a triangle in front at a
    /// pixel near it ([`seen_through`](Self::seen_through)), so what is behind the face in front is never weighed.
    pub fn corner_near(&self, cam: &Camera, at: (f64, f64), reach: f64, look: &Look) -> Option<P3> {
        self.corner_among(cam, at, reach, look, false)
    }

    /// [`corner_near`](Self::corner_near) among every triangle: the twin tests hold the hierarchy's to.
    #[cfg(any(test, feature = "oracles"))]
    pub fn corner_near_every(&self, cam: &Camera, at: (f64, f64), reach: f64, look: &Look) -> Option<P3> {
        self.corner_among(cam, at, reach, look, true)
    }

    /// [`corner_near`](Self::corner_near) among the corners of the triangles seen near the pixel, in order; `every`, seen
    /// through every triangle.
    fn corner_among(&self, cam: &Camera, at: (f64, f64), reach: f64, look: &Look, every: bool) -> Option<P3> {
        let look = self.look_in_stories(look);
        let look = look.as_ref();

        let k = cam.projector();
        // What lies under a patch, and the patch, by element as a scene holds them.
        let parts = self.parts(look);
        let mut seen: Vec<Tri> = Vec::new();
        for (part, own) in parts.iter().zip(Self::seen_through(&parts, cam, at, reach, every)) {
            seen.extend(own.into_iter().filter_map(|i| part.scene.tris.get(i)));
        }
        seen.sort_by_key(|t| t.owner);
        let mut near: Vec<(f64, P3)> = seen
            .into_iter()
            .filter(|t| t.seen_in(look) && !crate::link::is_linked(t.owner))
            .flat_map(|t| t.p)
            .filter_map(|p| {
                let (x, y, _) = k.at(p);
                let d = ((x - at.0).powi(2) + (y - at.1).powi(2)).sqrt();
                (d <= reach).then_some((d, p))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.dedup_by(|a, b| sub(a.1, b.1).iter().all(|v| v.abs() < TOL));
        // Seen where what's in front at its pixel is it, or no nearer than it: to a millimetre, and a little more for
        // the pixel's slant across a face seen edge on.
        near.into_iter().take(16).map(|(_, p)| p).find(|p| {
            let (x, y, z) = k.at(*p);
            let limit = z + 1.0 + 2.0 / cam.scale.max(1e-9);
            kept(look, *p) && parts.iter().all(|p| p.scene.unhidden((cam, &k), (x, y), &p.look, limit, every))
        })
    }

    /// Whether nothing `look` shows at pixel `at` is nearer the camera than `limit`: what sees a corner or an edge's point.
    /// `every`, looked for among every triangle.
    fn unhidden(&self, (cam, k): (&Camera, &Projector), at: (f64, f64), look: &Look, limit: f64, every: bool) -> bool {
        if !every && let Some(hidden) = self.hidden_near((cam, k), at, look, limit) {
            return !hidden;
        }
        let hit = if every { self.hit_among(cam, at, look, 0..self.tris.len()) } else { self.hit(cam, at, look) };
        hit.is_none_or(|(d, _)| d <= limit)
    }

    /// The edge of what `look` shows that passes nearest pixel `at`, within `reach` pixels, where the camera sees it: its
    /// ends, and its point nearest the pixel. What a dimension in a 3D view picks to measure square to.
    /// A side of a triangle in front at a pixel near it, as for [`corner_near`](Self::corner_near).
    pub fn edge_near(&self, cam: &Camera, at: (f64, f64), reach: f64, look: &Look) -> Option<([P3; 2], P3)> {
        self.edge_among(cam, at, reach, look, false)
    }

    /// [`edge_near`](Self::edge_near) among every edge: the twin tests hold the hierarchy's to.
    #[cfg(any(test, feature = "oracles"))]
    pub fn edge_near_every(&self, cam: &Camera, at: (f64, f64), reach: f64, look: &Look) -> Option<([P3; 2], P3)> {
        self.edge_among(cam, at, reach, look, true)
    }

    /// [`edge_near`](Self::edge_near) among the edges of the triangles seen near the pixel, in order; `every`, seen through
    /// every triangle.
    fn edge_among(&self, cam: &Camera, at: (f64, f64), reach: f64, look: &Look, every: bool) -> Option<([P3; 2], P3)> {
        let look = self.look_in_stories(look);
        let look = look.as_ref();

        let k = cam.projector();
        // What lies under a patch, and the patch.
        let parts = self.parts(look);
        let seen = Self::seen_through(&parts, cam, at, reach, every);
        let edges: Vec<(Tri, [P3; 2])> = match seen.as_slice() {
            [seen] => {
                self.edges_seen(cam, at, reach, seen, every).into_iter().filter_map(|(i, ends)| Some((self.tris.get(i)?, ends))).collect()
            }
            seen => Self::edges_through(&parts, cam, at, reach, seen, every),
        };
        let mut near: Vec<(f64, [P3; 2], P3)> = edges
            .into_iter()
            .filter(|(t, _)| t.seen_in(look) && !crate::link::is_linked(t.owner))
            .filter_map(|(_, [a, b])| {
                let [a, b] = k.line_in_front(a, b)?;
                let ((ax, ay, _), (bx, by, _)) = (k.at(a), k.at(b));
                let (dx, dy) = (bx - ax, by - ay);
                let l = dx * dx + dy * dy;
                let t = if l > 0.0 { (((at.0 - ax) * dx + (at.1 - ay) * dy) / l).clamp(0.0, 1.0) } else { 0.0 };
                let d = (ax + dx * t - at.0).hypot(ay + dy * t - at.1);
                (d.is_finite() && d <= reach).then(|| (d, [a, b], add(a, mul(sub(b, a), t))))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Seen where its point is: nothing nearer the camera there, as a corner is seen.
        near.into_iter().take(16).map(|(_, e, p)| (e, p)).find(|(_, p)| {
            let (x, y, z) = k.at(*p);
            let limit = z + 1.0 + 2.0 / cam.scale.max(1e-9);
            kept(look, *p) && parts.iter().all(|p| p.scene.unhidden((cam, &k), (x, y), &p.look, limit, every))
        })
    }

    pub fn level_heads(&self, cam: &Camera) -> Vec<LevelHead> {
        heads(&self.levels, cam)
    }

    /// The picture `cam` takes. Elements in `tints` show halfway to their tint, and their edges in it.
    pub fn render(&self, cam: &Camera, tints: &[(Id, Rgb)]) -> Image {
        self.render_in(cam, tints, &Look::default())
    }

    /// Like [`Scene::render`], dropping partial output when a background preview is no longer needed.
    pub fn render_cancellable(&self, cam: &Camera, tints: &[(Id, Rgb)], cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Image> {
        let image = self.picture_cancellable(cam, None, tints, &Look::default(), cancelled);
        (!cancelled()).then_some(image)
    }

    /// The picture `cam` takes of what `look` shows, in the colours it gives.
    pub fn render_in(&self, cam: &Camera, tints: &[(Id, Rgb)], look: &Look) -> Image {
        self.picture(cam, None, tints, look)
    }

    /// The picture `cam` takes of what `look` shows, at `scale` of the view's pixels. A [`PictureScale::Half`] picture is
    /// stretched over the view: its own pixels are half the view's on each axis, while its view coordinates stay the view's.
    pub fn render_in_scaled(&self, cam: &Camera, tints: &[(Id, Rgb)], look: &Look, scale: PictureScale) -> Image {
        self.picture_cancellable_scaled(cam, None, tints, look, scale, &|| false)
    }

    /// [`Scene::render_in_scaled`], with the points `detail` read of the scans' indexes drawn as theirs.
    pub fn render_detailed_scaled(&self, cam: &Camera, tints: &[(Id, Rgb)], look: &Look, detail: &Detail, scale: PictureScale) -> Image {
        let mut image = self.render_detailed(&scale.camera(cam), tints, look, detail);
        (image.view_width, image.view_height) = (cam.width.max(1), cam.height.max(1));
        image
    }

    /// A section's or an elevation's picture: what `clip` keeps, in hidden line (faces the paper's
    /// colour, edges dark), for the cut to be drawn over.
    pub fn cut(&self, cam: &Camera, clip: &Clip, tints: &[(Id, Rgb)]) -> Image {
        self.cut_in(cam, clip, tints, &Look::default())
    }

    /// A section's or an elevation's picture of what `look` shows.
    pub fn cut_in(&self, cam: &Camera, clip: &Clip, tints: &[(Id, Rgb)], look: &Look) -> Image {
        self.picture(cam, Some(clip), tints, look)
    }

    /// [`Scene::cut_in`], with the points `detail` read of the scans' indexes drawn as theirs.
    pub fn cut_detailed(&self, cam: &Camera, clip: &Clip, tints: &[(Id, Rgb)], look: &Look, detail: &Detail) -> Image {
        self.picture_with(cam, Some(clip), tints, look, &|| false, &detail.scans)
    }

    /// [`Scene::cut_detailed`], stopping with an empty picture once `cancelled`.
    pub(crate) fn cut_detailed_cancellable(
        &self,
        (cam, clip): (&Camera, &Clip),
        tints: &[(Id, Rgb)],
        look: &Look,
        cancelled: &(dyn Fn() -> bool + Sync),
        detail: &Detail,
    ) -> Image {
        self.picture_with(cam, Some(clip), tints, look, cancelled, &detail.scans)
    }

    fn has_mask(&self, t: &Tri) -> bool {
        self.skins.get(t.texture() as usize).and_then(Option::as_ref).is_some_and(Sampler::has_alpha)
    }

    /// The triangles `keep` takes, drawn into `into`'s depths and hits: the nearest at each pixel of a
    /// `size` picture through `cam`; with `front`, only where they are nearer than its depths. Where
    /// `lights` says how lit a triangle's corners are (a curve's), its pixels take the blend of the three.
    pub fn raster(
        &self,
        (cam, clip, cut): (&Camera, Option<&Clip>, Option<&Boxed>),
        (w, h): (usize, usize),
        keep: impl Fn(&Tri) -> bool,
        front: Option<&[f32]>,
        lights: &dyn Fn(usize) -> Option<[f64; 3]>,
        (depth, hit, lit): (&mut [f32], &mut [u32], &mut [f32]),
    ) {
        self.raster_cancellable((cam, clip, cut), (w, h), keep, front, lights, None, (depth, hit, lit), &|| false);
    }

    #[allow(clippy::too_many_arguments)]
    fn raster_cancellable(
        &self,
        (cam, clip, cut): (&Camera, Option<&Clip>, Option<&Boxed>),
        (w, h): (usize, usize),
        keep: impl Fn(&Tri) -> bool,
        front: Option<&[f32]>,
        lights: &dyn Fn(usize) -> Option<[f64; 3]>,
        opacity: Option<&(dyn Fn(usize, usize, f32) -> u8 + Sync)>,
        (depth, hit, lit): (&mut [f32], &mut [u32], &mut [f32]),
        cancelled: &(dyn Fn() -> bool + Sync),
    ) {
        // Project once, then bin in stable triangle order. Each job owns disjoint rows:
        // no locks, atomic depth writes, duplicate framebuffers, or depth-tie races.
        const ROWS: usize = RASTER_ROWS;
        let project = cam.projector();
        // A batch of triangles at a time, in their order, so what is projected is never all a big scene's: a pixel keeps the
        // first of those as near, and the batches come in order, so the picture is the one a single batch makes.
        const BATCH: usize = 1 << 20;
        let mut tris: Vec<Projected> = Vec::new();
        let mut bins: Vec<Vec<usize>> = vec![Vec::new(); h.div_ceil(ROWS)];
        let mut all = self.tris.iter().enumerate();
        let mut more = true;
        while more {
            tris.clear();
            bins.iter_mut().for_each(Vec::clear);
            more = false;
            for (i, t) in all.by_ref() {
                if i % 256 == 0 && cancelled() {
                    return;
                }
                if !keep(&t) || cut.is_some_and(|k| k.misses(&t)) {
                    continue;
                }
                // In perspective, what is in front of the eye: a triangle, or the one or two its near part makes.
                let (parts, count) = project.in_front(&t.p);
                let lit = lights(i);
                for part in parts.iter().take(count) {
                    let [a, b, c] = weighed(&t.p, part).map(|p| project.at(p));
                    let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
                    if area.is_nan() || area.abs() <= 1e-12 {
                        continue;
                    }
                    let (x0, x1) = (a.0.min(b.0).min(c.0), a.0.max(b.0).max(c.0));
                    let (y0, y1) = (a.1.min(b.1).min(c.1), a.1.max(b.1).max(c.1));
                    if !(x1 >= 0.0 && x0 < w as f64 && y1 >= 0.0 && y0 < h as f64) {
                        continue;
                    }
                    let x = (x0.max(0.0) as usize, x1.min(w as f64 - 1.0) as usize);
                    let y = (y0.max(0.0) as usize, y1.min(h as f64 - 1.0) as usize);
                    let corners = lit.map(|l| part.map(|w| w[0] * l[0] + w[1] * l[1] + w[2] * l[2]));
                    let n = tris.len();
                    let masked = opacity.is_some() && self.has_mask(&t);
                    tris.push(Projected { id: i as u32, masked, lining: t.face == Some(lining::FACE), p: [a, b, c], area, x, y, corners });
                    for bin in bins.iter_mut().take(y.1 / ROWS + 1).skip(y.0 / ROWS) {
                        bin.push(n);
                    }
                }
                if tris.len() >= BATCH {
                    more = true;
                    break;
                }
            }
            if cancelled() {
                return;
            }
            self.raster_batch(&tris, &bins, (clip, cut), (w, h), front, opacity, (&mut *depth, &mut *hit, &mut *lit), cancelled);
        }
    }

    /// The triangles of a batch [`Scene::raster_cancellable`] projected and binned, drawn into the picture.
    #[allow(clippy::too_many_arguments)]
    fn raster_batch(
        &self,
        tris: &[Projected],
        bins: &[Vec<usize>],
        (clip, cut): (Option<&Clip>, Option<&Boxed>),
        (w, h): (usize, usize),
        front: Option<&[f32]>,
        opacity: Option<&(dyn Fn(usize, usize, f32) -> u8 + Sync)>,
        (depth, hit, lit): (&mut [f32], &mut [u32], &mut [f32]),
        cancelled: &(dyn Fn() -> bool + Sync),
    ) {
        const ROWS: usize = RASTER_ROWS;
        let stripe = |band: usize, (depth, hit, lit): (&mut [f32], &mut [u32], &mut [f32])| {
            let first = band * ROWS;
            let end = (first + ROWS).min(h);
            for &i in &bins[band] {
                if cancelled() {
                    return;
                }
                let t = &tris[i];
                let [a, b, c] = t.p;
                for py in t.y.0.max(first)..=t.y.1.min(end - 1) {
                    for px in t.x.0..=t.x.1 {
                        let (x, y) = (px as f64 + 0.5, py as f64 + 0.5);
                        let wa = ((b.0 - x) * (c.1 - y) - (b.1 - y) * (c.0 - x)) / t.area;
                        let wb = ((c.0 - x) * (a.1 - y) - (c.1 - y) * (a.0 - x)) / t.area;
                        let wc = 1.0 - wa - wb;
                        if wa < -1e-9 || wb < -1e-9 || wc < -1e-9 {
                            continue;
                        }
                        let z = wa * a.2 + wb * b.2 + wc * c.2;
                        if clip.is_some_and(|k| {
                            z > k.near || k.far.is_some_and(|f| z < k.near - f) || x < k.x.0 || x > k.x.1 || y < k.y.0 || y > k.y.1
                        }) || cut.is_some_and(|k| !k.keeps(x, y, z))
                        {
                            continue;
                        }
                        let z = lining::display_depth(z, t.lining);
                        let global = py * w + px;
                        if front.is_some_and(|f| f.get(global).is_some_and(|d| z <= *d)) {
                            continue;
                        }
                        let k = (py - first) * w + px;
                        if let (Some(d), Some(s)) = (depth.get_mut(k), hit.get_mut(k))
                            && z > *d
                        {
                            // Opaque texels write ordinary depth. Fractional coverage
                            // goes to the nearer transparent pass. Holes write neither.
                            if t.masked
                                && let Some(sample) = opacity
                            {
                                let alpha = sample(t.id as usize, global, z);
                                if alpha == 0 || (front.is_none() && alpha < 255) {
                                    continue;
                                }
                            }
                            (*d, *s) = (z, t.id);
                            if let (Some([ka, kb, kc]), Some(slot)) = (t.corners, lit.get_mut(k)) {
                                *slot = (wa * ka + wb * kb + wc * kc) as f32;
                            }
                        }
                    }
                }
            }
        };
        // A persistent bounded pool; keep CPU capacity for input, autosave and the OS.
        // If threads cannot be created (including restricted targets), render sequentially.
        let pool = (w * h >= POOL_PIXELS && tris.len() >= 32 && h > ROWS).then(render_pool).flatten();
        let size = w * ROWS;
        if let Some(pool) = pool {
            use rayon::prelude::*;
            pool.install(|| {
                depth
                    .par_chunks_mut(size)
                    .zip(hit.par_chunks_mut(size))
                    .zip(lit.par_chunks_mut(size))
                    .enumerate()
                    .for_each(|(i, ((d, h), l))| stripe(i, (d, h, l)))
            });
        } else {
            for (i, ((d, h), l)) in depth.chunks_mut(size).zip(hit.chunks_mut(size)).zip(lit.chunks_mut(size)).enumerate() {
                stripe(i, (d, h, l));
            }
        }
    }

    #[cfg(any(test, feature = "oracles"))]
    pub fn raster_reference(
        &self,
        (cam, clip, cut): (&Camera, Option<&Clip>, Option<&Boxed>),
        (w, h): (usize, usize),
        keep: impl Fn(&Tri) -> bool,
        front: Option<&[f32]>,
        lights: &dyn Fn(usize) -> Option<[f64; 3]>,
        (depth, hit, lit): (&mut [f32], &mut [u32], &mut [f32]),
    ) {
        for (i, t) in self.tris.iter().enumerate() {
            if !keep(&t) || cut.is_some_and(|k| k.misses(&t)) {
                continue;
            }
            let [a, b, c] = t.p.map(|p| cam.project(p));
            let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
            // Edge-on (or not a number): nothing to fill.
            if area.is_nan() || area.abs() <= 1e-12 {
                continue;
            }
            let (x0, x1) = (a.0.min(b.0).min(c.0), a.0.max(b.0).max(c.0));
            let (y0, y1) = (a.1.min(b.1).min(c.1), a.1.max(b.1).max(c.1));
            if !(x1 >= 0.0 && x0 < w as f64 && y1 >= 0.0 && y0 < h as f64) {
                continue;
            }
            let corners = lights(i);
            for py in y0.max(0.0) as usize..=y1.min(h as f64 - 1.0) as usize {
                for px in x0.max(0.0) as usize..=x1.min(w as f64 - 1.0) as usize {
                    let (x, y) = (px as f64 + 0.5, py as f64 + 0.5);
                    // Barycentric weights; a hair's tolerance so neighbours leave no gap between them.
                    let wa = ((b.0 - x) * (c.1 - y) - (b.1 - y) * (c.0 - x)) / area;
                    let wb = ((c.0 - x) * (a.1 - y) - (c.1 - y) * (a.0 - x)) / area;
                    let wc = 1.0 - wa - wb;
                    if wa < -1e-9 || wb < -1e-9 || wc < -1e-9 {
                        continue;
                    }
                    let z = wa * a.2 + wb * b.2 + wc * c.2;
                    if clip.is_some_and(|k| {
                        z > k.near || k.far.is_some_and(|f| z < k.near - f) || x < k.x.0 || x > k.x.1 || y < k.y.0 || y > k.y.1
                    }) || cut.is_some_and(|k| !k.keeps(x, y, z))
                    {
                        continue;
                    }
                    let z = lining::display_depth(z, t.face == Some(lining::FACE));
                    let k = py * w + px;
                    if front.is_some_and(|f| f.get(k).is_some_and(|d| z <= *d)) {
                        continue;
                    }
                    if let (Some(d), Some(s)) = (depth.get_mut(k), hit.get_mut(k))
                        && z > *d
                    {
                        (*d, *s) = (z, i as u32);
                        if let (Some([ka, kb, kc]), Some(slot)) = (corners, lit.get_mut(k)) {
                            *slot = (wa * ka + wb * kb + wc * kc) as f32;
                        }
                    }
                }
            }
        }
    }

    /// The edges of the model's surfaces: where two meet at an angle (not one face, nor one curve, nor one plane) and where one
    /// ends, each as the triangle it is an edge of and its ends, in the order of their triangles.
    pub fn edges(&self) -> &[(usize, [P3; 2])] {
        self.edges_cancellable(&|| false).unwrap_or_default()
    }

    /// [`edges`](Self::edges), abandoned for a superseded view: none then, and nothing kept, so the next to ask finds them.
    pub fn edges_cancellable(&self, cancelled: &dyn Fn() -> bool) -> Option<&[(usize, [P3; 2])]> {
        if let Some(edges) = self.edges.get() {
            return Some(edges);
        }
        if cancelled() {
            return None;
        }
        // Each triangle's sides by their corners to a micron, as `facets` names them, sorted: a side's triangles lie together, in
        // the triangles' order. A list and not a map, which on a large model is most of a wireframe's wait and many times the room.
        let corner = |t: &Tri, k: usize| t.p.get(k % 3).copied().unwrap_or_default();
        let q = |p: P3| p.map(|x| (x * 1e3).round() as i64);
        let mut sides: Vec<([i64; 3], [i64; 3], usize)> = Vec::with_capacity(self.tris.len().saturating_mul(3));
        for (i, t) in self.tris.iter().enumerate() {
            if i % 8192 == 0 && cancelled() {
                return None;
            }
            for k in 0..3 {
                let (qa, qb) = (q(corner(&t, k)), q(corner(&t, k + 1)));
                if qa != qb {
                    sides.push((qa.min(qb), qa.max(qb), i * 3 + k));
                }
            }
        }
        if cancelled() {
            return None;
        }
        let pool = (sides.len() >= 1 << 16).then(render_pool).flatten();
        match pool {
            Some(pool) => {
                use rayon::prelude::*;
                pool.install(|| sides.par_sort_unstable());
            }
            None => sides.sort_unstable(),
        }
        if cancelled() {
            return None;
        }
        let plane = |side: usize| self.planes.get(side / 3).copied();
        let mut edges: Vec<(usize, [P3; 2])> = sides
            .chunk_by(|a, b| (a.0, a.1) == (b.0, b.1))
            .filter(|on| !matches!(on, [x, y] if plane(x.2) == plane(y.2)))
            .filter_map(|on| {
                let (i, k) = (on.first()?.2 / 3, on.first()?.2 % 3);
                let t = self.tris.get(i)?;
                Some((i, [corner(&t, k), corner(&t, k + 1)]))
            })
            .collect();
        drop(sides);
        if cancelled() {
            return None;
        }
        let order =
            |x: &(usize, [P3; 2]), y: &(usize, [P3; 2])| x.0.cmp(&y.0).then(x.1.partial_cmp(&y.1).unwrap_or(std::cmp::Ordering::Equal));
        match pool {
            Some(pool) => {
                use rayon::prelude::*;
                pool.install(|| edges.par_sort_by(order));
            }
            None => edges.sort_by(order),
        }
        Some(self.edges.get_or_init(|| edges))
    }

    /// The picture `cam` takes in wireframe: paper, and every edge of what `look` shows, in the colour it gives them (a
    /// tinted element's in its tint, over the rest). A pixel within two of a line picks the element the line is of.
    fn wireframe(&self, cam: &Camera, tints: &[(Id, Rgb)], look: &Look, cancelled: &(dyn Fn() -> bool + Sync)) -> Image {
        let (w, h) = (cam.width.clamp(1, MAX_SIDE) as usize, cam.height.clamp(1, MAX_SIDE) as usize);
        let tints: BTreeMap<Id, Rgb> = tints.iter().copied().collect();
        // Each line as it is drawn, in the order the edges come: its element, its colour and its ends in the picture.
        let mut strokes: Vec<(u32, Rgb, P2, P2)> = Vec::new();
        for tinted in [false, true] {
            for (n, &(i, [a, b])) in self.edges().iter().enumerate() {
                if n % 4096 == 0 && cancelled() {
                    return Image::empty();
                }
                let Some(t) = self.tris.get(i).filter(|t| t.seen_in(look) && tints.contains_key(&t.owner) == tinted) else {
                    continue;
                };
                let color = tints.get(&t.owner).copied().unwrap_or_else(|| t.edge(look, EDGE));
                if let Some((p, q, _, _)) = wire_line(cam, look.section_box(), [a, b], (w, h)) {
                    strokes.push((i as u32, color, p, q));
                }
            }
        }
        let mut rgba = vec![255u8; w * h * 4];
        let mut hit = vec![u32::MAX; w * h];
        // Each band draws every line in order and keeps only its own rows: no two bands share a pixel, and the order within a
        // band is the serial one.
        const ROWS: usize = 32;
        let band = |first: usize, rgba: &mut [u8], hit: &mut [u32]| {
            let end = (first + ROWS).min(h);
            for &(i, Rgb(r, g, bl), p, q) in &strokes {
                for (x, y) in wire_pixels(p, q) {
                    for (dx, dy) in (-2..=2).flat_map(|dx| (-2..=2).map(move |dy| (dx, dy))) {
                        let (px, py) = (x + dx, y + dy);
                        if (0..w as i64).contains(&px) && py >= first as i64 && py < end as i64 {
                            let at = (py as usize - first) * w + px as usize;
                            if let Some(slot) = hit.get_mut(at) {
                                *slot = i;
                            }
                            if (dx, dy) == (0, 0)
                                && let Some(px) = rgba.get_mut(4 * at..4 * at + 3)
                            {
                                px.copy_from_slice(&[r, g, bl]);
                            }
                        }
                    }
                }
            }
        };
        let size = w * ROWS;
        if let Some(pool) = (w * h >= POOL_PIXELS && !strokes.is_empty() && h > ROWS).then(render_pool).flatten() {
            use rayon::prelude::*;
            pool.install(|| {
                rgba.par_chunks_mut(4 * size).zip(hit.par_chunks_mut(size)).enumerate().for_each(|(i, (r, h))| {
                    if !cancelled() {
                        band(i * ROWS, r, h);
                    }
                })
            });
        } else {
            for (i, (r, h)) in rgba.chunks_mut(4 * size).zip(hit.chunks_mut(size)).enumerate() {
                band(i * ROWS, r, h);
            }
        }
        if cancelled() {
            return Image::empty();
        }
        Image {
            width: w as u32,
            height: h as u32,
            view_width: w as u32,
            view_height: h as u32,
            rgba,
            hit: Arc::new(hit),
            depth: Arc::new(Vec::new()),
            owners: Arc::new(self.tris.iter().map(|t| t.owner).collect()),
            faces: Arc::clone(&self.faces),
            section_paint: None,
        }
    }

    /// The points of the scans `keep` takes that `clip` keeps, drawn into `depth` and `hit` as dots [`DOT`] wide where they are
    /// nearer than what is there, no more than [`DRAWN`] of them (and all of `more`, what was read of their indexes); each
    /// pixel's colour, which is none where no scan is kept.
    fn dots(
        &self,
        (cam, clip, cut): (&Camera, Option<&Clip>, Option<&Boxed>),
        (w, h): (usize, usize),
        keep: impl Fn(&Scan) -> bool,
        (plain, look, more): (bool, &Look, &[Scan]),
        (depth, hit): (&mut [f32], &mut [u32]),
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Vec<Rgb> {
        let kept: Vec<(usize, &Scan)> = self.scans.iter().enumerate().filter(|(_, s)| keep(s)).collect();
        if kept.is_empty() {
            return Vec::new();
        }
        let mut dots = vec![PAPER; w * h];
        let step = every(kept.iter().map(|(_, s)| s.points.len()).sum());
        // The points read of the scans' indexes, each as its scan's: all of them, the selection having kept them few enough.
        let more = more.iter().filter_map(|m| kept.iter().find(|(_, s)| s.owner == m.owner).map(|(n, _)| (*n, m, 1)));
        let all: Vec<(usize, &Scan, usize)> = kept.iter().map(|(n, s)| (*n, *s, step)).chain(more).collect();
        // Every point at once, side by side, as a compute shader draws them (Schütz, Kerbl and Wimmer, 2022): each writes
        // its nearness, its colour and its scan's slot into one 64-bit number at each pixel of its dot, and the least number
        // (the nearest point; between two as near, the same one every time) stays. Then the points nearer than the surfaces.
        let nearest = raster_points(&all, (cam, clip, cut), (w, h), (plain, look), cancelled);
        for (k, key) in nearest.into_iter().enumerate() {
            let Some((z, colour, n)) = unkey(key) else { continue };
            if let (Some(d), Some(s), Some(c)) = (depth.get_mut(k), hit.get_mut(k), dots.get_mut(k))
                && z > *d
            {
                (*d, *s, *c) = (z, (self.tris.len() + n) as u32, colour);
            }
        }
        dots
    }

    fn picture(&self, cam: &Camera, clip: Option<&Clip>, tints: &[(Id, Rgb)], look: &Look) -> Image {
        self.picture_cancellable(cam, clip, tints, look, &|| false)
    }

    /// [`picture_cancellable`](Self::picture_cancellable) at `scale` of the view's pixels: a [`PictureScale::Half`] picture
    /// keeps the view's logical size in [`Image::view_width`] and [`Image::view_height`], so picking in view pixels maps to
    /// its own.
    pub fn picture_cancellable_scaled(
        &self,
        cam: &Camera,
        clip: Option<&Clip>,
        tints: &[(Id, Rgb)],
        look: &Look,
        scale: PictureScale,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Image {
        let (view_width, view_height) = (cam.width.max(1), cam.height.max(1));
        let scaled = scale.camera(cam);
        let mut image = self.picture_cancellable(&scaled, clip, tints, look, cancelled);
        if cancelled() {
            return Image::empty();
        }
        image.view_width = view_width;
        image.view_height = view_height;
        image
    }

    pub fn picture_cancellable(
        &self,
        cam: &Camera,
        clip: Option<&Clip>,
        tints: &[(Id, Rgb)],
        look: &Look,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Image {
        self.picture_with(cam, clip, tints, look, cancelled, &[])
    }

    /// The picture `cam` takes of what `look` shows, with the points `detail` read of the scans' indexes
    /// ([`scan_detail`]) drawn as theirs.
    pub fn render_detailed(&self, cam: &Camera, tints: &[(Id, Rgb)], look: &Look, detail: &Detail) -> Image {
        self.picture_with(cam, None, tints, look, &|| false, &detail.scans)
    }

    fn picture_with(
        &self,
        cam: &Camera,
        clip: Option<&Clip>,
        tints: &[(Id, Rgb)],
        look: &Look,
        cancelled: &(dyn Fn() -> bool + Sync),
        more: &[Scan],
    ) -> Image {
        if cancelled() {
            return Image::empty();
        }
        let look = self.look_in_stories(look);
        let look = look.as_ref();
        // A section's picture is hidden line, whatever the view says.
        let style = if clip.is_some() { VisualStyle::HiddenLine } else { look.style() };
        if style == VisualStyle::Wireframe {
            return self.wireframe(cam, tints, look, cancelled);
        }
        let flat = style != VisualStyle::Shaded;
        let plain = look.is_plain();
        let (w, h) = (cam.width.clamp(1, MAX_SIDE) as usize, cam.height.clamp(1, MAX_SIDE) as usize);
        let (back, _, _) = cam.axes();
        // The side of a face the camera sees: in perspective, the side the eye is on.
        let eye = cam.eye();
        let toward = |p: P3| eye.map_or(back, |e| sub(e, p));
        // In model space, matching the GPU and the shadow projection.
        let light = look.sun.direction();
        let illumination = Lighting::new(look);
        let lit = |n: P3| dot(n, light).max(0.0);
        let paint = |color: Rgb, k: f64| {
            let c = |v: u8| (f64::from(v) * k).round() as u8;
            Rgb(c(color.0), c(color.1), c(color.2))
        };
        // The colour a surface is shaded in: the view's, unless it gives none.
        let colour = |t: &Tri| if plain { t.color } else { t.surface(look) };
        // A curve's corners are lit by their own normals, and its pixels take the blend of the three;
        // the faces of a section are paper.
        let smooth: &[Option<Arc<[P3; 3]>>] = if flat { &[] } else { &self.smooth };
        // How lit each corner of a curve is: its normals turned to the viewer as its face is.
        let corner_light = |i: usize| {
            let (t, n) = (self.tris.get(i)?, smooth.get(i)?.as_deref()?);
            let face = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
            Some(n.map(|n| lit(if dot(face, toward(t.p[0])) < 0.0 { mul(n, -1.0) } else { n })))
        };
        // What the view sees through is drawn over what lies behind it, after the opaque surfaces: the
        // nearest of them at each pixel, where nothing opaque is nearer. (Not in a section's hidden line.)
        // A textured triangle's colour at pixel `k`, where its surface lies `z` toward the camera: the texture at that point of
        // its plane, for a pixel's width of it. None for any other, or where the view colours it its own way, or in a section.
        let texturing = !flat && self.skins.iter().any(Option::is_some);
        let projector = cam.projector();
        let textured = |t: usize, k: usize, z: f32| -> Option<(Rgb, u8)> {
            if !texturing {
                return None;
            }
            let tri = self.tris.get(t)?;
            let sampler = self.skins.get(tri.texture() as usize)?.as_ref()?;
            if !plain && colour(&tri) != tri.color {
                return None;
            }
            let (x, y) = ((k % w) as f64 + 0.5, (k / w) as f64 + 0.5);
            let at = cam.point_at((x, y), f64::from(z));
            let foot = 1.0 / projector.px_per_mm(projector.ahead(at));
            if !self.mappings.is_empty()
                && let Some(color) = self.mappings.at(t, &tri, at, sampler, foot)
            {
                return Some(color);
            }
            let [ox, oy, turn] = self.frames.get(&tri.owner).copied().unwrap_or([0.0, 0.0, 0.0]);
            let [across, up, n] = basis(&tri, turn);
            // A ground's pattern starts where a plan's does; a wall's or a roof's is anchored to the world.
            let p = if n[2] > PAVED { [at[0] - ox, at[1] - oy, at[2]] } else { at };
            Some(sampler.sample(dot(p, across), dot(p, up), foot))
        };
        let masked = !flat && self.skins.iter().flatten().any(Sampler::has_alpha);
        let sample = |i, k, z| textured(i, k, z).map_or(255, |(_, a)| a);
        let opacity = masked.then_some(&sample as &(dyn Fn(usize, usize, f32) -> u8 + Sync));
        let see_through = |t: &Tri| !flat && (t.alpha(look) > 0 || masked && self.has_mask(t) && colour(t) == t.color);
        let shown = |t: &Tri| {
            ((plain || t.seen_in(look)) && look.forms_show(t.vis, false))
                && (clip.is_some() || !look.wire(t.owner))
                && !(clip.is_some() && self.masses.contains(&t.owner))
        };
        let mut depth = vec![f32::NEG_INFINITY; w * h];
        let mut hit = vec![u32::MAX; w * h];
        let mut curve_lit = vec![0.0; w * h];
        let opaque = |t: &Tri| shown(t) && (flat || t.alpha(look) == 0);
        // A 3D view's section box keeps what lies inside it; a section has its own clip.
        let cut = look.section_box().filter(|_| clip.is_none()).map(|b| Boxed::new(cam, b));
        let cut = cut.as_ref();
        self.raster_cancellable(
            (cam, clip, cut),
            (w, h),
            opaque,
            None,
            &corner_light,
            opacity,
            (&mut depth, &mut hit, &mut curve_lit),
            cancelled,
        );
        if cancelled() {
            return Image::empty();
        }
        // The view's edges, silhouettes and ambient shadows, from the opaque surfaces' depths before a scan's dots are in them;
        // a section's picture draws as ever. Hidden Line draws its edges whatever the view says.
        let display = if clip.is_some() { DisplayOptions::default() } else { look.display() };
        let shadows = display.ambient_shadows.then(|| ambient(&depth, (w, h), cam, cancelled));
        let solar = if look.sun.enabled() {
            let camera = cam.projector();
            document::sun::Map::new(self, look, &camera, cancelled).map(|map| {
                let mut mask = vec![false; w * h];
                for (i, &z) in depth.iter().enumerate() {
                    if i % 4096 == 0 && cancelled() {
                        break;
                    }
                    if z.is_finite() && self.tris.receives_shadow(hit[i] as usize) {
                        let p = [(i % w) as f64 + 0.5, (i / w) as f64 + 0.5, f64::from(z)];
                        mask[i] = map.occluded(document::sun::unproject(&camera, p));
                    }
                }
                mask
            })
        } else {
            None
        };
        let planes = self.display_planes(look);
        let outlined = (display.silhouette > 0).then(|| {
            let plane = |k: usize| hit.get(k).and_then(|t| planes.get(*t as usize)).map(|p| *p as usize);
            outlines(&depth, &plane, (w, h), cam, display.silhouette.min(MAX_SILHOUETTE), cancelled)
        });
        if cancelled() {
            return Image::empty();
        }
        let edges = display.edges || flat;
        // The scans' points, each a dot in its colour where nothing opaque is nearer; in a section's picture, those between its
        // line and its far clip. A pixel a point shows holds its scan's slot, after the triangles', and the point's colour.
        let first = self.tris.len();
        // A scan the view sees through is drawn as a surface seen through is, after the rest (not in a section's hidden line).
        let veiled = |s: &Scan| !flat && s.alpha(plain, look) > 0;
        let scan_shown = |s: &Scan| plain || look.shows(s.owner);
        let opaque_scans = |s: &Scan| scan_shown(s) && !veiled(s);
        let mut dots = self.dots((cam, clip, cut), (w, h), opaque_scans, (plain, look, more), (&mut depth, &mut hit), cancelled);
        if cancelled() {
            return Image::empty();
        }
        // Eye-dome lighting: each point darkened by how far it lies behind its neighbours on the screen.
        if display.eye_dome && !dots.is_empty() {
            let dome = eye_dome(&depth, (w, h), cam.eye_distance(), 10.0 * w as f64 / cam.scale.max(1e-9));
            for (k, c) in dots.iter_mut().enumerate() {
                if hit.get(k).is_some_and(|&t| t as usize >= first && t != u32::MAX)
                    && let Some(&l) = dome.get(k)
                {
                    *c = Rgb((f32::from(c.0) * l) as u8, (f32::from(c.1) * l) as u8, (f32::from(c.2) * l) as u8);
                }
            }
        }
        // Only a picture with something in it to see through needs the second pass, and its buffers.
        let through_surfaces = self.tris.par_any_unplaced(|t| shown(&t) && see_through(&t));
        let through_scans = self.scans.iter().any(|s| scan_shown(s) && veiled(s));
        let through_any = through_surfaces || through_scans;
        let (mut seen, mut seen_lit, mut near) = (Vec::new(), Vec::new(), Vec::new());
        if through_any {
            near = vec![f32::NEG_INFINITY; w * h];
            (seen, seen_lit) = (vec![u32::MAX; w * h], vec![0.0; w * h]);
        }
        if through_surfaces {
            let clear = |t: &Tri| shown(t) && see_through(t);
            self.raster_cancellable(
                (cam, clip, cut),
                (w, h),
                clear,
                Some(&depth),
                &corner_light,
                opacity,
                (&mut near, &mut seen, &mut seen_lit),
                cancelled,
            );
        }
        // The points of the scans seen through, where nearer than what is opaque and than the surface seen through there: the
        // nearest of those holds the pixel, its scan's slot in `seen` and its colour in `veil`.
        let mut veil = Vec::new();
        if through_scans {
            let mut z: Vec<f32> = depth.iter().zip(&near).map(|(a, b)| a.max(*b)).collect();
            let mut slot = vec![u32::MAX; w * h];
            let veils = |s: &Scan| scan_shown(s) && veiled(s);
            veil = self.dots((cam, clip, cut), (w, h), veils, (plain, look, more), (&mut z, &mut slot), cancelled);
            for (k, s) in slot.iter().enumerate() {
                if *s != u32::MAX
                    && let (Some(seen), Some(near), Some(z)) = (seen.get_mut(k), near.get_mut(k), z.get(k))
                {
                    (*seen, *near) = (*s, *z);
                }
            }
        }
        // Resolve incidence only on visible pixels of planar faces.
        let lit_of = |t: &Tri| {
            let n = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
            lit(if dot(n, toward(t.p[0])) < 0.0 { mul(n, -1.0) } else { n })
        };
        // What triangle `t` shows at pixel `k`, whose surface is `depths` there: a curve's, the blend of its corners' lighting; a
        // flat face's, its own shade; a texture's colour lit as the face is.
        let shaded = |t: usize, k: usize, curve: &[f32], depths: &[f32]| {
            let tri = self.tris.get(t)?;
            let corners = curve.get(k).filter(|_| smooth.get(t).is_some_and(Option::is_some));
            let skin = textured(t, k, depths.get(k).copied().unwrap_or_default());
            let alpha = skin.map_or(255, |(_, a)| a);
            let rgb = if flat {
                PAPER
            } else {
                let base = colour(&tri);
                let response = self.response(&tri, base);
                let incidence = corners.map_or_else(|| lit_of(&tri), |l| f64::from(*l));
                illumination.reflected(response).shade(skin.map_or(base, |(rgb, _)| rgb), incidence)
            };
            Some((rgb, alpha))
        };
        let tints: BTreeMap<Id, Rgb> = tints.iter().copied().collect();
        let tri = |k: usize| hit.get(k).map(|&t| t as usize).filter(|t| *t < self.tris.len());
        let through = |k: usize| seen.get(k).map(|&t| t as usize).filter(|t| *t < self.tris.len());
        // Compare the nearest visible pane on either side. Its facing
        // changes at the rim of a thick leaf, but its identity does not.
        // The background is a boundary too, including below a glass door.
        let pane_edge = |k: usize| {
            let at = through(k);
            let pane = |i: usize| self.tris.get(i).filter(|t| t.pane() != 0);
            let between = |n| {
                let next = through(n);
                if at == next {
                    return None;
                }
                let (a, b) = (at.and_then(pane), next.and_then(pane));
                if matches!((&a, &b), (Some(a), Some(b)) if (a.owner, a.pane()) == (b.owner, b.pane())) {
                    return None;
                }
                a.or(b)
            };
            if k % w + 1 < w
                && let Some(t) = between(k + 1)
            {
                return Some(t);
            }
            if k + w < w * h { between(k + w) } else { None }
        };
        let plane = |k: usize| tri(k).and_then(|t| planes.get(t)).map(|p| *p as usize);
        // The scan a point at pixel `k` is of, and its colour.
        let dot = |k: usize| {
            let scan = self.scans.get((*hit.get(k)? as usize).checked_sub(first)?)?;
            Some((scan.owner, *dots.get(k)?))
        };
        // The point of a scan seen through at pixel `k`: its colour, its scan, and how much of what is behind it shows.
        let veiled_at = |k: usize| {
            let scan = self.scans.get((*seen.get(k)? as usize).checked_sub(first)?)?;
            Some(((*veil.get(k)?, 255), scan.owner, scan.alpha(plain, look)))
        };
        let pixel = |k: usize, tints: &BTreeMap<Id, Rgb>| {
            // A surface's edge is where it meets another surface or nothing; a point is not one.
            let outline = outlined.as_ref().is_some_and(|o| o.get(k) == Some(&true));
            let edge = dot(k).is_none() && (outline || (edges && edge_at(k, (w, h), &plane, &|n| dot(n).is_some())));
            let owner_at = |k: usize| tri(k).and_then(|t| self.tris.get(t)).map(|t| t.owner);
            let tint = owner_at(k).and_then(|o| tints.get(&o));
            // An edge is drawn in the colour the view gives the edges of what it bounds.
            let edge_of =
                || [k, k + 1, k + w].into_iter().find_map(|k| tri(k).and_then(|t| self.tris.get(t))).map_or(EDGE, |t| t.edge(look, EDGE));
            let c = match (edge, dot(k), tri(k).and_then(|t| shaded(t, k, &curve_lit, &depth))) {
                (_, Some((owner, c)), _) => tints.get(&owner).map_or(c, |t| mix(c, *t)),
                (true, ..) => tint.copied().unwrap_or_else(edge_of),
                (false, _, Some((s, _))) => {
                    let s = shadows.as_ref().and_then(|v| v.get(k)).map_or(s, |l| paint(s, f64::from(*l)));
                    let s = match &solar {
                        Some(mask) if mask[k] => {
                            let border = look.sun.contours
                                && (!k.is_multiple_of(w) && !mask[k - 1]
                                    || k % w + 1 < w && !mask[k + 1]
                                    || k >= w && !mask[k - w]
                                    || k + w < w * h && !mask[k + w]);
                            if border { EDGE } else { paint(s, 1. - f64::from(look.sun.strength) / 100.) }
                        }
                        _ => s,
                    };
                    tint.map_or(s, |c| mix(s, *c))
                }
                (false, _, None) => PAPER,
            };
            if edges
                && through_surfaces
                && let Some(t) = pane_edge(k)
            {
                let edge = tints.get(&t.owner).copied().unwrap_or_else(|| t.edge(look, EDGE));
                return [edge.0, edge.1, edge.2, 255];
            }
            // Over it, the nearest surface seen through, as much of it as the view lets show (and a
            // tinted one always a little, or selecting it would show nothing).
            let c = match through(k)
                .and_then(|t| Some((shaded(t, k, &seen_lit, &near)?, self.tris.get(t)?.owner, self.tris.get(t)?.alpha(look))))
                .or_else(|| veiled_at(k))
            {
                Some(((s, coverage), owner, alpha)) => {
                    let tint = tints.get(&owner);
                    let weight = 1.0 - f64::from(alpha) / 100.0;
                    let weight = if tint.is_some() { weight.max(0.35) } else { weight };
                    blend(c, tint.map_or(s, |c| mix(s, *c)), weight * f64::from(coverage) / 255.0)
                }
                None => c,
            };
            [c.0, c.1, c.2, 255]
        };
        let mut rgba = vec![0; w * h * 4];
        let fill = |offset: usize, bytes: &mut [u8]| {
            if cancelled() {
                return;
            }
            for (i, out) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                out.copy_from_slice(&pixel(offset + i, &tints));
            }
        };
        if let Some(pool) = (w * h >= POOL_PIXELS).then(render_pool).flatten() {
            use rayon::prelude::*;
            const PIXELS: usize = 8192;
            pool.install(|| rgba.par_chunks_mut(4 * PIXELS).enumerate().for_each(|(i, out)| fill(i * PIXELS, out)));
        } else {
            fill(0, &mut rgba);
        }

        // Sections are opaque hidden-line pictures, including glass. Retain only their
        // untinted paint and edge mask; picking already retains ownership. No scene is held.
        let section_paint = clip.map(|_| {
            let base = if tints.is_empty() {
                rgba.clone()
            } else {
                let empty = BTreeMap::new();
                per_pixel((w, h), [0u8; 4], &|k| pixel(k, &empty), cancelled).into_iter().flatten().collect()
            };
            let edges = per_pixel((w, h), false, &|k| dot(k).is_none() && edge_at(k, (w, h), &plane, &|n| dot(n).is_some()), cancelled);
            SectionPaint { base, edges }
        });
        if cancelled() {
            return Image::empty();
        }

        // What a pixel shows, for picking: a surface seen through is the one in front.
        if through_any {
            hit = hit.iter().zip(&seen).map(|(h, s)| if *s == u32::MAX { *h } else { *s }).collect();
        }
        // Layer wireframes show their back edges, but nearer solid walls
        // still mask them. Use the same projected depth for picking.
        if clip.is_none() && !look.wire.is_empty() {
            let Some(edges) = self.edges_cancellable(cancelled) else { return Image::empty() };
            for (n, &(i, line)) in edges.iter().enumerate() {
                if n % 4096 == 0 && cancelled() {
                    return Image::empty();
                }
                let Some(t) = self.tris.get(i).filter(|t| look.wire(t.owner) && t.seen_in(look) && look.forms_show(t.vis, false)) else {
                    continue;
                };
                let Some((p, q, a, b)) = wire_line(cam, look.section_box(), line, (w, h)) else { continue };
                let Rgb(r, g, blue) = tints.get(&t.owner).copied().unwrap_or_else(|| t.edge(look, EDGE));
                let steps = p.dist(q).ceil().max(1.);
                for (s, (x, y)) in wire_pixels(p, q).enumerate() {
                    if !(0..w as i64).contains(&x) || !(0..h as i64).contains(&y) {
                        continue;
                    }
                    let at = y as usize * w + x as usize;
                    let z = (a + (b - a) * s as f64 / steps) as f32;
                    if z >= depth[at] {
                        depth[at] = z;
                        hit[at] = i as u32;
                        rgba[at * 4..at * 4 + 3].copy_from_slice(&[r, g, blue]);
                    }
                }
            }
        }
        let mut owners: Vec<Id> = self.tris.par_map_unplaced(|_, t| surface_owner(&t, look));
        owners.extend(self.scans.iter().map(|s| s.owner));
        // Over it, each level's plane outlined where nothing nearer hides it (not in a section's picture,
        // which draws its own), picked as the level.
        // Unselected, the two edges nearer the camera are left out, as in Revit; selected, all four.
        // Its head goes past the far edges' right end: its name lettered, all of it picking the level.
        if clip.is_none() {
            // The level's lines and the fill of its head, in the order they are drawn: a band applies them all, and keeps its
            // own rows, so the picture is the serial one.
            enum Action {
                Line { a: (f64, f64, f64), b: (f64, f64, f64), wide: u8, slot: u32, color: Rgb },
                Ring { ring: Vec<P2>, slot: u32, z: f64, slack: f64, x: (usize, usize), y: (usize, usize) },
            }
            let color = |id: Id| (plain || look.shows(id)).then(|| tints.get(&id).map_or((look.edge(id, DATUM), false), |c| (*c, true)));
            // A section box leaves out a level whose plane is above or below it, and cuts the rest to its sides.
            let levels = cut.map_or_else(|| self.levels.clone(), |k| levels_in(&self.levels, (k.lo, k.hi)));
            let mut actions: Vec<Action> = Vec::new();
            // The scope boxes' edges after them, as lines alone, picked as their box.
            let styled = |id: Id| {
                (plain || look.shows(id)).then(|| {
                    let s = box_style(look, id);
                    BoxStyle { color: tints.get(&id).copied().unwrap_or(s.color), ..s }
                })
            };
            let boxes = box_marks(&self.boxes, cam, cut.map(|k| (k.lo, k.hi)), &styled);
            for marks in level_marks(&levels, cam, &color).into_iter().chain(boxes) {
                let (c, slot) = (marks.color, owners.len() as u32);
                owners.push(marks.id);
                for ([a, b], wide) in &marks.lines {
                    actions.push(Action::Line { a: cam.project(*a), b: cam.project(*b), wide: *wide, slot, color: c });
                }
                // The rest of the head picks the level too, unpainted: where all of it is in front of the eye.
                let ring: Vec<P2> = marks.head.iter().map(|p| cam.project(*p)).map(|(x, y, _)| P2(x, y)).collect();
                if !ring.iter().all(|q| q.0.is_finite() && q.1.is_finite()) {
                    continue;
                }
                let z = marks.head.iter().map(|p| cam.project(*p).2).sum::<f64>() / 4.0;
                let slack = cam.slack(1.5, z);
                let (lo, hi) = ring.iter().fold((P2(f64::MAX, f64::MAX), P2(f64::MIN, f64::MIN)), |(lo, hi), q| {
                    (P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1)))
                });
                let x0 = lo.0.max(0.0).floor() as usize;
                let x1 = hi.0.min(w as f64 - 1.0).max(0.0) as usize;
                let y0 = lo.1.max(0.0).floor() as usize;
                let y1 = hi.1.min(h as f64 - 1.0).max(0.0) as usize;
                actions.push(Action::Ring {
                    ring,
                    slot,
                    z,
                    slack,
                    x: (x0, x1.min(x0.saturating_add(4 * MAX_SIDE as usize))),
                    y: (y0, y1.min(y0.saturating_add(4 * MAX_SIDE as usize))),
                });
            }
            const ROWS: usize = 32;
            let band = |first: usize, rgba: &mut [u8], hit: &mut [u32]| {
                let end = (first + ROWS).min(h);
                for action in &actions {
                    match action {
                        Action::Line { a, b, wide, slot, color } => {
                            let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil();
                            if !steps.is_finite() || steps > 4.0 * MAX_SIDE as f64 {
                                continue;
                            }
                            let steps = steps.max(1.0) as usize;
                            for i in 0..=steps {
                                let t = i as f64 / steps as f64;
                                let (x, y, z) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t);
                                let offsets: &[(f64, f64)] =
                                    if *wide > 1 { &[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] } else { &[(0.5, 0.5)] };
                                for &(dx, dy) in offsets {
                                    let (px, py) = ((x - 0.5 + dx).floor(), (y - 0.5 + dy).floor());
                                    if px < 0.0 || py < first as f64 || py >= end as f64 || px >= w as f64 {
                                        continue;
                                    }
                                    let k = (py as usize - first) * w + px as usize;
                                    // Datum lines can show through glass, but must
                                    // leave the outline and meeting edge legible.
                                    let pixel = py as usize * w + px as usize;
                                    if depth.get(pixel).is_some_and(|d| f64::from(*d) <= z + cam.slack(1.5, z))
                                        && !(edges && through_surfaces && pane_edge(pixel).is_some())
                                    {
                                        rgba[4 * k..4 * k + 3].copy_from_slice(&[color.0, color.1, color.2]);
                                        hit[k] = *slot;
                                    }
                                }
                            }
                        }
                        Action::Ring { ring, slot, z, slack, x, y } => {
                            for py in y.0.max(first)..=y.1.min(end - 1) {
                                for px in x.0..=x.1 {
                                    let k = py * w + px;
                                    if geom::contains(ring, P2(px as f64 + 0.5, py as f64 + 0.5))
                                        && depth.get(k).is_some_and(|d| f64::from(*d) <= z + slack)
                                    {
                                        hit[k - first * w] = *slot;
                                    }
                                }
                            }
                        }
                    }
                }
            };
            let size = w * ROWS;
            if let Some(pool) = (w * h >= POOL_PIXELS && !actions.is_empty() && h > ROWS).then(render_pool).flatten() {
                use rayon::prelude::*;
                pool.install(|| {
                    rgba.par_chunks_mut(4 * size).zip(hit.par_chunks_mut(size)).enumerate().for_each(|(i, (r, h))| {
                        if !cancelled() {
                            band(i * ROWS, r, h);
                        }
                    })
                });
            } else {
                for (i, (r, h)) in rgba.chunks_mut(4 * size).zip(hit.chunks_mut(size)).enumerate() {
                    band(i * ROWS, r, h);
                }
            }
        }
        if cancelled() {
            return Image::empty();
        }
        Image {
            width: w as u32,
            height: h as u32,
            view_width: w as u32,
            view_height: h as u32,
            rgba,
            hit: Arc::new(hit),
            depth: Arc::new(depth),
            owners: Arc::new(owners),
            faces: Arc::clone(&self.faces),
            section_paint: section_paint.map(Arc::new),
        }
    }
}

/// Each of `levels`' heads as `cam` sees it: see [`LevelHead`].
fn heads(levels: &[(Id, String, [P3; 4])], cam: &Camera) -> Vec<LevelHead> {
    let px = 1.0 / cam.scale.max(1e-9);
    levels
        .iter()
        .map(|(id, name, c)| {
            let near = nearest(cam, c);
            let (far, sides) = (c[(near + 2) % 4], [c[(near + 1) % 4], c[(near + 3) % 4]]);
            // The far edges' outer ends: the one further right.
            let end = if cam.project(sides[0]).0 >= cam.project(sides[1]).0 { sides[0] } else { sides[1] };
            let d = unit(sub(end, far));
            let (w, h) = (f64::from(crate::font::width(name, HEAD_TEXT) + 2.0 * HEAD_PAD) * px, f64::from(HEAD_TEXT + 2.0 * HEAD_PAD) * px);
            let foot = add(end, mul(d, 2.0 * f64::from(HEAD_PAD) * px));
            let up = [0.0, 0.0, h];
            let corners = [foot, add(foot, mul(d, w)), add(add(foot, mul(d, w)), up), add(foot, up)];
            LevelHead { level: *id, name: name.clone(), corners }
        })
        .collect()
}

/// What a 3D picture draws over the surfaces for one level: its plane's edges and its head's lettering, as segments in `color`
/// and how many pixels wide (1 or 2), and its head's corners, all of which picks the level.
pub struct LevelMarks {
    pub id: Id,
    pub color: Rgb,
    pub lines: Vec<([P3; 2], u8)>,
    pub head: [P3; 4],
}

/// The marks of each of `levels` that `color` gives a colour (and whether it is selected: all four edges, not the far two).
/// Unselected, the two edges nearer the camera are left out, as in Revit. The head goes past the far edges' right end:
/// its name lettered.
fn level_marks(levels: &[(Id, String, [P3; 4])], cam: &Camera, color: &dyn Fn(Id) -> Option<(Rgb, bool)>) -> Vec<LevelMarks> {
    let mut marks = Vec::new();
    for ((id, _, corners), head) in levels.iter().zip(heads(levels, cam)) {
        let Some((color, selected)) = color(*id) else { continue };
        let near = nearest(cam, corners);
        let mut lines = Vec::new();
        for (i, (a, b)) in corners.iter().zip(corners.iter().cycle().skip(1)).enumerate() {
            if (selected || (i != near && (i + 1) % 4 != near))
                && let Some(seen) = cam.in_front(*a, *b)
            {
                lines.push((seen, 2));
            }
        }
        let [foot, along, ..] = head.corners;
        let (d, px) = (unit(sub(along, foot)), 1.0 / cam.scale.max(1e-9));
        let height = f64::from(HEAD_TEXT + 2.0 * HEAD_PAD);
        let to3 = |(x, y): (f32, f32)| add(add(foot, mul(d, f64::from(x) * px)), [0.0, 0.0, (height - f64::from(y)) * px]);
        for stroke in crate::font::strokes(&head.name, HEAD_PAD, HEAD_PAD + HEAD_TEXT, HEAD_TEXT) {
            for seg in stroke.windows(2) {
                if let [a, b] = seg
                    && let Some(seen) = cam.in_front(to3(*a), to3(*b))
                {
                    lines.push((seen, 1));
                }
            }
        }
        marks.push(LevelMarks { id: *id, color, lines, head: head.corners });
    }
    marks
}

/// Which of a level plane's `corners` is nearest the camera: the two edges from it are its near ones.
fn nearest(cam: &Camera, corners: &[P3; 4]) -> usize {
    (0..4).max_by(|a, b| cam.project(corners[*a]).2.total_cmp(&cam.project(corners[*b]).2)).unwrap_or(0)
}

/// The pixels of a `w` x `h` picture a line from `a` to `b` (each a pixel and its nearness)
/// covers, `wide` (1 or 2) px wide, where nothing in `depth` lies more than `slack` gives (for its nearness) nearer: each to `paint`.
fn outline((a, b): (Px, Px), size: (usize, usize), wide: u8, slack: &dyn Fn(f64) -> f64, depth: &[f32], mut paint: impl FnMut(usize)) {
    outline_samples(a, b, size, wide, |k, z| {
        if depth.get(k).is_some_and(|d| f64::from(*d) <= z + slack(z)) {
            paint(k);
        }
    });
}

type Px = (f64, f64, f64);

fn outline_samples(a: Px, b: Px, (w, h): (usize, usize), wide: u8, mut sample: impl FnMut(usize, f64)) {
    let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil();
    if !steps.is_finite() || steps > 4.0 * MAX_SIDE as f64 {
        return;
    }
    let steps = steps.max(1.0) as usize;
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let (x, y, z) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t);
        let offsets: &[(f64, f64)] = if wide > 1 { &[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] } else { &[(0.5, 0.5)] };
        for &(dx, dy) in offsets {
            let (px, py) = ((x - 0.5 + dx).floor(), (y - 0.5 + dy).floor());
            if px < 0.0 || py < 0.0 || px >= w as f64 || py >= h as f64 {
                continue;
            }
            sample(py as usize * w + px as usize, z);
        }
    }
}

/// What a section's or an elevation's picture keeps: what lies beyond its plane, depths (toward
/// the camera) below `near`, and no more than `far` past it; between pixel columns `x.0` and `x.1`,
/// and rows `y.0` and `y.1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    pub near: f64,
    pub far: Option<f64>,
    pub x: (f64, f64),
    pub y: (f64, f64),
}

/// How a card draws a section's or an elevation's picture, taken through `cam` (which looks level) and cut by `clip`: the camera
/// that sees its scene turned by [`Scene::turned`] (`pivot` to the origin, `-cam.azimuth` degrees) the same, looking along
/// the model's x axis, and `clip` as a box in the turned model, which a card cuts each pixel to as it cuts a section box. The
/// box keeps what the clip keeps: depth along the view between the line and the far clip, and the crop's columns and rows at
/// the scale of the view.
pub fn card_view(cam: &Camera, clip: &Clip, pivot: P3) -> (Camera, (P3, P3)) {
    // Past this a box is as good as none, and stays a number a card's floats hold.
    const ALL: f64 = 1e12;
    // The target turned as the scene is, about `pivot`, by the camera's azimuth back.
    let (sin, cos) = (-cam.azimuth).to_radians().sin_cos();
    let d = sub(cam.target, pivot);
    let t = [d[0] * cos - d[1] * sin, d[0] * sin + d[1] * cos, d[2]];
    let turned = Camera { azimuth: 0.0, target: t, ..*cam };
    let k = 1.0 / cam.scale.max(1e-12);
    let (w, h) = (f64::from(cam.width) / 2.0, f64::from(cam.height) / 2.0);
    let bound = |v: f64| v.clamp(-ALL, ALL);
    // Looking along x from +x: back is +x, right +y, up +z; each from the target.
    let depth = (bound(t[0] + clip.far.map_or(f64::NEG_INFINITY, |f| clip.near - f)), bound(t[0] + clip.near));
    let across = (bound(t[1] + (clip.x.0 - w) * k), bound(t[1] + (clip.x.1 - w) * k));
    let high = (bound(t[2] + (h - clip.y.1) * k), bound(t[2] + (h - clip.y.0) * k));
    (turned, ([depth.0, across.0, high.0], [depth.1, across.1, high.1]))
}

/// A 3D view's section box as `cam` sees it: what of a pixel's depth, or of the model, it keeps. In a parallel view, the
/// model point a pixel shows at a depth is the same sum for every pixel; in perspective, that sum gives the point on the plane
/// through the target, and the point is along the line from the eye through it.
pub struct Boxed {
    lo: P3,
    hi: P3,
    /// The model point at pixel (0, 0) at depth 0, and how far it moves for a pixel across, a pixel down and a mm nearer.
    o: P3,
    dx: P3,
    dy: P3,
    dz: P3,
    /// In perspective, the eye and how far it is from the target.
    eye: Option<(P3, f64)>,
}

impl Boxed {
    fn new(cam: &Camera, (lo, hi): (P3, P3)) -> Boxed {
        let (back, right, up) = cam.axes();
        let k = 1.0 / cam.scale.max(1e-12);
        let (w, h) = (f64::from(cam.width) / 2.0, f64::from(cam.height) / 2.0);
        let o = add(cam.target, sub(mul(up, h * k), mul(right, w * k)));
        Boxed { lo, hi, o, dx: mul(right, k), dy: mul(up, -k), dz: back, eye: cam.eye().zip(cam.eye_distance()) }
    }

    /// Whether model point `p` lies in the box.
    fn holds(&self, p: P3) -> bool {
        (0..3).all(|i| p[i] >= self.lo[i] && p[i] <= self.hi[i])
    }

    /// Whether what pixel `(x, y)` shows at depth `z` lies in the box.
    fn keeps(&self, x: f64, y: f64, z: f64) -> bool {
        match self.eye {
            None => self.holds(std::array::from_fn(|i| self.o[i] + self.dx[i] * x + self.dy[i] * y + self.dz[i] * z)),
            Some((eye, d)) => {
                let k = d / (z + d);
                self.holds(std::array::from_fn(|i| eye[i] + (self.o[i] + self.dx[i] * x + self.dy[i] * y - eye[i]) * k))
            }
        }
    }

    /// Whether triangle `t` lies wholly outside one of the box's planes, so none of it is kept.
    fn misses(&self, t: &Tri) -> bool {
        self.misses_corners(&t.p)
    }

    /// Whether the triangle with these corners lies wholly outside one of the box's planes.
    fn misses_corners(&self, corners: &[P3; 3]) -> bool {
        (0..3).any(|i| corners.iter().all(|p| p[i] < self.lo[i]) || corners.iter().all(|p| p[i] > self.hi[i]))
    }
}

/// What a section box from `lo` to `hi` keeps of `levels`: those whose plane lies within its height, cut to its sides.
fn levels_in(levels: &[(Id, String, [P3; 4])], (lo, hi): (P3, P3)) -> Vec<(Id, String, [P3; 4])> {
    levels
        .iter()
        .filter(|(.., c)| (lo[2]..=hi[2]).contains(&c[0][2]))
        .map(|(id, name, c)| (*id, name.clone(), c.map(|p| [p[0].clamp(lo[0], hi[0]), p[1].clamp(lo[1], hi[1]), p[2]])))
        .collect()
}

/// The middle of each face of section box `(lo, hi)`, where its grips are: west, east, south, north, bottom and top.
pub fn box_grips((lo, hi): (P3, P3)) -> [P3; 6] {
    let mid: P3 = std::array::from_fn(|i| (lo[i] + hi[i]) / 2.0);
    std::array::from_fn(|k| {
        let mut p = mid;
        p[k / 2] = if k.is_multiple_of(2) { lo[k / 2] } else { hi[k / 2] };
        p
    })
}

fn box_corners((lo, hi): (P3, P3)) -> [P3; 8] {
    std::array::from_fn(|n| std::array::from_fn(|i| if n >> i & 1 == 0 { lo[i] } else { hi[i] }))
}

/// The twelve edges of section box `(lo, hi)`.
pub fn box_edges(section: (P3, P3)) -> Vec<[P3; 2]> {
    let c = box_corners(section);
    (0..8).flat_map(|n| (0..3).filter(move |i| n >> i & 1 == 0).map(move |i| [c[n], c[n | 1 << i]])).collect()
}

/// Section box `b` with face `k` (as [`box_grips`] orders them) moved `by` mm along its axis, to 10 mm, stopping
/// [`MIN_SECTION_BOX`](crate::model::MIN_SECTION_BOX) short of the face across from it.
pub fn move_box_face((mut lo, mut hi): (P3, P3), k: usize, by: f64) -> (P3, P3) {
    let (i, gap) = (k / 2 % 3, crate::model::MIN_SECTION_BOX);
    let round = |v: f64| (v / 10.0).round() * 10.0;
    if by.is_finite() {
        if k.is_multiple_of(2) {
            lo[i] = round(lo[i] + by).min(hi[i] - gap);
        } else {
            hi[i] = round(hi[i] + by).max(lo[i] + gap);
        }
    }
    (lo, hi)
}

/// What a wireframe draws of the edge from `a` to `b` in a picture of `(w, h)` pixels: its ends in the picture, what lies
/// outside the section box, behind the eye and off the picture cut away.
fn wire_line(cam: &Camera, section_box: Option<(P3, P3)>, [a, b]: [P3; 2], (w, h): (usize, usize)) -> Option<(P2, P2, f64, f64)> {
    let [a, b] = section_box.map_or(Some([a, b]), |bx| within(a, b, bx))?;
    let [a, b] = cam.in_front(a, b)?;
    let (pa, pb) = (cam.project(a), cam.project(b));
    if ![pa.0, pa.1, pb.0, pb.1].iter().all(|x| x.is_finite()) {
        return None;
    }
    let (a, b) = (P2(pa.0, pa.1), P2(pb.0, pb.1));
    let (p, q) = clip(a, b, P2(0.0, 0.0), P2(w as f64, h as f64))?;
    let d = b - a;
    let z = |point: P2| pa.2 + (pb.2 - pa.2) * ((point - a).dot(d) / d.dot(d).max(1e-20)).clamp(0., 1.);
    Some((p, q, z(p), z(q)))
}

/// The pixels a wireframe's line from `p` to `q` steps through, a step no longer than a pixel. The card's `fs_wire` takes the
/// same steps.
fn wire_pixels(p: P2, q: P2) -> impl Iterator<Item = (i64, i64)> {
    let steps = (p.dist(q).ceil() as usize).max(1);
    (0..=steps).map(move |k| {
        let t = k as f64 / steps as f64;
        ((p.0 + (q.0 - p.0) * t).floor() as i64, (p.1 + (q.1 - p.1) * t).floor() as i64)
    })
}

/// What of the line from `a` to `b` lies within the box from `lo` to `hi`, if any (Liang and Barsky's clipping).
fn within(a: P3, b: P3, (lo, hi): (P3, P3)) -> Option<[P3; 2]> {
    let d = sub(b, a);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for i in 0..3 {
        for (p, q) in [(-d[i], a[i] - lo[i]), (d[i], hi[i] - a[i])] {
            if p == 0.0 {
                if q < 0.0 {
                    return None;
                }
            } else {
                let r = q / p;
                if p < 0.0 {
                    t0 = t0.max(r);
                } else {
                    t1 = t1.min(r);
                }
            }
        }
    }
    (t0 <= t1).then(|| [add(a, mul(d, t0)), add(a, mul(d, t1))])
}

/// Where `pts` lie as `cam` looks at them: the point in their middle, and how far they spread
/// across the picture and up it, mm.
fn extent(cam: &Camera, pts: &[P3]) -> Option<(P3, f64, f64)> {
    extent_of(cam, || pts.iter().copied())
}

/// [`extent`] of the points `pts` gives, each time it is asked the same, so a big scene's are never all held at once.
fn extent_of<I: Iterator<Item = P3>>(cam: &Camera, pts: impl Fn() -> I) -> Option<(P3, f64, f64)> {
    let mut all = pts();
    let first = all.next()?;
    let (lo, hi) = std::iter::once(first).chain(all).fold((first, first), |(lo, hi), p| {
        ([lo[0].min(p[0]), lo[1].min(p[1]), lo[2].min(p[2])], [hi[0].max(p[0]), hi[1].max(p[1]), hi[2].max(p[2])])
    });
    let middle = mul(add(lo, hi), 0.5);
    let (_, right, up) = cam.axes();
    let (mut x, mut y) = ((f64::MAX, f64::MIN), (f64::MAX, f64::MIN));
    for p in pts() {
        let d = sub(p, middle);
        let (px, py) = (dot(d, right), dot(d, up));
        (x, y) = ((x.0.min(px), x.1.max(px)), (y.0.min(py), y.1.max(py)));
    }
    Some((add(middle, add(mul(right, (x.0 + x.1) / 2.0), mul(up, (y.0 + y.1) / 2.0))), x.1 - x.0, y.1 - y.0))
}

/// The whole model from `azimuth` and `elevation` at `scale` px per mm: the picture as large as
/// that makes it (up to [`MAX_SIDE`] a side), `room` px clear around it. A 3D view on a sheet.
pub fn camera(m: &Model, azimuth: f64, elevation: f64, scale: f64, room: f64) -> Camera {
    camera_in(m, azimuth, elevation, scale, room, &Look::default())
}

/// [`camera`] for what `look` shows of the model.
pub fn camera_in(m: &Model, azimuth: f64, elevation: f64, scale: f64, room: f64, look: &Look) -> Camera {
    let mut cam = Camera { azimuth, elevation: elevation.clamp(-89.0, 89.0), scale, target: [0.0; 3], width: 1, height: 1, lens: None };
    let pts: Vec<P3> = if look.story_band().is_some() {
        // A stored view drawn on paper already has its scene. A sizing request
        // before placement may only have the model.
        let frame = if look.story_mask_ready() { look.story_frame() } else { Scene::for_look(m, look).look_in_stories(look).story_frame() };
        frame.into_iter().flat_map(box_corners).collect()
    } else {
        solids(m).iter().filter(|s| look.shows(s.owner())).flat_map(Solid::corners).collect()
    };
    if let Some((target, w, h)) = extent(&cam, &pts) {
        let side = |d: f64| (d * scale + 2.0 * room).ceil().clamp(1.0, f64::from(MAX_SIDE)) as u32;
        (cam.target, cam.width, cam.height) = (target, side(w), side(h));
    }
    cam
}

/// The camera view `v` is drawn through, as large as [`camera_in`] fits it at `scale` and `room` px clear: from the view's
/// own eye and target through its lens when it has a camera (Revit's Camera tool), else fitted over the model as the default
/// 3D view is. A camera view on a sheet keeps the picture the fit gives, so it fills its frame the same way.
pub fn camera_of(m: &Model, v: &crate::model::View3D, scale: f64, room: f64, look: &Look) -> Camera {
    let fitted = camera_in(m, v.azimuth, v.elevation, scale, room, look);
    placed_camera(v, fitted.width, fitted.height).unwrap_or(fitted)
}

/// A stored perspective camera or parallel framing at the requested viewport dimensions.
pub fn placed_camera(v: &crate::model::View3D, width: u32, height: u32) -> Option<Camera> {
    match (v.camera, v.lens(), v.parallel_frame) {
        (Some(cam), Some(lens), _) => Some(Camera::at(cam.eye, cam.target, lens, width, height)),
        (_, None, Some(frame)) => Some(Camera {
            azimuth: v.azimuth,
            elevation: v.elevation,
            scale: f64::from(height.max(1)) / frame.height,
            target: frame.target,
            width,
            height,
            lens: None,
        }),
        _ => None,
    }
}

/// Each pixel's value from `at`, over all `w * h` of them: on the render pool for a big picture.
fn per_pixel<T: Copy + Send + Sync>(
    (w, h): (usize, usize),
    empty: T,
    at: &(dyn Fn(usize) -> T + Sync),
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Vec<T> {
    let mut out = vec![empty; w * h];
    let fill = |offset: usize, out: &mut [T]| {
        if cancelled() {
            return;
        }
        out.iter_mut().enumerate().for_each(|(i, o)| *o = at(offset + i));
    };
    if let Some(pool) = (w * h >= POOL_PIXELS).then(render_pool).flatten() {
        use rayon::prelude::*;
        const PIXELS: usize = 8192;
        pool.install(|| out.par_chunks_mut(PIXELS).enumerate().for_each(|(i, o)| fill(i * PIXELS, o)));
    } else {
        fill(0, &mut out);
    }
    out
}

/// How lit each pixel of a picture is under ambient shadows (1 for not at all), from its `depth`: nearness as `cam` projects
/// it, nothing negative infinity. A pixel the surfaces round it rise toward the eye from, on both sides, is in a corner, and as
/// dark as they rise, in pixels' worth of depth a pixel across. Over a plane the depth runs straight, so the pixels across from
/// each other are as near on average as the one between them: a flat face takes no shadow, nor does an edge that stands out.
fn ambient(depth: &[f32], (w, h): (usize, usize), cam: &Camera, cancelled: &(dyn Fn() -> bool + Sync)) -> Vec<f32> {
    let at = |x: i64, y: i64| -> Option<f64> {
        let inside = x >= 0 && y >= 0 && x < w as i64 && y < h as i64;
        inside.then(|| depth.get(y as usize * w + x as usize)).flatten().map(|d| f64::from(*d)).filter(|d| d.is_finite())
    };
    per_pixel(
        (w, h),
        1.0,
        &|k| {
            let (x, y) = ((k % w) as i64, (k / w) as i64);
            let Some(z) = at(x, y) else { return 1.0 };
            let px = cam.slack(1.0, z);
            let (mut sum, mut n) = (0.0, 0.0);
            for (dx, dy) in AMBIENT.map(|(dx, dy)| (i64::from(dx), i64::from(dy))) {
                let (Some(a), Some(b)) = (at(x + dx, y + dy), at(x - dx, y - dy)) else { continue };
                let unit = px * ((dx * dx + dy * dy) as f64).sqrt();
                if !unit.is_finite() || unit <= 0.0 || (a - z).abs() > AMBIENT_REACH * unit || (b - z).abs() > AMBIENT_REACH * unit {
                    continue;
                }
                sum += ((a + b) / 2.0 - z) / unit;
                n += 1.0;
            }
            if n == 0.0 { 1.0 } else { (1.0 - AMBIENT_DARK * (sum / n).clamp(0.0, 1.0)) as f32 }
        },
        cancelled,
    )
}

/// Where a picture draws a silhouette `width` px wide, from its `depth` (as [`ambient`] reads it) and the `plane` each pixel
/// shows: wherever two neighbouring pixels are one on a surface and one on nothing, or on two surfaces [`OUTLINE_GAP`] pixels'
/// worth apart in depth, each pixel whose square `width + 1` across (from `width / 2` before it) holds both is outlined. So a
/// straight outline is `width` px wide, about the line between what stands in front and what is behind.
fn outlines(
    depth: &[f32],
    plane: &(dyn Fn(usize) -> Option<usize> + Sync),
    (w, h): (usize, usize),
    cam: &Camera,
    width: u32,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Vec<bool> {
    let near = |k: usize| depth.get(k).copied().filter(|d| d.is_finite());
    let gap = |k: usize, n: usize| match (near(k), near(n)) {
        (Some(a), Some(b)) => plane(k) != plane(n) && f64::from((a - b).abs()) > cam.slack(OUTLINE_GAP, f64::from(a.max(b))),
        (a, b) => a.is_some() != b.is_some(),
    };
    let across: Vec<bool> = per_pixel((w, h), false, &|k| k % w + 1 < w && gap(k, k + 1), cancelled);
    let down: Vec<bool> = per_pixel((w, h), false, &|k| k / w + 1 < h && gap(k, k + w), cancelled);
    // Whether `mask` holds anywhere `lo..=hi` from each pixel, along a row or down a column.
    let spread = |mask: &[bool], (lo, hi): (i64, i64), along: bool| -> Vec<bool> {
        per_pixel(
            (w, h),
            false,
            &|k| {
                let (x, y) = ((k % w) as i64, (k / w) as i64);
                (lo..=hi).any(|d| {
                    let (qx, qy) = if along { (x + d, y) } else { (x, y + d) };
                    qx >= 0 && qy >= 0 && qx < w as i64 && qy < h as i64 && mask.get(qy as usize * w + qx as usize) == Some(&true)
                })
            },
            cancelled,
        )
    };
    let (a, b) = (i64::from(width / 2), i64::from(width - width / 2));
    let across = spread(&spread(&across, (-a, b - 1), true), (-a, b), false);
    let down = spread(&spread(&down, (-a, b), true), (-a, b - 1), false);
    per_pixel((w, h), false, &|k| across[k] || down[k], cancelled)
}

/// Whether pixel `k` of a `w` by `h` picture is on an edge, as each pixel's `plane` (none: nothing there) and whether a scan's
/// point is drawn there (`dot`, never an edge's neighbour) say: where its plane changes to the pixel's right or below it. And a
/// surface two pixels across between others (a face seen nearly edge on, a door leaf's top under its head) is edge throughout:
/// otherwise its own colour shows between its two lines a pixel here and there, as a broken line. `gpu.wgsl`'s `edge_at` is
/// the same rule.
fn edge_at(k: usize, (w, h): (usize, usize), plane: &dyn Fn(usize) -> Option<usize>, dot: &dyn Fn(usize) -> bool) -> bool {
    let (px, py) = (k % w, k / w);
    let here = plane(k);
    let differs = |n: usize| !dot(n) && plane(n) != here;
    if (px + 1 < w && differs(k + 1)) || (py + 1 < h && differs(k + w)) {
        return true;
    }
    let same = |n: usize| !dot(n) && plane(n) == here;
    here.is_some()
        && ((px >= 1 && px + 2 < w && differs(k - 1) && same(k + 1) && differs(k + 2))
            || (py >= 1 && py + 2 < h && differs(k - w) && same(k + w) && differs(k + 2 * w)))
}

/// `a`, and `b` over it: `b` as much as `weight` (0 to 1) says.
fn blend(a: Rgb, b: Rgb, weight: f64) -> Rgb {
    let m = |x: u8, y: u8| (f64::from(x) + (f64::from(y) - f64::from(x)) * weight.clamp(0.0, 1.0)).round() as u8;
    Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// Halfway from `a` to `b`.
fn mix(a: Rgb, b: Rgb) -> Rgb {
    let m = |x: u8, y: u8| ((u16::from(x) + u16::from(y)) / 2) as u8;
    Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// The points weights `w` give on triangle `p`'s corners.
pub(crate) fn weighed(p: &[P3; 3], w: &[P3; 3]) -> [P3; 3] {
    w.map(|w| std::array::from_fn(|i| w[0] * p[0][i] + w[1] * p[1][i] + w[2] * p[2][i]))
}

/// `cam` with its eye in the middle of `m`'s plan, 1.6 m up, a metre from its target and looking level through a 20 mm lens:
/// for tests of what a camera inside a building sees.
#[doc(hidden)]
pub fn inside(m: &Model, cam: Camera) -> Camera {
    let (lo, hi) = m.model_box().unwrap_or(([0.0; 3], [0.0; 3]));
    let cam = Camera { elevation: 0.0, lens: Some(20.0), ..cam };
    let (back, ..) = cam.axes();
    let middle = [(lo[0] + hi[0]) / 2.0 - back[0] * 1000.0, (lo[1] + hi[1]) / 2.0 - back[1] * 1000.0, 1600.0];
    let f = cam.focal().unwrap_or(1.0);
    Camera { target: middle, scale: f / 1000.0, ..cam }
}

/// A rectangle of a plane drawn into a 3D picture as a work plane is shown, and its patch (`Image::draw_marks`, and the card's
/// `fs_marks`): from `lo` to `hi` along its `axes` (across it and up it, unit and square to each other) from `origin`,
/// filled with `fill`, grid lines `step` apart through `origin` (none for 0) in `grid`, and its outline `edge_width` pixels
/// wide inside it in `edge`. Each colour is premultiplied red, green, blue and alpha, laid over what is there. It is depth
/// tested as a surface is: hidden where an opaque surface stands nearer the camera, by more than half a pixel's worth (so
/// a face it lies on, a level's floor top, doesn't hide it), and seen through its fill elsewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaneMark {
    pub origin: P3,
    pub axes: (P3, P3),
    pub lo: (f64, f64),
    pub hi: (f64, f64),
    pub step: f64,
    pub fill: [u8; 4],
    pub grid: [u8; 4],
    pub edge: [u8; 4],
    pub edge_width: f64,
}

/// How much nearer than a mark, in pixels' worth of depth, a surface must be to hide it: the card's `MARK_SLACK`.
pub const MARK_SLACK: f64 = 0.5;

/// `c` laid over `under`, both premultiplied and 0 to 255, unclamped: the card blends a pixel's marks so, then lays them over
/// the picture once.
fn laid(c: [f32; 4], under: [f32; 4]) -> [f32; 4] {
    let keep = 1.0 - c[3] / 255.0;
    std::array::from_fn(|i| c[i] + under[i] * keep)
}

/// Mark `m` laid over what `acc` holds of the marks before it at each pixel (`width` by `height`), hidden where `depth`
/// (nearness, as [`Camera::project`] gives it; none for a picture with no surfaces) says an opaque surface is nearer.
fn paint_mark(acc: &mut [[f32; 4]], depth: &[f32], (w, h): (usize, usize), cam: &Camera, m: &PlaneMark) {
    let (across, up) = m.axes;
    let normal = unit(cross(across, up));
    if acc.len() < w * h {
        return;
    }
    // Where each pixel's ray meets the plane, in its axes, and how near the camera that is.
    let at: Vec<Option<(f64, f64, f64)>> = (0..w * h)
        .map(|k| {
            let p = cam.on(((k % w) as f64 + 0.5, (k / w) as f64 + 0.5), m.origin, normal)?;
            let d = sub(p, m.origin);
            Some((dot(d, across), dot(d, up), cam.project(p).2))
        })
        .collect();
    let float = |c: [u8; 4]| c.map(f32::from);
    let near = |v: f64, mark: f64, reach: f64| (v - mark).abs() <= reach;
    let (lo, hi) = (m.lo, m.hi);
    for k in 0..w * h {
        let Some((u, v, z)) = at[k] else { continue };
        if u < lo.0 || u > hi.0 || v < lo.1 || v > hi.1 {
            continue;
        }
        if depth.get(k).is_some_and(|s| s.is_finite() && f64::from(*s) > z + cam.slack(MARK_SLACK, z)) {
            continue;
        }
        // How far the plane runs across a pixel here: half that either side of a line is that line's pixel.
        let next = |j: usize| at.get(j).copied().flatten();
        let (mut fu, mut fv) = (0.0f64, 0.0f64);
        for (ok, j) in [(k % w + 1 < w, k + 1), (k / w + 1 < h, k + w)] {
            if let Some((u2, v2, _)) = next(j).filter(|_| ok) {
                (fu, fv) = (fu.max((u2 - u).abs()), fv.max((v2 - v).abs()));
            }
        }
        let r = fu.max(fv) / 2.0;
        let e = 2.0 * r * m.edge_width;
        let mut c = float(m.fill);
        if near(u, lo.0, e) || near(u, hi.0, e) || near(v, lo.1, e) || near(v, hi.1, e) {
            c = laid(float(m.edge), c);
        } else if m.step > 0.0 && (near(u, (u / m.step).round() * m.step, r) || near(v, (v / m.step).round() * m.step, r)) {
            c = laid(float(m.grid), c);
        }
        acc[k] = laid(c, acc[k]);
    }
}

/// Each element's face on each of its planes (numbered one more, as a card's ids give them), as the processor names the face of
/// each triangle: what [`Image::from_card`] reads a pixel's face from, made once for a scene.
pub struct CardFaces(HashMap<(Id, u32), &'static str>);

impl CardFaces {
    pub fn of(scene: &Scene) -> CardFaces {
        let mut face_of: HashMap<(Id, u32), &'static str> = HashMap::new();
        for (i, t) in scene.tris.iter().enumerate() {
            if let Some(plane) = scene.planes.get(i) {
                face_of.entry((t.owner, plane.saturating_add(1))).or_insert_with(|| scene.faces.get(i).unwrap_or(""));
            }
        }
        CardFaces(face_of)
    }
}

/// A picture of the 3D view: its pixels, and which element each one shows.
#[derive(Clone)]
pub struct Image {
    /// The picture's own pixels, which a half picture makes half the view's.
    pub width: u32,
    pub height: u32,
    /// The view's logical size in pixels, which picking and points use: the same as `width` and `height` unless the picture
    /// was made at a scale (a half picture while the camera moves).
    pub view_width: u32,
    pub view_height: u32,
    /// Row by row: red, green, blue and alpha. Empty for a GPU section's picking-only companion.
    pub rgba: Vec<u8>,
    /// Each pixel's triangle (`u32::MAX` for none), how near the camera the opaque surface there is (none in a wireframe),
    /// and each triangle's element.
    pub hit: Arc<Vec<u32>>,
    pub depth: Arc<Vec<f32>>,
    pub owners: Arc<Vec<Id>>,
    pub faces: Arc<Faces>,
    section_paint: Option<Arc<SectionPaint>>,
}

pub struct SectionPaint {
    base: Vec<u8>,
    edges: Vec<bool>,
}

impl Image {
    fn empty() -> Self {
        Self {
            width: 1,
            height: 1,
            view_width: 1,
            view_height: 1,
            rgba: vec![255; 4],
            hit: Arc::new(vec![u32::MAX]),
            depth: Arc::new(Vec::new()),
            owners: Arc::new(Vec::new()),
            faces: Arc::default(),
            section_paint: None,
        }
    }

    /// A section's or an elevation's picture as a card drew it from `mesh` of `scene` ([`crate::render::SectionCard`]): its
    /// pixels `rgba`, `width` by `height`, and at each pixel the plane and the element the card's ids give (each one more than
    /// its number in the scene's planes and the mesh's owners; 0 for none). It picks, selects, tints and is covered as the
    /// processor's picture is: each pixel's element and the face of it there, by its plane, and its ink as the edges a tint
    /// takes whole. It has no depths. An empty colour buffer requests picking only:
    /// the desktop keeps that section's actual image on the graphics card.
    pub fn from_card(width: u32, height: u32, rgba: Vec<u8>, ids: &[[u32; 2]], mesh: &gpu::Mesh, faces: &CardFaces) -> Image {
        let n = (width as usize).saturating_mul(height as usize);
        let face_of = &faces.0;
        // One slot for each element and plane a pixel shows, which the picture's `hit` points at.
        let mut slots: HashMap<[u32; 2], u32> = HashMap::new();
        let (mut owners, mut faces): (Vec<Id>, Vec<&'static str>) = (Vec::new(), Vec::new());
        let mut hit = vec![u32::MAX; n];
        let mut last = ([0, 0], u32::MAX);
        for (k, &[plane, owner]) in ids.iter().take(n).enumerate() {
            if [plane, owner] == last.0 {
                hit[k] = last.1;
                continue;
            }
            let Some(id) = owner.checked_sub(1).and_then(|o| mesh.owners.get(o as usize)).map(|o| o.id) else { continue };
            let slot = *slots.entry([plane, owner]).or_insert_with(|| {
                owners.push(id);
                faces.push(face_of.get(&(id, plane)).copied().unwrap_or(""));
                u32::try_from(owners.len() - 1).unwrap_or(u32::MAX)
            });
            last = ([plane, owner], slot);
            hit[k] = slot;
        }
        let mut rgba = rgba;
        let section_paint = (!rgba.is_empty()).then(|| {
            rgba.resize(n * 4, 255);
            let edges = rgba.as_chunks::<4>().0.iter().map(|px| Rgb(px[0], px[1], px[2]) != crate::render::PAPER).collect();
            Arc::new(SectionPaint { base: rgba.clone(), edges })
        });
        Image {
            width,
            height,
            section_paint,
            rgba,
            hit: Arc::new(hit),
            depth: Arc::new(Vec::new()),
            owners: Arc::new(owners),
            faces: Arc::new(faces.into_iter().collect()),
            view_width: width,
            view_height: height,
        }
    }

    /// Whether the picture is the view's own size, not a scaled stand-in while the camera moves.
    pub fn is_full(&self) -> bool {
        self.width == self.view_width && self.height == self.view_height
    }

    /// Repaint a section's hover/selection without rebuilding geometry or visibility.
    /// Returns false for other images, whose shaded transparency needs a different compositor.
    /// Picking, face information and coverage remain those of the original image.
    pub fn retint_section(&mut self, tints: &[(Id, Rgb)]) -> bool {
        let Some(paint) = &self.section_paint else { return false };
        self.rgba.clone_from(&paint.base);
        let tints: BTreeMap<Id, Rgb> = tints.iter().copied().collect();
        for (k, px) in self.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let tint = self.hit.get(k).and_then(|t| self.owners.get(*t as usize)).and_then(|o| tints.get(o));
            if let Some(tint) = tint {
                let c = if paint.edges.get(k).copied().unwrap_or(false) { *tint } else { mix(Rgb(px[0], px[1], px[2]), *tint) };
                px[..3].copy_from_slice(&[c.0, c.1, c.2]);
            }
        }
        true
    }

    /// Whether pixel `i` (row by row) shows nothing: no surface there, nothing seen through, no line or point drawn over the
    /// paper. Where a background shows.
    pub fn empty_at(&self, i: usize) -> bool {
        self.hit.get(i).is_none_or(|t| *t == u32::MAX) && self.rgba.get(i * 4..i * 4 + 3) == Some(&[PAPER.0, PAPER.1, PAPER.2][..])
    }

    /// The picture's pixel at view point `(x, y)`: the view's coordinates, which a scaled picture maps to its own.
    fn index(&self, x: f64, y: f64) -> Option<usize> {
        let (vw, vh) = (f64::from(self.view_width.max(1)), f64::from(self.view_height.max(1)));
        if !(x >= 0.0 && y >= 0.0 && x < vw && y < vh) {
            return None;
        }
        let px = (x * f64::from(self.width) / vw) as usize;
        let py = (y * f64::from(self.height) / vh) as usize;
        (px < self.width as usize && py < self.height as usize).then(|| py * self.width as usize + px)
    }

    /// The view point at the middle of the picture's pixel `k`.
    fn view_at(&self, k: usize) -> (f64, f64) {
        let w = self.width.max(1) as usize;
        (
            ((k % w) as f64 + 0.5) * f64::from(self.view_width) / f64::from(self.width.max(1)),
            ((k / w) as f64 + 0.5) * f64::from(self.view_height) / f64::from(self.height.max(1)),
        )
    }

    /// Whether it is `other` to the pixel: its colours, and what each pixel picks, its face, and whether it's covered.
    #[cfg(any(test, feature = "oracles"))]
    pub fn same_as(&self, other: &Image) -> Result<(), String> {
        if (self.width, self.height) != (other.width, other.height) {
            return Err(format!("{}x{} against {}x{}", self.width, self.height, other.width, other.height));
        }
        for y in 0..self.height {
            for x in 0..self.width {
                let (fx, fy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                let k = 4 * (y as usize * self.width as usize + x as usize);
                let (a, b) = (self.rgba.get(k..k + 4), other.rgba.get(k..k + 4));
                let mine = (a, self.pick(fx, fy), self.face(fx, fy), self.covered(fx, fy));
                let theirs = (b, other.pick(fx, fy), other.face(fx, fy), other.covered(fx, fy));
                if mine != theirs {
                    return Err(format!("pixel ({x}, {y}): {mine:?} against {theirs:?}"));
                }
            }
        }
        Ok(())
    }

    /// A plane drawn into the picture taken through `cam`, as a work plane is shown: the patch of it from `lo` to `hi` (along
    /// `across` and `up` from `origin`, unit and square to each other) tinted, with grid lines `step` apart through `origin`
    /// and its outline, a pixel wide wherever it is seen. Each colour is premultiplied red, green, blue and alpha, laid over
    /// what is there. Only where no opaque surface stands nearer the camera than the plane: a form in front of it hides it,
    /// one behind it is seen through its tint ([`PlaneMark`]).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_plane(
        &mut self,
        cam: &Camera,
        origin: P3,
        axes: (P3, P3),
        (lo, hi): ((f64, f64), (f64, f64)),
        step: f64,
        fill: [u8; 4],
        grid: [u8; 4],
        edge: [u8; 4],
    ) {
        self.draw_marks(cam, &[PlaneMark { origin, axes, lo, hi, step, fill, grid, edge, edge_width: 1.0 }]);
    }

    /// `marks` drawn into the picture taken through `cam`, one over another, each where no opaque surface stands nearer.
    pub fn draw_marks(&mut self, cam: &Camera, marks: &[PlaneMark]) {
        let mut rgba = std::mem::take(&mut self.rgba);
        self.mark(&mut rgba, cam, marks);
        self.rgba = rgba;
    }

    /// `marks` drawn over `rgba` (red, green, blue and alpha, as big as this picture: this picture's pixels as they are
    /// shown), as [`draw_marks`](Self::draw_marks) draws them into it, hidden where this picture's opaque surfaces are nearer.
    pub fn mark(&self, rgba: &mut [u8], cam: &Camera, marks: &[PlaneMark]) {
        let (w, h) = (self.width as usize, self.height as usize);
        let mut acc = vec![[0.0f32; 4]; w * h];
        for m in marks {
            paint_mark(&mut acc, &self.depth, (w, h), cam, m);
        }
        // All of a pixel's marks laid over it at once, as the card blends them.
        for (px, c) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(&acc).filter(|(_, c)| c[3] > 0.0 || c[..3].iter().any(|v| *v > 0.0)) {
            let under = [f32::from(px[0]), f32::from(px[1]), f32::from(px[2]), 255.0];
            let out = laid(*c, under);
            for i in 0..3 {
                px[i] = out[i].round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    /// The line from `a` to `b` drawn into the picture taken through `cam`, `width` pixels wide in `color` (premultiplied red,
    /// green, blue and alpha, laid over what is there), where no opaque surface stands nearer than it by more than
    /// [`MARK_SLACK`] pixels' worth: a line a form stands in front of is hidden there, as a mark is.
    pub fn draw_line(&mut self, cam: &Camera, [a, b]: [P3; 2], width: f64, color: [u8; 4]) {
        let (w, h) = (self.width as usize, self.height as usize);
        let Some([a, b]) = cam.in_front(a, b) else { return };
        let (pa, pb) = (cam.project(a), cam.project(b));
        if ![pa.0, pa.1, pb.0, pb.1].iter().all(|v| v.is_finite()) {
            return;
        }
        // A step at most half a pixel along it on screen, each step's point found along the line in the model.
        let long = ((pb.0 - pa.0).hypot(pb.1 - pa.1) * 2.0).ceil().min(1e5) as usize + 1;
        let reach = (width / 2.0).max(0.5);
        let mut done = vec![false; w * h];
        for i in 0..=long {
            let t = i as f64 / long as f64;
            let (x, y, z) = cam.project(add(a, mul(sub(b, a), t)));
            if !(x.is_finite() && y.is_finite() && z.is_finite()) {
                continue;
            }
            let (x0, x1) = ((x - reach).floor().max(0.0) as usize, ((x + reach).ceil().max(0.0) as usize).min(w));
            let (y0, y1) = ((y - reach).floor().max(0.0) as usize, ((y + reach).ceil().max(0.0) as usize).min(h));
            for py in y0..y1 {
                for px in x0..x1 {
                    let k = py * w + px;
                    let (cx, cy) = (px as f64 + 0.5, py as f64 + 0.5);
                    if done[k] || (cx - x).abs() > reach || (cy - y).abs() > reach {
                        continue;
                    }
                    if self.depth.get(k).is_some_and(|s| s.is_finite() && f64::from(*s) > z + cam.slack(MARK_SLACK, z)) {
                        continue;
                    }
                    done[k] = true;
                    let keep = 1.0 - f32::from(color[3]) / 255.0;
                    for (v, c) in self.rgba[4 * k..4 * k + 3].iter_mut().zip(color) {
                        *v = (f32::from(c) + f32::from(*v) * keep).round().min(255.0) as u8;
                    }
                }
            }
        }
    }

    /// Whether a pixel is covered by model geometry, including linked elements and meshes
    /// without named faces. Canvas backgrounds may show through only where this is false.
    pub fn covered(&self, x: f64, y: f64) -> bool {
        self.index(x, y).and_then(|i| self.hit.get(i)).is_some_and(|t| *t != u32::MAX)
    }

    /// The point of the model's surface the pixel at `(x, y)` shows, through `cam`, the camera it was taken through: the
    /// nearest opaque surface there. None where nothing is, and in a wireframe, which has no surfaces.
    pub fn point(&self, cam: &Camera, x: f64, y: f64) -> Option<P3> {
        let k = self.index(x, y)?;
        let z = *self.depth.get(k)?;
        (z.is_finite()).then(|| cam.at_depth(self.view_at(k), f64::from(z)))
    }

    /// The element the pixel at `(x, y)` shows.
    pub fn pick(&self, x: f64, y: f64) -> Option<Id> {
        let t = *self.hit.get(self.index(x, y)?)?;
        self.owners.get(t as usize).copied().filter(|id| !crate::link::is_linked(*id))
    }

    /// The face of the element the pixel at `(x, y)` shows, as paint names it: `exterior` or `interior` for a wall's, `top` or
    /// `bottom` for a floor's, a roof's or a ceiling's, `all` for another's; none where it's on no face that can be painted.
    pub fn face(&self, x: f64, y: f64) -> Option<&'static str> {
        let t = *self.hit.get(self.index(x, y)?)?;
        self.faces.get(t as usize).filter(|f| !f.is_empty())
    }

    /// What of the picture `ids` show, for a preview that moves them (Move and Copy in a section): a mark for each of the
    /// picture's pixels, row by row: 0 where none of them shows, 2 on their outline (a pixel of theirs beside one that isn't,
    /// or at the picture's edge), 1 inside it. None when the picture shows none of them.
    pub fn silhouette(&self, ids: &[Id]) -> Option<Vec<u8>> {
        if ids.is_empty() {
            return None;
        }
        let ids: std::collections::HashSet<Id> = ids.iter().copied().collect();
        // Which triangles are theirs, asked once each rather than once a pixel.
        let theirs: Vec<bool> = self.owners.iter().map(|o| ids.contains(o) && !crate::link::is_linked(*o)).collect();
        let (w, h) = (self.width as usize, self.height as usize);
        let marked: Vec<bool> =
            (0..w * h).map(|k| self.hit.get(k).and_then(|t| theirs.get(*t as usize)).copied().unwrap_or(false)).collect();
        if !marked.contains(&true) {
            return None;
        }
        let at = |x: usize, y: usize| marked.get(y * w + x).copied().unwrap_or(false);
        Some(
            (0..w * h)
                .map(|k| {
                    let (x, y) = (k % w, k / w);
                    if !at(x, y) {
                        return 0;
                    }
                    let inside = x > 0 && x + 1 < w && y > 0 && y + 1 < h;
                    if inside && at(x - 1, y) && at(x + 1, y) && at(x, y - 1) && at(x, y + 1) { 1 } else { 2 }
                })
                .collect(),
        )
    }

    /// The elements the picture shows in the box from pixel `a` to `b`: those it shows only
    /// inside it, or with `crossing`, any of.
    pub fn in_box(&self, a: (f64, f64), b: (f64, f64), crossing: bool) -> Vec<Id> {
        let (lo, hi) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
        // Each element: whether all of it is inside, and whether any of it is.
        let mut seen: BTreeMap<Id, (bool, bool)> = BTreeMap::new();
        for (k, t) in self.hit.iter().enumerate() {
            let Some(&id) = self.owners.get(*t as usize).filter(|id| !crate::link::is_linked(**id)) else { continue };
            let (x, y) = self.view_at(k);
            let inside = (lo.0..=hi.0).contains(&x) && (lo.1..=hi.1).contains(&y);
            let e = seen.entry(id).or_insert((true, false));
            *e = (e.0 && inside, e.1 || inside);
        }
        seen.into_iter().filter(|(_, (all, any))| if crossing { *any } else { *all }).map(|(id, _)| id).collect()
    }

    /// Every element the picture shows.
    pub fn shows(&self) -> BTreeSet<Id> {
        self.hit.iter().filter_map(|t| self.owners.get(*t as usize).copied()).filter(|id| !crate::link::is_linked(*id)).collect()
    }

    /// The colour of the pixel at `(x, y)`; the paper's, off the picture.
    pub fn color(&self, x: f64, y: f64) -> Rgb {
        match self.index(x, y).and_then(|k| self.rgba.get(4 * k..4 * k + 3)) {
            Some([r, g, b]) => Rgb(*r, *g, *b),
            _ => PAPER,
        }
    }

    pub fn png(&self) -> Result<Vec<u8>, String> {
        let size = tiny_skia::IntSize::from_wh(self.width, self.height).ok_or("the picture's size is out of range")?;
        let pm = tiny_skia::Pixmap::from_vec(self.rgba.clone(), size).ok_or("the picture's size is out of range")?;
        pm.encode_png().map_err(|e| e.to_string())
    }
}

mod shape_picks;
pub use shape_picks::{ModelSnap, PlanSnap, ShapeEdge, ShapePicks, ShapeSnap, on_floor_top};

/// Where the line of sight through pixel `at` meets the plane of triangle `p`, element `id`'s: in perspective, in front of the eye.
pub(crate) fn surface_of(cam: &Camera, at: (f64, f64), id: Id, p: &[P3; 3]) -> Option<Surface> {
    let n = unit(cross(sub(p[1], p[0]), sub(p[2], p[0])));
    let on = cam.unproject(at);
    let eye = cam.eye();
    let (from, along) = match eye {
        Some(eye) => (eye, unit(sub(on, eye))),
        None => (on, mul(cam.axes().0, -1.0)),
    };
    let facing = dot(along, n);
    let t = dot(sub(p[0], from), n) / facing;
    let normal = if facing > 0.0 { mul(n, -1.0) } else { n };
    (facing.abs() > 1e-9 && t.is_finite() && (eye.is_none() || t > 0.0)).then(|| Surface { id, at: add(from, mul(along, t)), normal })
}

/// Where the line of sight through pixel `at` meets level `id`'s plane, of `levels` (each a level, its name and its plane's corners).
pub(crate) fn on_level(levels: &[(Id, String, [P3; 4])], cam: &Camera, at: (f64, f64), id: Id) -> Option<Surface> {
    let (.., c) = levels.iter().find(|(l, ..)| *l == id)?;
    surface_of(cam, at, id, &[c[0], c[1], c[2]])
}

impl Scene {
    /// The surface pixel `at` of `image`, a picture of this scene through `cam`, shows: a triangle's, or a level's plane where it
    /// shows the level's mark; none where it shows nothing, or a scan's point.
    pub fn surface_in(&self, image: &Image, cam: &Camera, at: (f64, f64)) -> Option<Surface> {
        let t = *image.hit.get(image.index(at.0, at.1)?)? as usize;
        match self.tris.get(t) {
            Some(tri) => surface_of(cam, at, tri.owner, &tri.p),
            None => on_level(&self.levels, cam, at, *image.owners.get(t)?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daylight_channels_respect_incidence_and_the_response_of_the_finish() {
        let light = Lighting { ambient: [0., 0.6, 0.8], direct: [1., 0.4, 0.] };
        let face = light.reflected(Some(Response { color: [200; 3], ambient: 50, diffuse: 25 }));
        let grey = Rgb(200, 200, 200);
        assert_eq!(face.shade(grey, 0.), Rgb(0, 60, 80));
        assert_eq!(face.shade(grey, 1.), Rgb(50, 80, 80));
        assert_eq!(face.shade(grey, 0.5), Rgb(25, 70, 80));
        assert_eq!(light.shade(grey, 1.), Rgb(200, 200, 160));
        assert_eq!(Lighting::new(&Look::default()).shade(grey, 0.), Rgb(124, 124, 124));
    }

    #[test]
    fn roof_bearings_keep_the_layer_on_both_slopes_and_paint_only_the_soffit() {
        use crate::model::{Material, Roof, RoofType};
        use serde_json::json;

        let mut m = Model::new("Barn");
        m.materials.insert("Slate".into(), Material { color: [72, 81, 103], ..Default::default() });
        m.materials.insert("Lining".into(), Material { color: [225, 209, 147], ..Default::default() });
        let layer = Layer { material: "Slate".into(), thickness: 120., ..Default::default() };
        m.types.roof.insert("Fold".into(), RoofType { thickness: 120., layers: vec![layer], framing: None });
        let mut roof: Roof = serde_json::from_value(json!({
            "type":"Fold", "level":m.guid(m.levels()[0].0),
            "boundary":[[0,0],[7000,0],[7000,4000],[0,4000]],
            "slope":25, "slopes":[25,0,40,0], "gables":[1,3], "pivot_offsets":[300,150,200,150]
        }))
        .unwrap();
        roof.params.insert(paint::KEY.into(), json!({"bottom":"Lining"}));
        let id = m.insert(Element::Roof(roof));
        let scene = Scene::new(&m);
        let mut seen = [false; 3];
        for (i, t) in scene.tris.iter().enumerate().filter(|(_, t)| t.owner == id) {
            match scene.faces.get(i) {
                Some("top") => {
                    assert_eq!(t.color, Rgb(72, 81, 103));
                    assert_eq!(finish_of(&m, t.tex), Some("Slate"));
                    let n = cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0]));
                    seen[usize::from(n[1] > 0.)] = true;
                }
                Some("bottom") => {
                    assert_eq!(t.color, Rgb(225, 209, 147));
                    assert_eq!(finish_of(&m, t.tex), Some("Lining"));
                    seen[2] = true;
                }
                _ => {}
            }
        }
        assert_eq!(seen, [true; 3]);
    }

    #[test]
    fn part_shadow_only_the_requested_form_casts_and_the_receiver_can_opt_out() {
        use serde_json::json;
        // At 45 degrees from +X, the box at x = 200 and z = 200 shades the centre of the base.
        // It is invisible to the shadow ray only when its policy says so. Both pieces share one owner.
        let draw = |cast: &str, receive: bool| {
            let mut m = Model::new("Sun");
            let object = serde_json::from_value(json!({
                "types":{"T":{}},
                "forms":[
                    {"profile":[[-300,-300],[300,-300],[300,300],[-300,300]],"from":-20,"to":0,
                        "shadow":{"cast":"off","receive":receive}},
                    {"profile":[[115,-85],[285,-85],[285,85],[115,85]],"from":180,"to":200,
                        "shadow":{"cast":cast,"receive":true}}
                ]
            }))
            .unwrap();
            m.objects.insert("Sample".into(), object);
            let level = m.guid(m.levels()[0].0);
            let component = serde_json::from_value(json!({"object":"Sample","variant":"T","level":level,"at":[0,0]})).unwrap();
            let id = m.insert(Element::Component(component));
            let scene = Scene::new(&m);
            let mut look = Look::default();
            look.sun.shadows = true;
            look.sun.azimuth = 0.;
            look.sun.altitude = 45.;
            let camera = Camera { width: 128, height: 128, azimuth: 0., elevation: 90., target: [0.; 3], scale: 0.15, lens: None };
            let map = document::sun::Map::new(&scene, &look, &camera.projector(), &|| false);
            assert_eq!(map.is_some_and(|s| s.occluded([0., 0., 0.])), cast != "off");
            let image = scene.render_in(&camera, &[], &look);
            let centre = 64 * 128 + 64;
            assert_eq!(image.owners[image.hit[centre] as usize], id);
            (scene.tris.len(), image.rgba[centre * 4], image.depth[centre])
        };
        let lit = draw("off", true);
        let shade = draw("on", true);
        let ignored = draw("on", false);
        let normal = draw("auto", true);
        assert!(lit.0 > 0);
        assert_eq!(shade, normal);
        assert_eq!((lit.0, lit.2), (shade.0, shade.2));
        assert_eq!((lit.0, lit.2), (ignored.0, ignored.2));
        assert!(shade.1 < lit.1, "the receiver should darken");
        assert_eq!(lit.1, ignored.1);
    }

    #[test]
    fn a_framing_members_top_and_bottom_are_one_face_each_and_two_members_never_share_one() {
        use crate::object::visibility::MEMBER;
        // A plate 2 m long and a stud standing on it: their triangles as a scene numbers their faces.
        let member = |ring: Vec<P2>, z0: f64, z1: f64| Solid::Prism {
            owner: 100002,
            color: Rgb(0, 0, 0),
            tex: 0,
            ring,
            bottom: Plane::flat(z0),
            top: Plane::flat(z1),
            curve: None,
            part: 0,
            vis: MEMBER,
        };
        let plate = member(vec![P2(0.0, 0.0), P2(2000.0, 0.0), P2(2000.0, 89.0), P2(0.0, 89.0)], 0.0, 38.0);
        let stud = member(vec![P2(0.0, 0.0), P2(38.0, 0.0), P2(38.0, 89.0), P2(0.0, 89.0)], 38.0, 2400.0);
        let mut tris = Vec::new();
        plate.tris(&mut tris);
        let n = tris.len();
        stud.tris(&mut tris);
        let planes = planes(&tris);
        let face = |range: std::ops::Range<usize>, z: f64| -> BTreeSet<usize> {
            range.filter(|i| tris[*i].p.iter().all(|p| (p[2] - z).abs() < 1e-9)).map(|i| planes[i]).collect()
        };
        assert_eq!(face(0..n, 38.0).len(), 1, "the plate's top is one face, no diagonal across it");
        assert_eq!(face(0..n, 0.0).len(), 1, "and its bottom");
        assert!(face(0..n, 38.0).is_disjoint(&face(n..tris.len(), 38.0)), "the stud's foot is no part of the plate's top");
    }

    #[test]
    fn a_grounds_texture_lies_in_plan_so_one_paving_runs_over_its_folds() {
        let tri = |p: [P3; 3]| Tri { p, owner: 100000, color: Rgb(0, 0, 0), tex: 0, curve: None, face: None, vis: 0, part: 0 };
        let flat = tri([[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [0.0, 1000.0, 0.0]]);
        // 30° up: still a ground, so the same plan's axes, and one paving over both.
        let graded = tri([[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [0.0, 1000.0, 577.0]]);
        assert_eq!(basis(&flat, 0.0)[..2], basis(&graded, 0.0)[..2], "a graded ground takes the plan's axes");
        // A wall's face keeps its own: across level in it, up it.
        let wall = tri([[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [0.0, 0.0, 1000.0]]);
        assert_ne!(basis(&flat, 0.0)[..2], basis(&wall, 0.0)[..2], "a wall's courses run level along it");
        // Turned by the element's pattern angle, degrees counter-clockwise, as `fill_pattern` draws it: the across axis
        // goes from east to north-east at 45°, and a wall is untouched by it.
        let [across, up, _] = basis(&flat, 45.0);
        assert!(across[0] > 0.70 && across[1] > 0.70 && across[2] == 0.0, "{across:?}");
        assert!(up[0] < -0.70 && up[1] > 0.70, "{up:?}");
        assert_eq!(basis(&wall, 45.0), basis(&wall, 0.0), "a wall's texture is the world's, not the pattern's");
    }

    #[test]
    fn background_coverage_includes_geometry_without_a_named_face() {
        let image = Image {
            width: 2,
            height: 1,
            view_width: 2,
            view_height: 1,
            rgba: vec![255; 8],
            hit: Arc::new(vec![0, u32::MAX]),
            depth: Arc::new(vec![1.0, f32::INFINITY]),
            owners: Arc::new(vec![Id::MAX]),
            faces: Arc::new([""].into_iter().collect()),
            section_paint: None,
        };
        assert!(image.covered(0.0, 0.0));
        assert_eq!(image.face(0.0, 0.0), None);
        assert_eq!(image.pick(0.0, 0.0), None, "linked geometry is covered even though it cannot be picked");
        assert!(!image.covered(1.0, 0.0));
        assert!(!image.covered(-1.0, 0.0));
        assert!(!image.covered(2.0, 0.0));
    }

    #[test]
    fn a_picture_draws_every_point_up_to_its_budget_and_an_even_share_past_it() {
        assert_eq!((every(0), every(1), every(DRAWN)), (1, 1, 1));
        assert_eq!((every(DRAWN + 1), every(2 * DRAWN), every(5 * DRAWN - 1)), (2, 2, 5));
        assert!((1..=6).all(|k| (k * DRAWN + 7).div_ceil(every(k * DRAWN + 7)) <= DRAWN));
    }

    #[test]
    fn coplanar_triangles_share_a_plane_and_degenerate_ones_each_their_own() {
        let tri = |p: [P3; 3]| Tri { p, owner: 1, color: EDGE, tex: 0, curve: None, face: None, vis: 0, part: 0 };
        // A face's triangles a micron off its plane, as a file rounds them, are one plane;
        // triangles with no area are each their own, and many of them stay quick.
        let mut tris: Vec<Tri> = (0..200)
            .map(|k| {
                let (x, e) = (f64::from(k) * 100.0, f64::from(k % 7) * 1e-4);
                tri([[x, 0.0, 1000.0 + e], [x + 100.0, 0.0, 1000.0], [x, 100.0, 1000.0 - e]])
            })
            .collect();
        tris.extend((0..20_000).map(|k| tri([[f64::from(k), 0.0, 0.0]; 3])));
        let started = std::time::Instant::now();
        let ids = planes(&tris);
        assert!(started.elapsed().as_secs_f64() < 10.0, "{:?}: a hang, not a slow machine", started.elapsed());
        assert!(ids.iter().take(200).all(|id| *id == ids[0]), "one plane");
        let degenerate: std::collections::BTreeSet<usize> = ids.iter().skip(200).copied().collect();
        assert_eq!(degenerate.len(), 20_000);
    }

    /// A cylinder of `n` sides standing on the origin, turned out: its `n` top triangles, its `n`
    /// bottom ones, then its `2n` sides. The last corner of a ring is a hair off the first, as a
    /// file's rounding leaves it. Four sides make a box.
    fn cylinder(n: usize, r: f64, h: f64) -> Vec<[P3; 3]> {
        let ring = |z: f64, k: usize| {
            let (s, c) = (k as f64 * std::f64::consts::TAU / n as f64).sin_cos();
            [r * c, r * s, z]
        };
        let (mut top, mut bottom, mut sides) = (Vec::new(), Vec::new(), Vec::new());
        for k in 0..n {
            let (a, b, c, d) = (ring(0.0, k), ring(0.0, k + 1), ring(h, k), ring(h, k + 1));
            top.push([[0.0, 0.0, h], c, d]);
            bottom.push([[0.0, 0.0, 0.0], b, a]);
            sides.extend([[a, b, d], [a, d, c]]);
        }
        [top, bottom, sides].concat()
    }

    #[test]
    fn a_meshs_facets_that_turn_little_read_as_one_surface_and_its_creases_keep_their_edges() {
        let mesh = |owner, tris: Vec<[P3; 3]>| Solid::Mesh {
            owner,
            color: EDGE,
            tex: 0,
            caps: tris.len(),
            round: false,
            shared: false,
            cut: false,
            tris,
            vis: 0,
            part: 0,
        };
        // Each cylinder's planes: its sides one surface where they turn 20° or less at their edges,
        // else a plane to each side; and a plane to each cap, however many triangles make it.
        for (n, planes_of) in [(4, 6), (8, 10), (16, 18), (20, 3), (24, 3), (64, 3)] {
            let mut out = Vec::new();
            mesh(1, cylinder(n, 200.0, 450.0)).tris(&mut out);
            let ids = planes(&out);
            let (top, bottom, sides) = (&ids[..n], &ids[n..2 * n], &ids[2 * n..]);
            assert!(top.iter().all(|id| *id == top[0]) && bottom.iter().all(|id| *id == bottom[0]), "{n} sides: a cap is one plane");
            assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), planes_of, "{n} sides: {ids:?}");
            assert!(top[0] != bottom[0] && !sides.contains(&top[0]) && !sides.contains(&bottom[0]), "{n} sides: the caps keep their edges");
        }
        // Two forms of one element, one on the other, each its own surface where their facets touch.
        let n = 24;
        let mut out = Vec::new();
        for _ in 0..2 {
            mesh(1, cylinder(n, 200.0, 450.0)).tris(&mut out);
        }
        let ids = planes(&out);
        assert_ne!(ids[2 * n], ids[6 * n], "{ids:?}");
        // A mesh as big as a file may bring stays quick.
        let started = std::time::Instant::now();
        let mut out = Vec::new();
        mesh(1, cylinder(25_000, 200.0, 450.0)).tris(&mut out);
        let (ids, normals) = (planes(&out), corner_normals(&out));
        assert!(started.elapsed().as_secs_f64() < 10.0, "{:?}: a hang, not a slow machine", started.elapsed());
        assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), 3);
        assert_eq!(normals.iter().flatten().count(), 50_000, "its sides, and not its caps");
        // Corners that aren't numbers, and triangles with no area, join nothing, and don't crash it.
        let odd = [[[f64::NAN; 3]; 3], [[f64::INFINITY; 3]; 3], [[1e300, 0.0, 0.0], [-1e300, 1e300, 0.0], [0.0; 3]], [[0.0; 3]; 3]];
        let (curves, faces) = facets(&odd);
        assert!(curves.iter().all(Option::is_none));
        assert_eq!(faces, vec![None; 4]);
    }

    #[test]
    fn a_curves_corners_take_the_normals_of_the_surface_they_are_on() {
        let n = 24;
        let mut out = Vec::new();
        Solid::Mesh {
            owner: 1,
            color: EDGE,
            tex: 0,
            caps: 0,
            round: false,
            shared: false,
            cut: false,
            tris: cylinder(n, 200.0, 450.0),
            vis: 0,
            part: 0,
        }
        .tris(&mut out);
        let normals = corner_normals(&out);
        // Its caps are flat faces: none. Each corner of its sides points straight out from the axis, the top
        // ones as the bottom ones (two triangles meet at some corners, one at others).
        assert!(normals[..2 * n].iter().all(Option::is_none));
        for (t, ns) in out[2 * n..].iter().zip(&normals[2 * n..]) {
            for (p, v) in t.p.iter().zip(ns.as_deref().unwrap()) {
                assert!(dot(*v, unit([p[0], p[1], 0.0])) > 1.0 - 1e-9, "{p:?} {v:?}");
            }
        }
        // A cone on it, a surface of its own: the ring they share keeps a step, the sides' corners
        // level and the cone's tilted up, its apex straight up.
        let ring = |k: usize| {
            let (s, c) = (k as f64 * std::f64::consts::TAU / n as f64).sin_cos();
            [200.0 * c, 200.0 * s, 450.0]
        };
        let mut roofed = cylinder(n, 200.0, 450.0);
        roofed.extend((0..n).map(|k| [ring(k), ring(k + 1), [0.0, 0.0, 850.0]]));
        let mut out = Vec::new();
        Solid::Mesh { owner: 1, color: EDGE, tex: 0, caps: 0, round: false, shared: false, cut: false, tris: roofed, vis: 0, part: 0 }
            .tris(&mut out);
        let normals = corner_normals(&out);
        let normal = |i: usize| normals[i].as_deref().unwrap();
        assert!((2 * n..4 * n).all(|i| normal(i).iter().all(|v| v[2].abs() < 1e-9)));
        assert!((4 * n..5 * n).all(|i| normal(i)[0][2] > 0.4 && normal(i)[1][2] > 0.4 && normal(i)[2][2] > 1.0 - 1e-9));
        // Triangles with corners that aren't numbers, or no area, have none, and don't crash it.
        let odd = |p: [P3; 3]| Tri { p, owner: 1, color: EDGE, tex: 0, curve: Some((1, 0)), face: None, vis: 0, part: 0 };
        let odd = [
            odd([[f64::NAN; 3]; 3]),
            odd([[f64::INFINITY; 3]; 3]),
            odd([[0.0; 3]; 3]),
            odd([[1e300, 0.0, 0.0], [-1e300, 1e300, 0.0], [0.0; 3]]),
        ];
        assert!(corner_normals(&odd).iter().all(Option::is_none));
    }

    #[test]
    fn a_section_cuts_a_tube_in_its_ring_an_oblique_one_in_an_ellipse_and_leaves_other_meshes_whole() {
        use crate::runs::Geom;
        // A pipe 200 across along east at 500 up, from x = 0 to 4000, and a section 2000 along it, level and then at 45°.
        let g = Geom {
            half_angle: 0.0,
            in_plan: false,
            tangent_segments: None,
            a: [0.0, 0.0, 500.0],
            b: [4000.0, 0.0, 500.0],
            width: 200.0,
            depth: 200.0,
            round: true,
        };
        let (tris, caps) = g.tube();
        let tube =
            |cut| Solid::Mesh { owner: 1, color: EDGE, tex: 0, tris: tris.clone(), caps, round: true, shared: false, cut, vis: 0, part: 0 };
        let extent = |rings: &[Vec<P2>]| {
            let pts: Vec<P2> = rings.iter().flatten().copied().collect();
            let (lo, hi) = pts.iter().fold((P2(f64::MAX, f64::MAX), P2(f64::MIN, f64::MIN)), |(lo, hi), q| {
                (P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1)))
            });
            (hi.0 - lo.0, hi.1 - lo.1, lo.0, lo.1)
        };
        let square = tube(true).cuts(P2(2000.0, -1000.0), P2(0.0, 1.0), 2000.0);
        assert_eq!(square.len(), 1);
        let (w, h, x0, z0) = extent(&square);
        assert!(
            (w - 200.0).abs() < 1e-6 && (h - 200.0).abs() < 1e-6 && (x0 - 900.0).abs() < 1e-6 && (z0 - 400.0).abs() < 1e-6,
            "{w} {h} {x0} {z0}"
        );
        // A regular 24-gon in a circle of radius 100: its area, and counter-clockwise.
        let area = 12.0 * 100.0 * 100.0 * (std::f64::consts::TAU / 24.0).sin();
        assert!((geom::area(&square[0]) - area).abs() < 1e-6 * area, "{}", geom::area(&square[0]));
        // Slanting, its ring is longer along the line by 1 / sin 45°, as high as before.
        let slanted = tube(true).cuts(P2(1000.0, -1000.0), P2(1.0, 1.0).unit(), 3000.0);
        let (w, h, ..) = extent(&slanted);
        assert!((w - 200.0 * 2f64.sqrt()).abs() < 1e-6 && (h - 200.0).abs() < 1e-6, "{w} {h}");
        // Past the section's end it is clipped; clear of the pipe, or not allowed to be cut, it leaves nothing.
        let (w, ..) = extent(&tube(true).cuts(P2(2000.0, -1000.0), P2(0.0, 1.0), 1050.0));
        assert!((w - 150.0).abs() < 1e-6, "{w}");
        // A line that starts inside the pipe cuts what is past its start only.
        let (w, _, x0, _) = extent(&tube(true).cuts(P2(2000.0, -50.0), P2(0.0, 1.0), 2000.0));
        assert!((w - 150.0).abs() < 1e-6 && x0.abs() < 1e-6, "{w} {x0}");
        assert!(tube(true).cuts(P2(2000.0, -1000.0), P2(0.0, 1.0), 500.0).is_empty());
        assert!(tube(true).cuts(P2(5000.0, -1000.0), P2(0.0, 1.0), 2000.0).is_empty());
        assert!(tube(false).cuts(P2(2000.0, -1000.0), P2(0.0, 1.0), 2000.0).is_empty());
        // A plane that lies in a face of a convex mesh (vertices exactly in it, no edge crossing it) gives that face.
        let corner = |x: f64, y: f64, z: f64| [x, y, z];
        let (a, b, c, d) = (corner(0.0, -100.0, 0.0), corner(200.0, -100.0, 0.0), corner(200.0, 100.0, 0.0), corner(0.0, 100.0, 0.0));
        let (e, f, g, h) =
            (corner(0.0, -100.0, 200.0), corner(200.0, -100.0, 200.0), corner(200.0, 100.0, 200.0), corner(0.0, 100.0, 200.0));
        let tris = vec![
            [a, c, b],
            [a, d, c],
            [e, f, g],
            [e, g, h],
            [a, b, f],
            [a, f, e],
            [b, c, g],
            [b, g, f],
            [c, d, h],
            [c, h, g],
            [d, a, e],
            [d, e, h],
        ];
        let cube = Solid::Mesh { owner: 1, color: EDGE, tex: 0, tris, caps: 0, round: false, shared: false, cut: true, vis: 0, part: 0 };
        let (w, h, ..) = extent(&cube.cuts(P2(0.0, 100.0), P2(1.0, 0.0), 1000.0));
        assert!((w - 200.0).abs() < 1e-6 && (h - 200.0).abs() < 1e-6, "{w} {h}");
        // A section along the pipe cuts it lengthwise: a strip as long as the pipe is and as high as it is round.
        let along = tube(true).cuts(P2(0.0, 0.0), P2(1.0, 0.0), 4000.0);
        let (w, h, ..) = extent(&along);
        assert!((w - 4000.0).abs() < 1e-6 && (h - 200.0).abs() < 1e-6, "{w} {h}");
    }
}
