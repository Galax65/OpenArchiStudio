//! An edit's patch over a scene: the elements it made again, as the scene brought up to date ([`Scene::update`]) holds them,
//! kept apart from the scene before, which is left as it is. A scene with one under it ([`Under`]) is the scene before without
//! what the edit took of it, and its own triangles over that: a view picks, snaps to and fits it as the scene brought up to
//! date, which stays the whole computation it is held to (`view3d_patch_tests.rs`), and an edit costs what it touched, never a copy of
//! every triangle. A card draws it so too ([`gpu::Mesh::patched`](super::gpu::Mesh::patched)); the processor's picture and a
//! file are made of a whole scene. After BIMCraft's `Scene::patch` (b968898cee3e).

use super::Faces;
use super::MadeAgain;
use super::P2;
use super::PlaneTable;
use super::Scan;
use super::Scene;
use super::Span;
use super::Tri;
use super::bounds;
use super::corner_normals;
use super::mapping;
use super::pattern_frames;
use super::plane_number;
use super::rules_of;
use super::scope_boxes;
use super::skins_for;
use super::tris;
use super::update::copies_in;
use super::whole_model;
use crate::graphics::Look;
use crate::ids::Changed;
use crate::model::Id;
use crate::model::Model;
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::OnceLock;

/// Past this share of the elements in a patch, the whole scene is made instead, as past it an edit's is (`again`).
const MOST: usize = 4;

/// The scene a patch lies over.
#[derive(Clone)]
pub struct Under {
    /// The model it is the scene of.
    pub model: Arc<Model>,
    pub scene: Arc<Scene>,
    /// The elements whose triangles there aren't the model's any more: made again in the patch, or not there now.
    pub gone: Arc<BTreeSet<Id>>,
    /// The elements the edit was looked for in, those it left as they were among them: any other's solids are as they were.
    pub reached: Arc<BTreeSet<Id>>,
    /// A slot can exist in the base and refer to different pixels now.
    pub(super) finishes: BTreeSet<u32>,
}

/// What [`Scene::patched`] found.
pub enum Patched {
    /// The patch, over the scene it is asked of (or the one that lies under that).
    Some(Box<Scene>),
    /// Nothing the view shows is otherwise than in the scene the patch would lie over.
    Same,
    /// The edit reaches too much (the library, the project's settings, a quarter of the elements), or changes what a patch
    /// doesn't hold (a scan): the scene is made whole.
    Whole,
    Cancelled,
}

/// One of the scenes a view reads: what lies under a patch, or the patch.
pub(super) struct Part<'a> {
    pub(super) scene: &'a Scene,
    /// What the view shows of it.
    pub(super) look: Cow<'a, Look>,
    gone: Option<&'a BTreeSet<Id>>,
}

impl Part<'_> {
    /// Whether it holds element `id` no more: the patch does, or nothing.
    pub(super) fn lacks(&self, id: Id) -> bool {
        self.gone.is_some_and(|g| g.contains(&id))
    }
}

impl Scene {
    /// The model and scene an edit's patch goes over: those under this scene, `of`'s, where it is a patch, else its own.
    pub fn settled<'a>(self: &'a Arc<Scene>, of: &'a Arc<Model>) -> (&'a Arc<Model>, &'a Arc<Scene>) {
        self.under.as_ref().map_or((of, self), |u| (&u.model, &u.scene))
    }

    /// The scene of `after`, this being `before`'s, as a patch over it, or over the scene this is a patch of, whose elements it
    /// then holds too, as they are but where the edit reaches them: only those are made. `look` says how the view that draws it
    /// shows a model, as an element it shows otherwise is in the patch too.
    pub fn patched(
        self: &Arc<Scene>,
        before: &Arc<Model>,
        after: &Model,
        look: &dyn Fn(&Model) -> Look,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Patched {
        let last = before;
        let (before, base) = self.settled(last);
        // Undo may restore precisely the immutable snapshot under a patch.
        // Its scene, mesh and picking hierarchy are still there.
        if std::ptr::eq(before.as_ref(), after) {
            return Patched::Same;
        }
        let (was, now) = (look(before), look(after));
        if !base.fits(after, &now) {
            return Patched::Whole;
        }
        let Some(otherwise) = was.differing(&now) else { return Patched::Whole };
        // The indices used by existing triangles survive appearance-only
        // edits. A change of catalogue, geometry settings or images still
        // takes the full path. Keep the patch relative to the original base.
        // Undo can bring back the picture released by an appearance
        // change. Both snapshots are already checked at this point.
        let appearance = |old: &Model| after.finish_changes(old).or_else(|| old.finish_changes(after));
        let (mut changed, finishes) = match after.changed_since(before) {
            Changed::Ids(ids) => (ids, BTreeSet::new()),
            Changed::All => {
                let Some(slots) = appearance(before) else { return Patched::Whole };
                let Changed::Ids(ids) = after.elements.changed_since(&before.elements) else { return Patched::Whole };
                (ids, slots)
            }
        };
        let mut updated;
        let mut owners = BTreeSet::new();
        let mut texture_only = false;
        let previous = if last.materials != after.materials {
            let Some(slots) = appearance(last) else { return Patched::Whole };
            texture_only =
                after.materials.values().zip(last.materials.values()).all(|(a, b)| a.color == b.color && a.transparency == b.transparency);
            for scene in std::iter::once(self.as_ref()).chain(self.under.iter().map(|u| u.scene.as_ref())) {
                for (i, (owner, slot)) in scene.tris.finishes().enumerate() {
                    if i % 16384 == 0 && cancelled() {
                        return Patched::Cancelled;
                    }
                    if slots.contains(&slot) {
                        owners.insert(owner);
                    }
                }
            }
            if owners.len() * MOST > after.elements.len() {
                return Patched::Whole;
            }
            updated = (**last).clone();
            updated.materials = after.materials.clone();
            updated.images = after.images.clone();
            updated.library = after.library.clone();
            &updated
        } else {
            last.as_ref()
        };
        let old_model = previous.with_geometry_options(was.model_options_id);
        let new_model = after.with_geometry_options(now.model_options_id);
        let after = new_model.as_ref();
        let mut made = match self.made_since(old_model.as_ref(), after, cancelled) {
            MadeAgain::Some(made) => made,
            MadeAgain::Whole => return Patched::Whole,
            MadeAgain::Cancelled => return Patched::Cancelled,
        };
        if texture_only {
            // Neither the material slot nor any triangle changed. The
            // patch needs new samplers and UVs, not new solids.
            for id in owners {
                changed.insert(id);
                if let Some((scene, span)) = self.run(id) {
                    made.entry(id).or_insert_with(|| scene.tris.get(span.at.clone()).unwrap_or_default().into_owned());
                }
            }
        } else if !owners.is_empty() {
            let elements: Vec<_> = owners.iter().filter_map(|&id| Some((id, after.elements.get(id)?))).collect();
            let mut index = after.wall_index();
            if now.joins != 0 {
                index = Arc::new((*index).clone().for_layers(now.joins));
            }
            let mut fresh = super::Kept::make(self.as_ref(), after, &elements, &index);
            for id in owners {
                changed.insert(id);
                made.insert(id, fresh.remove(&id).unwrap_or_default());
            }
        }
        let mut reached: BTreeSet<Id> = made.keys().copied().collect();
        reached.extend(self.under.iter().flat_map(|u| u.reached.iter()));
        // Shown otherwise, though made as it was: as the scene has it.
        let recoloured: Vec<&Span> = otherwise.iter().filter(|id| !made.contains_key(id)).filter_map(|id| base.span(*id)).collect();
        if (made.len() + recoloured.len()) * MOST > after.elements.len() {
            return Patched::Whole;
        }
        for span in recoloured {
            made.insert(span.id, base.tris.get(span.at.clone()).unwrap_or_default().into_owned());
        }
        let mut ids: Vec<Id> = made.keys().copied().collect();
        ids.sort_unstable();
        let rules = rules_of(after, ids.iter().copied());
        let mut out = Making::over(base);
        for slot in &finishes {
            if let Some(skin) = out.skins.get_mut(*slot as usize) {
                *skin = None;
            }
        }
        let mut gone = BTreeSet::new();
        for (n, &id) in ids.iter().enumerate() {
            if n % 1024 == 0 && cancelled() {
                return Patched::Cancelled;
            }
            let Some(own) = made.remove(&id) else { continue };
            let faces: Vec<&'static str> = own.iter().map(|t| rules.get(&t.owner).map_or("", |r| r.face(&t.p))).collect();
            let span = base.span(id);
            // Made again only to see whether the edit reaches it, and as it was: the scene under it has it.
            if !changed.contains(&id)
                && !otherwise.contains(&id)
                && (finishes.is_empty() || !own.iter().any(|t| finishes.contains(&t.texture())))
                && base.holds(span, &own, &faces)
            {
                continue;
            }
            if span.is_some() {
                gone.insert(id);
            }
            if own.is_empty() {
                continue;
            }
            skins_for(after, &mut out.skins, &own);
            out.put(base, after, id, own, faces);
        }
        out.tris.shrink_to_fit();
        let kept = base.spans.iter().filter(|s| !gone.contains(&s.id)).map(|s| s.bounds);
        let (masses, levels, scans) = whole_model(after, kept.chain(out.spans.iter().map(|s| s.bounds)));
        let same_scans = scans.len() == base.scans.len() && scans.iter().zip(&base.scans).all(|(a, b)| a.is(b));
        if !same_scans {
            return Patched::Whole;
        }
        let boxes = scope_boxes(after);
        if gone.is_empty()
            && out.spans.is_empty()
            && otherwise.is_empty()
            && (&levels, &boxes, &masses) == (&base.levels, &base.boxes, &base.masses)
        {
            return Patched::Same;
        }
        let Some(mappings) = mapping::Maps::for_scene(after, &out.spans, &out.tris, &out.skins, cancelled) else {
            return Patched::Cancelled;
        };
        Patched::Some(Box::new(Scene {
            joins: base.joins,
            model_options_id: base.model_options_id,
            options: base.options.clone(),
            story_mask: Default::default(),

            tris: out.tris,
            planes: out.planes,
            smooth: out.smooth,
            faces: Arc::new(out.faces),
            shared: out.shared,
            skins: out.skins,
            responses: super::responses(after),
            frames: pattern_frames(after),
            mappings,
            edges: OnceLock::new(),
            near: OnceLock::new(),
            masses,
            levels,
            boxes,
            // The scene's under it.
            scans: Vec::new(),
            placements: out.placements,
            shapes: out.shapes,
            shape_keys: out.keys,
            spans: out.spans,
            table: out.table,
            under: Some(Under {
                model: Arc::clone(before),
                scene: Arc::clone(base),
                gone: Arc::new(gone),
                reached: Arc::new(reached),
                finishes,
            }),
        }))
    }

    /// The elements of `after` whose triangles an edit from `last`, this scene's model, changed, each made again, and with them, as
    /// they are, those this holds as a patch or leaves out of the scene it lies over.
    pub(super) fn made_since(&self, last: &Model, after: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> MadeAgain<Vec<Tri>> {
        let mut made = self.made_again(last, after, cancelled);
        if let (MadeAgain::Some(made), Some(under)) = (&mut made, &self.under) {
            for id in under.gone.iter().copied().chain(self.spans.iter().map(|s| s.id)) {
                made.entry(id).or_insert_with(|| self.span(id).and_then(|s| self.tris.get(s.at.clone())).unwrap_or_default().into_owned());
            }
        }
        made
    }

    /// Whether what this holds of an element, at `span`, is `own`, faced as `faces` says.
    fn holds(&self, span: Option<&Span>, own: &[Tri], faces: &[&'static str]) -> bool {
        let at = span.map_or(0..0, |s| s.at.clone());
        at.len() == own.len()
            && self.tris.get(at.clone()).is_some_and(|was| was == own)
            && at.zip(faces).all(|(i, f)| self.faces.get(i).unwrap_or("") == *f)
    }

    /// What a view that shows it as `look` says reads: each scene it is made of, and what is shown of that one.
    pub(super) fn parts<'a>(&'a self, look: &'a Look) -> Vec<Part<'a>> {
        let mut parts = Vec::with_capacity(2);
        if let Some(under) = &self.under {
            let left = if under.gone.is_empty() { Cow::Borrowed(look) } else { Cow::Owned(look.without(&under.gone)) };
            parts.push(Part { scene: &under.scene, look: left, gone: Some(&under.gone) });
        }
        parts.push(Part { scene: self, look: Cow::Borrowed(look), gone: None });
        parts
    }

    /// Each element's run of triangles, and the scene it is in: those of the scene a patch lies over that aren't gone, then
    /// its own.
    pub fn runs(&self) -> impl Iterator<Item = (&Scene, &Span)> + '_ {
        let under = self.under.iter().flat_map(|u| u.scene.spans.iter().filter(|s| !u.gone.contains(&s.id)).map(|s| (&*u.scene, s)));
        under.chain(self.spans.iter().map(move |s| (self, s)))
    }

    /// Where element `id`'s triangles are, and in which scene.
    pub(super) fn run(&self, id: Id) -> Option<(&Scene, &Span)> {
        if let Some(span) = self.span(id) {
            return Some((self, span));
        }
        let under = self.under.as_ref().filter(|u| !u.gone.contains(&id))?;
        under.scene.span(id).map(|s| (&*under.scene, s))
    }

    /// Every triangle of the model: those of the scene a patch lies over that aren't gone, then its own.
    pub(super) fn every_tri(&self) -> impl Iterator<Item = Tri> + '_ {
        let under = self.under.iter().flat_map(|u| {
            let kept = u.scene.spans.iter().filter(|s| !u.gone.contains(&s.id));
            kept.flat_map(|s| u.scene.tris.iter_from(s.at.start).take(s.at.len()))
        });
        under.chain(self.tris.iter())
    }

    /// The scans the view draws: those of the scene a patch lies over, as a patch with others isn't made.
    pub(super) fn every_scan(&self) -> &[Scan] {
        self.under.as_ref().map_or(&self.scans, |u| &u.scene.scans)
    }
}

/// A patch's lists, gathered element by element.
struct Making {
    tris: tris::Tris,
    planes: Vec<u32>,
    smooth: Vec<Option<Arc<[super::P3; 3]>>>,
    faces: Faces,
    shared: tris::Shared,
    skins: Vec<Option<super::Sampler>>,
    spans: Vec<Span>,
    placements: Vec<(usize, crate::component_geometry::ComponentInstance)>,
    shapes: Vec<Vec<[super::P3; 3]>>,
    keys: HashMap<super::ShapeKey, usize>,
    table: PlaneTable,
}

impl Making {
    /// Nothing yet, its planes numbered on from `base`'s and its textures `base`'s.
    fn over(base: &Scene) -> Making {
        Making {
            tris: tris::Tris::default(),
            planes: Vec::new(),
            smooth: Vec::new(),
            faces: Faces::default(),
            shared: tris::Shared::default(),
            skins: base.skins.clone(),
            spans: Vec::new(),
            placements: Vec::new(),
            shapes: Vec::new(),
            keys: HashMap::new(),
            table: PlaneTable::over(&base.table),
        }
    }

    /// Element `id`'s triangles, faced as `faces` says, as the scene brought up to date takes them ([`Scene::update`]).
    fn put(&mut self, base: &Scene, m: &Model, id: Id, own: Vec<Tri>, faces: Vec<&'static str>) {
        let Some(e) = m.elements.get(id) else { return };
        let (start, len) = (self.tris.len(), own.len());
        let bounds = bounds(own.iter().flat_map(|t| t.p)).unwrap_or_default();
        self.faces.extend(faces);
        self.smooth.extend(corner_normals(&own).into_iter().map(|n| self.shared.normals(n)));
        let automatic = super::construction(m, id);
        self.planes.extend(own.iter().map(|t| plane_number(self.table.assign_among(Some(&base.table), t, automatic))));
        let copies = copies_in(m, id, e, &own, &mut self.keys, &mut self.shapes);
        self.tris.extend_from(&tris::Tris::compact(own, &copies, &self.shapes, &mut self.shared), 0..len);
        self.placements.extend(copies.into_iter().map(|(first, copy)| (start + first, copy)));
        self.spans.push(Span { id, at: start..start + len, bounds });
    }
}

impl Scan {
    /// Whether it is `other`: the same points, placed the same.
    fn is(&self, other: &Scan) -> bool {
        self.owner == other.owner
            && Arc::ptr_eq(&self.points, &other.points)
            && (self.at, self.turn, self.corners) == (other.at, other.turn, other.corners)
            && (self.clearness, self.sunk) == (other.clearness, other.sunk)
            && self.stretch == other.stretch
    }
}

/// The corners in plan of a box, which a level's extent is found from.
pub(super) fn plan_corners([lo, hi]: [super::P3; 2]) -> [P2; 2] {
    [P2(lo[0], lo[1]), P2(hi[0], hi[1])]
}
