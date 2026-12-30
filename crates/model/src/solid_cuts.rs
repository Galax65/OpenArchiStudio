//! Associative subtraction on placed objects. Operators are ordinary model
//! elements. Their visibility on the current view has no effect on a cut.
//! Work in the target frame, including for mirrored and tilted placements.

use crate::component_geometry::Built;
use crate::csg;
use crate::cut_bodies::Print;
use crate::cut_bodies::Printer;
use crate::model::Component;
use crate::model::Element;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Model;
use crate::object::Piece;
use crate::view3d::P3;
use crate::view3d::dot;
use crate::view3d::sub;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::sync::Arc;

type Mesh = Vec<[P3; 3]>;

/// An operator's solids where it stands, and their print.
#[derive(Default)]
struct Meshes {
    parts: Vec<(Mesh, [P3; 2])>,
    print: Print,
}

type Placed = std::sync::Arc<Meshes>;

impl Meshes {
    fn new(meshes: Vec<Mesh>) -> Placed {
        let mut print = Printer::new();
        for mesh in &meshes {
            print.add(&mesh.len());
            print.points(mesh.iter().flatten());
        }
        let parts = meshes
            .into_iter()
            .map(|mesh| {
                let bounds = span(&mesh);
                (mesh, bounds)
            })
            .collect();
        Placed::new(Meshes { parts, print: print.print() })
    }
}

const MAX_KEPT: usize = 400_000;

// Each view may reuse the same cutting wall or object hundreds of times.
// This cache belongs to one model snapshot. Drop it on the next change,
// including type edits whose effects do not touch an element directly.
#[derive(Default)]
pub(crate) struct Operators {
    options: Option<crate::model_options::Revision>,
    operations: Option<crate::solid_operations::Identity>,
    state: (u64, u64),
    layers: Option<crate::shared::Identity<crate::project_layers::Book>>,
    materials: Option<crate::shared::Identity<BTreeMap<String, crate::model::Material>>>,
    types: Option<crate::shared::Identity<crate::model::Types>>,
    objects: Option<crate::shared::Identity<BTreeMap<String, crate::object::ObjectDefinition>>>,
    meshes: HashMap<Id, Placed>,
    /// Walls' finished bodies as other walls are cut by them ([`wall_body`]), by the layer combination their joins are of.
    walls: HashMap<(Id, u32), Arc<Vec<Mesh>>>,
    triangles: usize,
}

impl Operators {
    fn current(&self, m: &Model) -> bool {
        self.state == m.cut_state()
            && self.options.as_ref().is_some_and(|o| o.is_of(m))
            && self.layers.as_ref().is_some_and(|l| l.is_of(&m.project_layers))
            && self.operations.as_ref().is_some_and(|key| key.is_of(&m.solid_operations))
            && self.materials.as_ref().is_some_and(|key| key.is_of(&m.materials))
            && self.types.as_ref().is_some_and(|key| key.is_of(&m.types))
            && self.objects.as_ref().is_some_and(|key| key.is_of(&m.objects))
    }

    /// Emptied, unless what it holds is of `m` as it is.
    fn bring_to(&mut self, m: &Model) {
        if !self.current(m) {
            *self = Self {
                state: m.cut_state(),
                options: Some(crate::model_options::Revision::of(m)),
                layers: Some(m.project_layers.identity()),
                operations: Some(m.solid_operations.identity()),
                materials: Some(m.materials.identity()),
                types: Some(m.types.identity()),
                objects: Some(m.objects.identity()),
                ..Default::default()
            };
        }
    }

    fn keep(&mut self, m: &Model, id: Id, meshes: &Placed) {
        self.bring_to(m);
        let count = meshes.parts.iter().map(|(mesh, _)| mesh.len()).sum::<usize>();
        if count + self.triangles <= MAX_KEPT && !self.meshes.contains_key(&id) {
            self.triangles += count;
            self.meshes.insert(id, meshes.clone());
        }
    }
}

/// In a local update the wall is made first, then its targets in parallel.
/// Keep exactly the solids that `Cuts::load` would ask for, before the view
/// splits them into layers. A view's private joins never define an operator.
pub(crate) fn remember_wall(m: &Model, id: Id, e: &Element, index: &crate::walls::Index, body: &[crate::view3d::Solid]) {
    let Some(lookup) = m.derived.made(&m.elements) else { return };
    let g = m.guid(id);
    let used = lookup.referrers(&g).any(|key| match m.elements.get(key) {
        Some(Element::Component(c)) => c.operators().contains(&g),
        Some(Element::Shell(s)) => s.operators().contains(&g),
        Some(Element::Morph(p)) => p.operators().contains(&g),
        _ => false,
    });
    if !used || m.solid_target(id) || !m.elements.get(id).is_some_and(|own| std::ptr::eq(own, e)) || !m.derived.model_index(m, index) {
        return;
    }
    let mut room = MAX_KEPT;
    if let Ok(cache) = m.derived.operators.lock()
        && cache.current(m)
    {
        if cache.meshes.contains_key(&id) {
            return;
        }
        room -= cache.triangles;
    }
    let mut meshes = Vec::with_capacity(body.len());
    for solid in body {
        let mesh = solid.triangles();
        if mesh.len() > room {
            return;
        }
        room -= mesh.len();
        meshes.push(mesh);
    }
    #[cfg(any(test, feature = "oracles"))]
    if crate::oracles::held() {
        let mut parts = crate::component_geometry::Components::new(m);
        let cold: Vec<_> = crate::view3d::lazy_solids(m, id, e, &mut parts).iter().map(|s| s.triangles()).collect();
        assert_eq!(meshes, cold, "operator differs from its unindexed solids");
    }
    let placed = Meshes::new(meshes);
    if let Ok(mut cache) = m.derived.operators.lock() {
        cache.keep(m, id, &placed);
    }
}

/// Wall `id`'s finished body, which other walls are cut by, its joins of layer combination `joins`: as `make` makes it, once for
/// a state of the model. A façade full of windows cuts each wall that meets it.
pub(crate) fn wall_body(m: &Model, id: Id, joins: u32, make: impl FnOnce() -> Vec<Mesh>) -> Arc<Vec<Mesh>> {
    let key = (id, joins);
    if let Ok(cache) = m.derived.operators.lock()
        && cache.current(m)
        && let Some(kept) = cache.walls.get(&key)
    {
        return Arc::clone(kept);
    }
    let made = Arc::new(make());
    if let Ok(mut cache) = m.derived.operators.lock() {
        cache.bring_to(m);
        let count = made.iter().map(Vec::len).sum::<usize>();
        if count + cache.triangles <= MAX_KEPT && !cache.walls.contains_key(&key) {
            cache.triangles += count;
            cache.walls.insert(key, Arc::clone(&made));
        }
    }
    made
}

impl Element {
    /// Can this element be used as an operator in a solid subtraction?
    pub fn can_cut_object(&self) -> bool {
        operator(self)
    }
}

pub fn operator(e: &Element) -> bool {
    matches!(
        e,
        Element::Wall(_)
            | Element::Column(_)
            | Element::StructuralColumn(_)
            | Element::Floor(_)
            | Element::Roof(_)
            | Element::Component(_)
            | Element::Shell(_)
            | Element::Morph(_)
    )
}

const MAX_DEPTH: usize = 32;

pub fn check(m: &Model, id: Id, c: &Component) -> Result<(), String> {
    check_target(m, id, &c.solid_cuts)
}

pub fn check_target(m: &Model, id: Id, operators: &[Guid]) -> Result<(), String> {
    if operators.is_empty() {
        return Ok(());
    }
    let mut path = BTreeSet::from([id]);
    let mut seen = BTreeSet::new();
    fn visit(m: &Model, operators: &[Guid], path: &mut BTreeSet<Id>, seen: &mut BTreeSet<Id>) -> Result<(), String> {
        let mut unique = BTreeSet::new();
        for &g in operators {
            let id = m.elements.id(g).ok_or("missing cutting element")?;
            if !unique.insert(id) {
                return Err(format!("repeated cutting element {id}"));
            }
            if !path.insert(id) || path.len() > MAX_DEPTH {
                return Err(format!("circular or too deeply nested cut at {id}"));
            }
            if seen.insert(id) {
                let e = m.elements.get(id).filter(|e| operator(e)).ok_or_else(|| format!("invalid cutting element {id}"))?;
                if let Element::Component(Component { solid_cuts, .. })
                | Element::Shell(crate::shells::Shell { solid_cuts, .. })
                | Element::Morph(crate::morphs::Morph { solid_cuts, .. }) = e
                {
                    visit(m, solid_cuts, path, seen)?;
                } else if let Element::Floor(f) = e {
                    visit(m, &f.solid_cuts, path, seen)?;
                    visit(m, &f.upward_cuts, path, seen)?;
                }
            }
            path.remove(&id);
        }
        Ok(())
    }
    visit(m, operators, &mut path, &mut seen)
        .map_err(|why| format!("{} {id}: {why}", m.elements.get(id).map_or("element", Element::category)))
}

fn span<const N: usize>(tris: &[[P3; N]]) -> [P3; 2] {
    let mut b = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    for p in tris.iter().flatten() {
        for k in 0..3 {
            b[0][k] = b[0][k].min(p[k]);
            b[1][k] = b[1][k].max(p[k]);
        }
    }
    b
}

/// Two placements may disagree by micrometres where their faces should
/// coincide. Classifying each vertex with a looser BSP tolerance is unsafe:
/// a long wall can straddle the tolerance far outside the object. Only snap
/// planar faces parallel to a local box face and close over the whole part.
/// Move shared vertices together, including on adjacent triangles.
fn aligned<'a>(mesh: &'a Mesh, bounds: &[P3; 2]) -> Cow<'a, Mesh> {
    use crate::view3d::{cross, unit};
    let mut fixes: HashMap<[u64; 3], P3> = HashMap::new();
    if mesh.len() <= 4096 {
        let centre: P3 = std::array::from_fn(|k| (bounds[0][k] + bounds[1][k]) * 0.5);
        for &[a, b, c] in mesh {
            let normal = unit(cross(sub(b, a), sub(c, a)));
            for k in 0..3 {
                if normal[k].abs() < 1. - 1e-10 {
                    continue;
                }
                let radius: f64 = (0..3).filter(|&j| j != k).map(|j| normal[j].abs() * (bounds[1][j] - bounds[0][j]) * 0.5).sum();
                for face in bounds {
                    let mut p = centre;
                    p[k] = face[k];
                    if dot(normal, sub(p, a)).abs() + radius > 0.005
                        || [a, b, c].iter().any(|q| (q[k] - p[k]).abs() > 0.05)
                        || [a, b, c].iter().all(|q| q[k] == p[k])
                    {
                        continue;
                    }
                    for q in [a, b, c] {
                        fixes.entry(q.map(f64::to_bits)).or_insert(q)[k] = p[k];
                    }
                }
            }
        }
    }
    if fixes.is_empty() {
        Cow::Borrowed(mesh)
    } else {
        Cow::Owned(mesh.iter().map(|tri| tri.map(|p| fixes.get(&p.map(f64::to_bits)).copied().unwrap_or(p))).collect())
    }
}

/// Use each operator once even in a diamond dependency. Visiting a node
/// inserts an empty entry first, so even unchecked input cannot recurse forever.
struct Cuts {
    placed: HashMap<Id, Placed>,
    meter: csg::Meter,
}

impl Cuts {
    fn visit(
        &mut self,
        m: &Model,
        operators: &[Guid],
        depth: usize,
        mut cut: impl FnMut(&Mesh, [P3; 2], &mut csg::Meter) -> Result<(), String>,
    ) -> Result<(), String> {
        if depth >= MAX_DEPTH {
            return Err("solid cut depth exceeded".into());
        }
        for &g in operators {
            let Some(meshes) = self.load(m, g, depth)? else { continue };
            for (mesh, bounds) in &meshes.parts {
                cut(mesh, *bounds, &mut self.meter)?;
            }
        }
        Ok(())
    }

    /// Operator `g`'s solids, `depth` operators down.
    fn load(&mut self, m: &Model, g: Guid, depth: usize) -> Result<Option<Placed>, String> {
        let Some(id) = m.elements.id(g) else { return Ok(None) };
        if !self.placed.contains_key(&id)
            && let Ok(cache) = m.derived.operators.lock()
            && cache.current(m)
            && let Some(hit) = cache.meshes.get(&id)
        {
            self.placed.insert(id, hit.clone());
        }
        if !self.placed.contains_key(&id) {
            let Some(e) = m.elements.get(id) else { return Ok(None) };
            self.placed.insert(id, Placed::default());
            let meshes = match e {
                _ if m.solid_target(id) => {
                    let triangles = crate::solid_results::cutter(m, id)?;
                    if triangles.is_empty() { Vec::new() } else { vec![triangles] }
                }
                Element::Component(other) => self.placed_body(m, other, depth)?,
                Element::Shell(other) => self.placed_body(m, other, depth)?,
                Element::Morph(other) => self.placed_body(m, other, depth)?,
                _ if operator(e) => {
                    let mut parts = crate::component_geometry::Components::new(m);
                    crate::view3d::lazy_solids(m, id, e, &mut parts).iter().map(|s| s.triangles()).collect()
                }
                _ => Vec::new(),
            };
            let meshes = Meshes::new(meshes);
            if let Ok(mut cache) = m.derived.operators.lock() {
                cache.keep(m, id, &meshes);
            }
            self.placed.insert(id, meshes);
        }
        Ok(self.placed.get(&id).cloned())
    }

    /// What cutting `e` is made of, `depth` operators down.
    fn print(&mut self, m: &Model, e: &impl Built, supports: &[Id], depth: usize) -> Result<Print, String> {
        if depth >= MAX_DEPTH {
            return Err("solid cut depth exceeded".into());
        }
        let mut print = Printer::new();
        let frame = e.placement(m);
        print.points(std::iter::once(&frame.origin).chain(&frame.axes));
        for &id in supports {
            let prism = crate::walls::support_prism(m, id).unwrap_or_default();
            print.add(&prism.len());
            print.points(prism.iter().flatten());
        }
        for &g in e.operators() {
            print.add(&self.load(m, g, depth)?.map(|meshes| meshes.print));
        }
        Ok(print.print())
    }

    /// `e`'s body with its supports and operators cut from it: kept from when it was last cut from the same, or cut now.
    fn body(&mut self, m: &Model, e: &impl Built, supports: &[Id], depth: usize) -> Result<Arc<Vec<Piece>>, String> {
        let of = (e.uncut_key(m), self.print(m, e, supports, depth)?);
        let cut = |cuts: &mut Self| -> Result<Vec<Piece>, String> {
            let mut parts = e.uncut(m);
            cuts.apply(m, e, supports, &mut parts, depth)?;
            Ok(parts)
        };
        if let Some(kept) = m.derived.cut_bodies.get(m, &of) {
            // Its twin, which tests hold it to: the body cut again.
            #[cfg(any(test, feature = "oracles"))]
            if crate::oracles::held() {
                assert_eq!(cut(self).as_ref(), Ok(&*kept), "a cut body kept isn't the one cut again");
            }
            return Ok(kept);
        }
        let made = Arc::new(cut(self)?);
        m.derived.cut_bodies.keep(m, of, &made);
        Ok(made)
    }

    /// What an operator is cut with, itself cut first.
    fn placed_body(&mut self, m: &Model, e: &impl Built, depth: usize) -> Result<Vec<Mesh>, String> {
        let supports = e.supports(m);
        let parts =
            if e.operators().is_empty() && supports.is_empty() { Arc::new(e.uncut(m)) } else { self.body(m, e, &supports, depth + 1)? };
        let placement = e.placement(m);
        // A sheet may be cut, but cannot enclose a cutting volume.
        Ok(parts.iter().filter(|p| !p.surface).map(|p| placement.solid(p).tris).collect())
    }

    fn apply(&mut self, m: &Model, e: &impl Built, supports: &[Id], pieces: &mut Vec<Piece>, depth: usize) -> Result<(), String> {
        let frame = e.placement(m);
        let mut bounds: Vec<_> = pieces.iter().map(|p| span(&p.tris)).collect();
        let mut trees: Vec<Option<csg::Difference>> = (0..pieces.len()).map(|_| None).collect();
        let mut subtract = |mesh: &Mesh, world: [P3; 2], meter: &mut csg::Meter| {
            let Some(cutter) = local_mesh(mesh, world, &frame, &bounds) else { return Ok(()) };
            let [lo, hi] = span(&cutter);
            let (mut whole, mut snapped) = (csg::Cutter::new(&cutter), None::<csg::Cutter>);
            for ((p, b), tree) in pieces.iter_mut().zip(&mut bounds).zip(&mut trees) {
                if separated(lo, hi, b) {
                    continue;
                }
                // Neighbours that end in the same face are cut by the same solid.
                let by = match aligned(&cutter, b) {
                    Cow::Borrowed(_) => &mut whole,
                    Cow::Owned(mesh) => match &mut snapped {
                        Some(last) if last.is(&mesh) => last,
                        last => last.insert(csg::Cutter::new(mesh)),
                    },
                };
                if p.surface {
                    let old = if p.has_vertex_mapping() { p.tris.clone() } else { std::mem::take(&mut p.tris) };
                    let cut = by.exposed(old, meter, true)?;
                    if cut != p.tris {
                        p.invalidate_vertex_mapping();
                    }
                    *b = span(&cut);
                    p.bottom = b[0][2];
                    p.top = b[1][2];
                    p.caps = cut.len();
                    p.round = false;
                    p.tris = cut;
                    continue;
                }
                // A detailed body (e.g. an extruded grille) can be crossed by
                // dozens of prisms from one wall following a curved roof.
                if tree.is_some() || (p.tris.len() >= 1024 && meter.batch()) {
                    if tree.is_none() {
                        *tree = Some(csg::Difference::new(&p.tris, meter)?);
                    }
                    if let Some(tree) = tree {
                        tree.take(by, meter)?;
                    }
                } else if trim_overlapping(&mut p.tris, b, by, meter)? {
                    p.invalidate_vertex_mapping();
                    p.bottom = b[0][2];
                    p.top = b[1][2];
                    p.caps = p.tris.len();
                    p.round = false;
                }
            }
            Ok(())
        };
        for &id in supports {
            if let Some(prism) = crate::walls::support_prism(m, id) {
                subtract(&prism, span(&prism), &mut self.meter)?;
            }
        }
        self.visit(m, e.operators(), depth, subtract)?;
        for (p, tree) in pieces.iter_mut().zip(trees) {
            if let Some(cut) = tree {
                let tris = cut.finish();
                if tris != p.tris {
                    let [lo, hi] = span(&tris);
                    p.bottom = lo[2];
                    p.top = hi[2];
                    p.caps = tris.len();
                    p.round = false;
                    p.invalidate_vertex_mapping();
                    p.tris = tris;
                }
            }
        }
        pieces.retain(|p| !p.tris.is_empty());
        Ok(())
    }
}

// A box enclosing exactly the same local transform, including on mirrored
// and tilted placements. On each axis the extremum is at the corner chosen
// by the signs of its coefficients. Keep subtraction and dot in their
// original order. Only reject here: overlapping meshes still use their
// exact local bounds, alignment and the same CSG meter.
fn local_span([lo, hi]: [P3; 2], origin: P3, axes: [P3; 3]) -> [P3; 2] {
    let extreme = |a: P3, b: P3| {
        axes.map(|axis| {
            let corner = std::array::from_fn(|k| if axis[k] < 0. { b[k] } else { a[k] });
            dot(sub(corner, origin), axis)
        })
    };
    [extreme(lo, hi), extreme(hi, lo)]
}

fn local_mesh(mesh: &[[P3; 3]], world: [P3; 2], frame: &crate::hosting::Placement, bounds: &[[P3; 2]]) -> Option<Mesh> {
    let local = |p| frame.axes.map(|axis| dot(sub(p, frame.origin), axis));
    let make = || mesh.iter().map(|t| t.map(local)).collect::<Mesh>();
    let [lo, hi] = local_span(world, frame.origin, frame.axes);
    if bounds.iter().all(|b| separated(lo, hi, b)) {
        #[cfg(any(test, feature = "oracles"))]
        if crate::oracles::held() {
            let [lo, hi] = span(&make());
            assert!(bounds.iter().all(|b| separated(lo, hi, b)), "operator rejected inside a target");
        }
        None
    } else {
        Some(make())
    }
}

// Ignore contact. Splitting at a tangent creates spurious seams.
fn separated(lo: P3, hi: P3, bounds: &[P3; 2]) -> bool {
    (0..3).any(|k| lo[k] >= bounds[1][k] - 1e-6 || hi[k] <= bounds[0][k] + 1e-6)
}

fn trim_overlapping(triangles: &mut Mesh, bounds: &mut [P3; 2], by: &mut csg::Cutter, meter: &mut csg::Meter) -> Result<bool, String> {
    let cut = by.cut(triangles, meter)?;
    if cut == *triangles {
        return Ok(false);
    }
    *bounds = span(&cut);
    *triangles = cut;
    Ok(true)
}

/// A joint contributes two internal faces only where material survives on
/// both sides. A coplanar cut already contributes its closing face to the
/// outer mesh. Clip in both directions so it cannot also count as a joint.
pub(crate) fn contact(m: &Model, c: &Component, mut faces: Mesh, corners: [[P3; 4]; 2]) -> Result<Mesh, String> {
    if c.solid_cuts.is_empty() {
        return Ok(faces);
    }
    let frame = m.component_placement(c);
    let bounds = span(&corners);
    let mut cuts = Cuts { placed: HashMap::new(), meter: csg::Meter::default() };
    cuts.visit(m, &c.solid_cuts, 0, |mesh, world, meter| {
        if faces.is_empty() {
            return Ok(());
        }
        let Some(cutter) = local_mesh(mesh, world, &frame, &[bounds]) else { return Ok(()) };
        let [lo, hi] = span(&cutter);
        if separated(lo, hi, &bounds) {
            return Ok(());
        }
        let cutter = aligned(&cutter, &bounds);
        faces = csg::exposed_faces(std::mem::take(&mut faces), &cutter, meter, true)?;
        Ok(())
    })?;
    Ok(faces)
}

/// A structural sweep is already in world space. Keep the uncut solid
/// representation when a linked operator has moved clear of the target.
pub fn world(
    m: &Model,
    id: Id,
    index: Option<&crate::walls::Index>,
    run: &crate::model::Run,
    mut triangles: Mesh,
) -> Result<Option<Mesh>, String> {
    let operators: Vec<_> = crate::walls::active_cuts(m, id, &run.solid_cuts, &run.contacts, index)
        .filter(|&g| !m.elements.id(g).is_some_and(|wall| crate::walls::beam_precedes(m, wall, id, index)))
        .collect();
    let mut bounds = span(&triangles);
    let mut changed = false;
    Cuts { placed: HashMap::new(), meter: csg::Meter::default() }.visit(m, &operators, 0, |mesh, [lo, hi], meter| {
        if !separated(lo, hi, &bounds) {
            let by = aligned(mesh, &bounds);
            changed |= trim_overlapping(&mut triangles, &mut bounds, &mut csg::Cutter::new(by.as_slice()), meter)?;
        }
        Ok(())
    })?;
    Ok(changed.then_some(triangles))
}

pub(crate) fn subtract(m: &Model, e: &impl Built, supports: &[Id]) -> Result<Arc<Vec<Piece>>, String> {
    Cuts { placed: HashMap::new(), meter: csg::Meter::default() }.body(m, e, supports, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view3d::solids_in;

    #[test]
    fn only_a_model_wall_can_prime_an_operator() {
        let mut m = Model::new("Operator");
        let level = m.guid(100000);
        let wall = m.insert(Element::Wall(
            serde_json::from_value(serde_json::json!({
                "type":"Generic - 200mm", "level":level, "start":[0,0], "end":[4000,0], "height":2700
            }))
            .unwrap(),
        ));
        let g = m.guid(wall);
        m.insert(Element::Morph(crate::morphs::Morph { level, solid_cuts: vec![g], ..Default::default() }));
        let _ = m.lookup();
        let own = [(wall, m.elements.get(wall).unwrap())];
        let index = m.wall_index();
        let private = (*index).clone().for_layers(5);
        let _ = solids_in(&m, &own, Some(&private));
        let _ = solids_in(&m, &own, Some(&(*index).clone()));
        assert!(m.derived.operators.lock().unwrap().meshes.is_empty());
        let cold = solids_in(&m, &own, None);
        let _ = solids_in(&m, &own, Some(&index));
        let primed = m.derived.operators.lock().unwrap().meshes[&wall].clone();
        let mut cuts = Cuts { placed: HashMap::new(), meter: csg::Meter::default() };
        let hit = cuts.load(&m, g, 0).unwrap().unwrap();
        assert!(Arc::ptr_eq(&primed, &hit));
        assert!(!cold.is_empty());
        assert_eq!(cold.len(), hit.parts.len());
        for (solid, (mesh, _)) in cold.iter().zip(&hit.parts) {
            assert_eq!(solid.triangles(), *mesh);
        }
        let layer = m.project_layer(wall);
        m.project_layers.catalogue.combinations.entry(0).or_default().set_intersection_group(layer, 0);
        assert!(!m.derived.operators.lock().unwrap().current(&m));
    }

    #[test]
    fn local_bounds_enclose_tilted_and_mirrored_cuts() {
        let origin = [14_003., -6200., 871.];
        let axes = [[-0.8, 0.6, 0.], [0.36, 0.48, 0.8], [-0.48, -0.64, 0.6]];
        let points = [[-9000., 8., 4.], [25., 399., -2.], [0., 100., 12.]];
        let world = span(&[points]);
        let [lo, hi] = local_span(world, origin, axes);
        for x in world.map(|p| p[0]) {
            for y in world.map(|p| p[1]) {
                for z in world.map(|p| p[2]) {
                    let p = axes.map(|axis| dot(sub([x, y, z], origin), axis));
                    assert!((0..3).all(|k| lo[k] <= p[k] && p[k] <= hi[k]));
                }
            }
        }
        let frame = crate::hosting::Placement { origin, axes, insertion: origin, upright: false };
        let local = points.map(|p| axes.map(|axis| dot(sub(p, origin), axis)));
        assert_eq!(local_mesh(&[points], world, &frame, &[[lo, hi]]), Some(vec![local]));
        let away = hi.map(|x| x + 1.);
        assert!(local_mesh(&[points], world, &frame, &[[away, away.map(|x| x + 2.)]]).is_none());
    }
}
