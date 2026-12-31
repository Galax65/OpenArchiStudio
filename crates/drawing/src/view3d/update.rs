//! A scene brought up to date after an edit: the triangles of the elements it touched made again, with those of what depends
//! on them, and every other element's kept as they were. [`Scene::new`] stays the whole computation the update is held to.
//! What an element's triangles depend on, and so what an edit reaches, is [`super::again`]'s.

use super::Faces;
use super::Kept;
use super::MadeAgain as Made;
use super::P3;
use super::Reach;
use super::Scene;
use super::ShapeKey;
use super::Span;
use super::Tri;
use super::bounds;
use super::corner_normals;
use super::layered;
use super::made_again_of;
use super::parts::in_view;
use super::pattern_frames;
use super::plane_number;
use super::prepare_triangles;
use super::rules_of;
use super::skins_for;
use super::tris::Tris;
use super::whole_model;
use crate::component_geometry::ComponentInstance;
use crate::model::Element;
use crate::model::Id;
use crate::model::Model;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::sync::Arc;

impl Scene {
    /// The scene of `after`, this being `before`'s, made by what changed between them.
    pub fn update(&self, before: &Model, after: &Model) -> Scene {
        self.update_cancellable(before, after, &|| false).unwrap_or_else(|| Scene::new(after))
    }

    /// A view changing its intersection groups can change untouched solids as well.
    pub fn update_for_look_cancellable(
        &self,
        before: &Model,
        after: &Model,
        look: &crate::graphics::Look,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Scene> {
        if self.fits(after, look) {
            self.update_cancellable(before, after, cancelled)
        } else {
            Scene::for_look_cancellable(after, look, cancelled)
        }
    }

    /// [`Scene::update`], none when `cancelled`.
    pub fn update_cancellable(&self, before: &Model, after: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Scene> {
        let previous = before.with_geometry_options(self.model_options_id);
        let current = after.with_geometry_options(self.model_options_id);
        let (before, after) = (previous.as_ref(), current.as_ref());
        match self.made_since(before, after, cancelled) {
            // Merge into the underlying geometry, but keep the current
            // patch's samplers. A material may have changed in the same slot.
            Made::Some(made) => self.under.as_ref().map_or(self, |u| &u.scene).spliced(after, made, self.skins.clone(), cancelled),
            Made::Whole => {
                let mut scene = Scene::new_among_cancellable(after, None, self.joins, cancelled)?;
                scene.model_options_id = self.model_options_id;
                Some(scene)
            }
            Made::Cancelled => None,
        }
    }

    /// The elements of `after` whose triangles an edit from `before` changed, each made again.
    pub fn made_again(&self, before: &Model, after: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Made<Vec<Tri>> {
        // Numbers past a card's planes and copies would need the whole scene numbered again.
        if self.table.next > u32::MAX as usize / 4 {
            return Made::Whole;
        }
        let crate::ids::Changed::Ids(changed) = after.changed_since(before) else { return Made::Whole };
        // A freestanding instance cannot join a wall or change another
        // solid just by being nearby. Check both snapshots: a removed
        // reference, a trim or a hidden operator still needs propagation.
        let independent = |m: &Model, id| {
            let Some(Element::Component(c)) = m.elements.get(id) else { return false };
            if c.host.is_some() || c.adaptive.is_some() || c.panel.is_some() || !c.solid_cuts.is_empty() || m.solid_target(id) {
                return false;
            }
            let g = m.guid(id);
            m.lookup().referrers(&g).next().is_none() && !m.solid_operations.values().flatten().any(|op| op.operator == g)
        };
        if !changed.is_empty()
            && changed.len() <= 32
            && changed.iter().all(|&id| before.guid(id) == after.guid(id) && independent(before, id) && independent(after, id))
        {
            if cancelled() {
                return Made::Cancelled;
            }
            let elements: Vec<_> = changed.iter().filter_map(|&id| Some((id, after.elements.get(id)?))).collect();
            let mut made = element_tris(after, &elements, &after.wall_index());
            for id in changed {
                made.entry(id).or_default();
            }
            return Made::Some(made);
        }
        made_again_of(self, before, after, &changed, cancelled)
    }

    /// This scene with `made`'s elements' triangles in place of theirs, and every element of `after` that isn't any more taken
    /// out.
    fn spliced(
        &self,
        after: &Model,
        mut made: HashMap<Id, Vec<Tri>>,
        mut skins: Vec<Option<super::Sampler>>,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Scene> {
        for own in made.values() {
            skins_for(after, &mut skins, own);
        }
        let rules = rules_of(after, made.keys().copied());
        let mut table = self.table.clone();
        let n = self.tris.len() + made.values().map(Vec::len).sum::<usize>();
        let mut out = Parts {
            tris: Tris::default(),
            planes: Vec::with_capacity(n),
            smooth: Vec::with_capacity(n),
            faces: Faces(Vec::with_capacity(n)),
            placements: Vec::with_capacity(self.placements.len()),
            spans: Vec::with_capacity(self.spans.len()),
        };
        let mut keys = self.shape_keys.clone();
        let mut shapes = self.shapes.clone();
        let mut shared = self.shared.clone();
        for (n, (id, e)) in after.elements.iter().enumerate() {
            if n % 4096 == 0 && cancelled() {
                return None;
            }
            let start = out.tris.len();
            if let Some(own) = made.remove(id) {
                let faces: Vec<&'static str> = own.iter().map(|t| rules.get(&t.owner).map_or("", |r| r.face(&t.p))).collect();
                out.smooth.extend(corner_normals(&own).into_iter().map(|n| shared.normals(n)));
                let automatic = super::construction(after, *id);
                out.planes.extend(own.iter().map(|t| plane_number(table.assign_face(t, automatic))));
                out.faces.extend(faces);
                let copies = copies_in(after, *id, e, &own, &mut keys, &mut shapes);
                // Its copies held once, as a whole scene holds them.
                let len = own.len();
                out.tris.extend_from(&Tris::compact(own, &copies, &shapes, &mut shared), 0..len);
                out.placements.extend(copies.into_iter().map(|(first, copy)| (start + first, copy)));
            } else if let Some(span) = self.span(*id) {
                let at = span.at.clone();
                out.tris.extend_from(&self.tris, at.clone());
                out.planes.extend_from_slice(self.planes.get(at.clone())?);
                out.smooth.extend_from_slice(self.smooth.get(at.clone())?);
                out.faces.extend_codes(self.faces.codes(at.clone())?);
                // In the scene's order, so an element's copies are together however many it has.
                let from = self.placements.partition_point(|(first, _)| *first < at.start);
                for (first, copy) in self.placements.get(from..).unwrap_or_default().iter().take_while(|(first, _)| *first < at.end) {
                    out.placements.push((first - at.start + start, *copy));
                }
                out.spans.push(Span { id: *id, at: start..out.tris.len(), bounds: span.bounds });
                continue;
            }
            let end = out.tris.len();
            if end > start {
                let bounds = bounds(out.tris.get(start..end).unwrap_or_default().iter().flat_map(|t| t.p)).unwrap_or_default();
                out.spans.push(Span { id: *id, at: start..end, bounds });
            }
        }
        out.tris.shrink_to_fit();
        let (masses, levels, scans) = whole_model(after, out.spans.iter().map(|s| s.bounds));
        let mappings = super::mapping::Maps::for_scene(after, &out.spans, &out.tris, &skins, cancelled)?;
        Some(Scene {
            joins: self.joins,
            model_options_id: self.model_options_id,
            options: Some(crate::model_options::Revision::of(after)),
            story_mask: Default::default(),

            tris: out.tris,
            planes: out.planes,
            smooth: out.smooth,
            faces: Arc::new(out.faces),
            shared,
            skins,
            responses: super::responses(after),
            frames: pattern_frames(after),
            mappings,
            edges: std::sync::OnceLock::new(),
            near: std::sync::OnceLock::new(),
            masses,
            levels,
            boxes: super::scope_boxes(after),
            scans,
            placements: out.placements,
            shapes,
            shape_keys: keys,
            spans: out.spans,
            table,
            under: None,
        })
    }

    /// Where element `id`'s triangles are.
    pub fn span(&self, id: Id) -> Option<&Span> {
        let k = self.spans.binary_search_by_key(&id, |s| s.id).ok()?;
        self.spans.get(k)
    }
}

impl Kept for Scene {
    fn joins(&self) -> u32 {
        self.joins
    }
    type Of = Vec<Tri>;
    fn bounds(&self, id: Id) -> Option<[P3; 2]> {
        self.run(id).map(|(_, s)| s.bounds)
    }
    fn touching(&self, boxes: &[[P3; 2]]) -> BTreeSet<Id> {
        let reach = Reach::of(boxes);
        self.runs().filter(|(_, s)| reach.touches(&s.bounds)).map(|(_, s)| s.id).collect()
    }
    fn make(&self, m: &Model, elements: &[(Id, &Element)], index: &crate::walls::Index) -> HashMap<Id, Vec<Tri>> {
        element_tris(m, elements, index)
    }
    fn differs(&self, id: Id, made: Option<&Vec<Tri>>) -> bool {
        let was = self.run(id).and_then(|(scene, s)| scene.tris.get(s.at.clone())).unwrap_or_default();
        was != made.map(Vec::as_slice).unwrap_or_default()
    }
    fn bounds_of(made: &Vec<Tri>) -> Option<[P3; 2]> {
        bounds(made.iter().flat_map(|t| t.p))
    }
}

/// A scene's lists, gathered element by element.
#[derive(Default)]
struct Parts {
    tris: Tris,
    planes: Vec<u32>,
    smooth: Vec<Option<Arc<[P3; 3]>>>,
    faces: Faces,
    placements: Vec<(usize, ComponentInstance)>,
    spans: Vec<Span>,
}

/// The triangles of `elements`, each element's as the whole scene makes them: painted, its curves numbered its own.
fn element_tris(m: &Model, elements: &[(Id, &Element)], index: &crate::walls::Index) -> HashMap<Id, Vec<Tri>> {
    let made = |chunk: &[(Id, &Element)]| {
        let mut tris = Vec::new();
        for solid in in_view(m, chunk, Some(index)).into_iter().flat_map(|s| layered(m, s, index)) {
            solid.tris(&mut tris);
        }
        tris
    };
    // On the render threads as the whole scene makes them, a few apart: one wall among them may take as long as all the rest.
    let tris: Vec<Tri> = match (elements.len() > 1).then(super::render_pool).flatten() {
        Some(pool) => {
            use rayon::prelude::*;
            let run = (elements.len() / 64).clamp(1, 128);
            pool.install(|| elements.par_chunks(run).with_max_len(1).map(made).collect::<Vec<_>>()).into_iter().flatten().collect()
        }
        None => made(elements),
    };
    let rules = rules_of(m, elements.iter().map(|(id, _)| *id));
    let mut out: HashMap<Id, Vec<Tri>> = HashMap::new();
    for t in tris {
        out.entry(t.owner).or_default().push(t);
    }
    let prepare = |(&id, own): (&Id, &mut Vec<Tri>)| {
        prepare_triangles(m, &rules, id, own);
    };
    match (out.len() > 1).then(super::render_pool).flatten() {
        Some(pool) => {
            use rayon::prelude::*;
            pool.install(|| out.par_iter_mut().for_each(prepare));
        }
        None => out.iter_mut().for_each(prepare),
    }
    out
}

/// The copies of shapes element `id` is, as the whole scene finds them, each with where it starts among the element's
/// triangles: a component's of its object's, a round run's of its material's tube, a curtain wall's parts; a shape one is the
/// first of is added.
fn copies_of(
    m: &Model,
    id: Id,
    e: &Element,
    keys: &mut HashMap<ShapeKey, usize>,
    shapes: &mut Vec<Vec<[P3; 3]>>,
) -> Vec<(usize, ComponentInstance)> {
    if m.solid_target(id) {
        return Vec::new();
    }
    if let Element::Wall(w) = e {
        return if crate::curtain::pattern(m, w).is_some() { super::curtain_copies(m, id, w, keys, shapes) } else { Vec::new() };
    }
    copy_of(m, id, e, keys, shapes).map(|copy| (0, copy)).into_iter().collect()
}

/// The one copy a component or a round run is.
fn copy_of(
    m: &Model,
    id: Id,
    e: &Element,
    keys: &mut HashMap<ShapeKey, usize>,
    shapes: &mut Vec<Vec<[P3; 3]>>,
) -> Option<ComponentInstance> {
    match e {
        Element::Component(c) => {
            let key = ShapeKey::Object(crate::component_geometry::SharedComponents::key(m, c));
            let shape = match keys.get(&key) {
                Some(n) => *n,
                None => {
                    shapes.push(m.component_local_pieces(c).iter().flat_map(|p| p.tris.iter().copied()).collect());
                    keys.insert(key, shapes.len() - 1);
                    shapes.len() - 1
                }
            };
            Some(ComponentInstance::placed(id, shape, &m.component_placement(c)))
        }
        _ => {
            let (t, g) = (m.run_type(e)?, m.run_geom(e)?);
            if !g.round || t.profile.is_some() {
                return None;
            }
            let key = ShapeKey::Tube(t.material.clone());
            let shape = match keys.get(&key) {
                Some(n) => *n,
                None => {
                    shapes.push(crate::runs::unit_tube().0);
                    keys.insert(key, shapes.len() - 1);
                    shapes.len() - 1
                }
            };
            Some(g.tube_place(id, shape)).filter(ComponentInstance::solid)
        }
    }
}

/// The copies of shapes element `id`'s triangles `own` are, to the last bit ([`copies_of`]), each with where it starts among
/// them.
pub(super) fn copies_in(
    m: &Model,
    id: Id,
    e: &Element,
    own: &[Tri],
    keys: &mut HashMap<ShapeKey, usize>,
    shapes: &mut Vec<Vec<[P3; 3]>>,
) -> Vec<(usize, ComponentInstance)> {
    let mut out = Vec::new();
    for (first, copy) in copies_of(m, id, e, keys, shapes) {
        let len = shapes.get(copy.shape).map_or(0, Vec::len);
        if let (Some(local), Some(made)) = (shapes.get(copy.shape), own.get(first..first + len))
            && placed(local, &copy, made)
        {
            out.push((first, copy));
        }
    }
    out
}

/// Whether `own` is `local` placed by `copy`, to the last bit.
pub(super) fn placed(local: &[[P3; 3]], copy: &ComponentInstance, own: &[Tri]) -> bool {
    !local.is_empty() && local.len() == own.len() && local.iter().zip(own).all(|(l, t)| l.map(|q| copy.place(q)) == t.p)
}
