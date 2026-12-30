//! Associative operations are evaluated in model coordinates, before view
//! filtering. The operator stays intact and need not be visible in the view.
//! No triangles or cache keys are part of the project file.

use crate::csg::{self, Meter};
use crate::model::{Element, Id, Model};
use crate::render::Rgb;
use crate::solid_operations::{Kind, Surface};
use crate::view3d::{P3, Solid, cross, dot, sub};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, OnceLock};

type State = (u64, u64);
type Triangle = [P3; 3];

/// Checking a command may prove that its edits did not touch any operand.
/// Keep that proof local to the exact version checked. An unvalidated edit
/// to the same model cannot reuse it.
#[derive(Default)]
pub(crate) struct Cache {
    origin: OnceLock<(State, State)>,
    bodies: Arc<Mutex<Results>>,
}

impl Clone for Cache {
    fn clone(&self) -> Self {
        Self { origin: OnceLock::new(), bodies: Arc::clone(&self.bodies) }
    }
}

impl Model {
    pub(crate) fn cut_state(&self) -> State {
        let state = self.elements.state();
        self.derived.cuts.origin.get().filter(|(at, _)| *at == state).map_or(state, |(_, original)| *original)
    }

    /// A freestanding instance can move without changing any other solid.
    /// The plan still needs to update the object's dimension witnesses.
    pub fn independent_move(&self, before: &Model, id: Id) -> bool {
        let (Some(Element::Component(a)), Some(Element::Component(b))) = (before.elements.get(id), self.elements.get(id)) else {
            return false;
        };
        let guid = self.guid(id);
        if a.host.is_some() || a.adaptive.is_some() || a.panel.is_some() || !a.solid_cuts.is_empty() || guid != before.guid(id) {
            return false;
        }
        let mut moved = a.clone();
        moved.at = b.at;
        moved == *b
            && !self.solid_operations.contains_key(&guid)
            && !self.solid_operations.values().flatten().any(|op| op.operator == guid)
            && before.lookup().referrers(&guid).all(|r| matches!(self.elements.get(r), Some(Element::Dimension3D(_) | Element::View3D(_))))
    }

    /// Called only with the journal from changed_since, which has already
    /// compared the settings, materials, object library and operation graph.
    pub(crate) fn keep_unchanged_cuts(&self, before: &Model, changed: &BTreeSet<Id>) {
        if self.elements.base() != before.elements.state() {
            return;
        }
        let untouched = |&id: &Id| {
            if self.elements.guid(id) != before.elements.guid(id) {
                return false;
            }
            let (a, b) = (before.elements.get(id), self.elements.get(id));
            if a == b {
                return true;
            }
            if let (Some(old), Some(new)) = (before.sheet(id), self.sheet(id)) {
                let mut renamed = old.clone();
                renamed.name.clone_from(&new.name);
                return &renamed == new;
            }
            match (a, b) {
                (Some(Element::Door(x)), Some(Element::Door(y))) | (Some(Element::Window(x)), Some(Element::Window(y))) => {
                    let mut marked = x.clone();
                    marked.mark.clone_from(&y.mark);
                    &marked == y
                }
                _ => self.independent_move(before, id),
            }
        };
        if changed.iter().all(untouched) {
            let _ = self.derived.cuts.origin.set((self.elements.state(), before.cut_state()));
        }
    }

    pub fn solid_target(&self, id: Id) -> bool {
        !self.solid_operations.is_empty() && self.elements.guid(id).is_some_and(|g| self.solid_operations.contains_key(&g))
    }
}

/// Results are bounded across undo snapshots. Every lookup also checks the
/// non-element inputs, including changes made outside a command.
#[derive(Default)]
struct Results {
    by_id: BTreeMap<Id, Arc<Body>>,
    stamp: Option<Inputs>,
    count: usize,
}

struct Inputs {
    state: State,
    options: crate::model_options::Revision,
    operations: crate::solid_operations::Identity,
    materials: crate::shared::Identity<BTreeMap<String, crate::model::Material>>,
    types: crate::shared::Identity<crate::model::Types>,
    objects: crate::shared::Identity<BTreeMap<String, crate::object::ObjectDefinition>>,
}

impl Inputs {
    fn applies(&self, m: &Model) -> bool {
        self.state == m.cut_state()
            && self.options.is_of(m)
            && self.operations.is_of(&m.solid_operations)
            && self.types.is_of(&m.types)
            && self.objects.is_of(&m.objects)
            && self.materials.is_of(&m.materials)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Finish {
    color: Rgb,
    tex: u32,
    vis: u32,
    part: u32,
}

#[derive(Default, Clone)]
struct Body {
    faces: Vec<Triangle>,
    paint: Vec<Finish>,
}

fn bounds(faces: &[Triangle]) -> [P3; 2] {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in faces.iter().flatten() {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    [lo, hi]
}

fn separate(a: &[Triangle], b: &[Triangle], op: Kind) -> bool {
    let [al, ah] = bounds(a);
    let [bl, bh] = bounds(b);
    (0..2).any(|k| ah[k] < bl[k] || bh[k] < al[k])
        || (op != Kind::SubtractDown && ah[2] < bl[2])
        || (op != Kind::SubtractUp && bh[2] < al[2])
}

impl Body {
    fn from_solid(s: &Solid) -> Self {
        let mut faces = s.triangles();
        let Some(&[origin, ..]) = faces.first() else { return Self::default() };
        let signed: f64 = faces.iter().map(|&[a, b, c]| dot(sub(a, origin), cross(sub(b, a), sub(c, a)))).sum();
        if signed < 0. {
            for f in &mut faces {
                f.swap(1, 2);
            }
        }
        let (Solid::Box { color, tex, .. }
        | Solid::Mesh { color, tex, .. }
        | Solid::Prism { color, tex, .. }
        | Solid::Slab { color, tex, .. }) = s;
        let paint = vec![Finish { color: *color, tex: *tex, vis: s.vis(), part: s.part() }; faces.len()];
        Self { faces, paint }
    }

    fn apply(&mut self, other: &Self, kind: Kind, surface: Surface, own: Option<Finish>, meter: &mut Meter) -> Result<(), String> {
        let disjoint = self.faces.is_empty() || other.faces.is_empty() || separate(&self.faces, &other.faces, kind);
        if disjoint {
            match kind {
                Kind::Union => {
                    self.faces.extend_from_slice(&other.faces);
                    self.paint.extend(other.paint.iter().map(|&p| new_face(p, own, surface)));
                }
                Kind::Intersect => *self = Self::default(),
                _ => {}
            }
            return Ok(());
        }
        let op = match kind {
            Kind::Subtract => csg::Operation::Subtract,
            Kind::SubtractUp => csg::Operation::SubtractUp,
            Kind::SubtractDown => csg::Operation::SubtractDown,
            Kind::Intersect => csg::Operation::Intersect,
            Kind::Union => csg::Operation::Union,
        };
        let mut result = csg::operate(&self.faces, &other.faces, op, meter)?;
        if result.target_sources.len() != result.target.len() || result.operator_sources.len() != result.operator.len() {
            return Err("solid operation lost face attributes".into());
        }
        let mut paint = Vec::with_capacity(result.target.len() + result.operator.len());
        for i in result.target_sources {
            paint.push(*self.paint.get(i).ok_or("solid operation lost target face")?);
        }
        for i in result.operator_sources {
            paint.push(new_face(*other.paint.get(i).ok_or("solid operation lost operator face")?, own, surface));
        }
        result.target.append(&mut result.operator);
        self.faces = result.target;
        self.paint = paint;
        Ok(())
    }

    fn solids(&self, id: Id) -> Vec<Solid> {
        let mut out = Vec::new();
        // Keep the triangle order deterministic, and the changed surfaces
        // assigned to the target even when their finish comes from an operator.
        let mut first = 0;
        while first < self.faces.len() {
            let p = self.paint[first];
            let mut end = first + 1;
            while end < self.faces.len() && self.paint[end] == p {
                end += 1;
            }
            out.push(Solid::Mesh {
                owner: id,
                color: p.color,
                tex: p.tex,
                tris: self.faces[first..end].to_vec(),
                caps: 0,
                round: false,
                shared: false,
                cut: true,
                vis: p.vis,
                part: p.part,
            });
            first = end;
        }
        out
    }
}

fn new_face(p: Finish, own: Option<Finish>, surface: Surface) -> Finish {
    match (surface, own) {
        (Surface::Target, Some(own)) => own,
        (_, Some(own)) => Finish { color: p.color, tex: p.tex & !crate::view3d::PART, ..own },
        _ => p,
    }
}

fn close_stair_piece(s: &mut Solid) {
    // Smooth undersides omit the shared sides of adjoining triangles for
    // display. Each prism has to be closed before boolean operations.
    if let Solid::Prism { curve, .. } = s
        && curve.is_some_and(|(_, radius)| radius < 0.)
    {
        *curve = None;
    }
}

fn result(m: &Model, id: Id, depth: usize) -> Result<Arc<Body>, String> {
    if depth > 32 {
        return Err("solid operation chain is too deep".into());
    }
    let store = &m.derived.cuts.bodies;
    if let Ok(cache) = store.lock()
        && cache.stamp.as_ref().is_some_and(|s| s.applies(m))
        && let Some(body) = cache.by_id.get(&id)
    {
        return Ok(Arc::clone(body));
    }
    let e = m.elements.get(id).ok_or("missing solid element")?;
    let mut meter = Meter::default();
    let mut body = Body::default();
    for mut s in crate::view3d::native_solids(m, id, e) {
        if s.owner() != id || (matches!(e, Element::Stair(_)) && s.part() as u8 == crate::stairs::PartKind::Headroom.tag()) {
            continue;
        }
        close_stair_piece(&mut s);
        let piece = Body::from_solid(&s);
        if body.faces.is_empty() {
            body = piece;
        } else {
            body.apply(&piece, Kind::Union, Surface::Operator, None, &mut meter)?;
        }
    }
    let own = body.paint.first().copied().ok_or_else(|| format!("element {id} has no solid geometry"))?;
    for link in crate::solid_operations::assigned(m, id) {
        // Vertical subtraction distributes over the individual treads.
        // Extruding the boundary of their union first generates hundreds
        // of narrow coplanar slivers before the operation even starts.
        if matches!(link.operation, Kind::SubtractUp | Kind::SubtractDown)
            && !m.solid_target(link.operator)
            && let Some(stair @ Element::Stair(_)) = m.elements.get(link.operator)
        {
            for mut solid in crate::view3d::native_solids(m, link.operator, stair) {
                if solid.owner() != link.operator || solid.part() as u8 == crate::stairs::PartKind::Headroom.tag() {
                    continue;
                }
                close_stair_piece(&mut solid);
                let piece = Body::from_solid(&solid);
                body.apply(&piece, link.operation, link.surface, Some(own), &mut meter)?;
            }
            continue;
        }
        let operator = result(m, link.operator, depth + 1)?;
        body.apply(&operator, link.operation, link.surface, Some(own), &mut meter)
            .map_err(|why| format!("solid operation {id} with {}: {why}", link.operator))?;
    }
    let body = Arc::new(body);
    if let Ok(mut cache) = store.lock() {
        if !cache.stamp.as_ref().is_some_and(|s| s.applies(m)) {
            *cache = Results {
                stamp: Some(Inputs {
                    state: m.cut_state(),
                    options: crate::model_options::Revision::of(m),
                    operations: m.solid_operations.identity(),
                    materials: m.materials.identity(),
                    types: m.types.identity(),
                    objects: m.objects.identity(),
                }),
                ..Default::default()
            };
        }
        // Keep only a bounded working set, even over long editing sessions.
        const CACHED_TRIANGLES: usize = 1_000_000;
        if cache.count + body.faces.len() <= CACHED_TRIANGLES && !cache.by_id.contains_key(&id) {
            cache.count += body.faces.len();
            cache.by_id.insert(id, Arc::clone(&body));
        }
    }
    Ok(body)
}

pub(crate) fn validate(m: &Model, id: Id) -> Result<(), String> {
    result(m, id, 0).map(|_| ())
}

/// A cutter needs the whole closed boundary, even when its faces have
/// different materials and the renderer groups them into separate meshes.
pub(crate) fn cutter(m: &Model, id: Id) -> Result<Vec<Triangle>, String> {
    result(m, id, 0).map(|body| body.faces.clone())
}

/// The target's finished solids, evaluated independently of visibility.
pub fn evaluate(m: &Model, target: Id) -> Result<Vec<Solid>, String> {
    result(m, target, 0).map(|body| body.solids(target))
}

#[derive(Default)]
pub(crate) struct Measures {
    pub volume: f64,
    pub top: f64,
    pub bottom: f64,
    pub edge: f64,
    pub plan: f64,
    pub finishes: BTreeSet<usize>,
}

pub(crate) fn measures(m: &Model, id: Id) -> Option<Measures> {
    if !m.solid_target(id) {
        return None;
    }
    let body = result(m, id, 0).ok()?;
    let (_, volume, _) = crate::view3d::shell_measures(&body.faces, None);
    let mut q = Measures { volume, ..Default::default() };
    for (&[a, b, c], paint) in body.faces.iter().zip(&body.paint) {
        let n = cross(sub(b, a), sub(c, a));
        let area = dot(n, n).sqrt() * 0.5;
        if n[2] > 1e-8 {
            q.top += area;
            q.plan += n[2] * 0.5;
        } else if n[2] < -1e-8 {
            q.bottom += area;
        } else {
            q.edge += area;
        }
        if let Some(i) = (paint.tex & crate::view3d::TEXTURE).checked_sub(1) {
            q.finishes.insert(i as usize);
        }
    }
    Some(q)
}
