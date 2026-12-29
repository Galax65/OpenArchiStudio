//! Object formulas run in local coordinates. Only the definition,
//! variant, overrides and effective wall thickness enter that evaluation.
//! Keep placement, handedness and the wall cut outside this cache.

use super::{BTreeMap, Derived, HashMap};
use crate::graphics::Detail;
use crate::model::{Component, Model, Opening};
use crate::object::{ObjectDefinition, Piece, Tagged, Val};
use crate::shared::{Identity, Shared};
use crate::view3d::P3;
use std::hash::Hash;
use std::sync::Arc;

type Objects = BTreeMap<String, ObjectDefinition>;
type Inputs = BTreeMap<String, Val>;
type Marks = Arc<Vec<Tagged>>;
type Voids = Vec<Vec<[P3; 3]>>;
const BUDGET: usize = 64 << 20;

/// What is worked out of one state of the objects, by what it is of. Past [`BUDGET`] all of it is let go.
struct Kept<K, V> {
    entries: HashMap<K, V>,
    bytes: usize,
}

impl<K, V> Default for Kept<K, V> {
    fn default() -> Self {
        Self { entries: HashMap::new(), bytes: 0 }
    }
}

#[derive(Default)]
pub(super) struct Values {
    objects: Option<Identity<Objects>>,
    inputs: Kept<String, Arc<Inputs>>,
    // Unlike components the same door variant may have several wall depths.
    // Keep successful evaluation only, before handing, offsets or placement.
    inserts: Kept<(u64, String), Arc<Vec<Piece>>>,
    voids: Kept<(u64, String), Arc<Voids>>,
    insert_marks: Kept<(u64, String), Marks>,
    /// What the symbols of a variant draw at a detail level, in the object's axes ([`Model::kept_marks`]).
    marks: Kept<(Option<Detail>, String), Marks>,
    /// The box a variant's forms are within, in the object's axes ([`Model::component_box`]).
    boxes: Kept<String, Option<[P3; 2]>>,
}

impl Model {
    /// Only resolved variant inputs, never a document or executable state.
    pub fn resolved_inputs(&self) -> BTreeMap<String, Arc<BTreeMap<String, Val>>> {
        self.derived
            .values
            .lock()
            .ok()
            .filter(|v| v.objects.as_ref().is_some_and(|id| id.is_of(&self.objects)))
            .map(|v| v.inputs.entries.iter().map(|(k, v)| (k.clone(), Arc::clone(v))).collect())
            .unwrap_or_default()
    }

    /// Seed the normal bounded memo table for exactly the same checked document.
    /// A library change drops the entire table through its allocation identity.
    pub fn seed_resolved_inputs(&self, inputs: BTreeMap<String, Arc<BTreeMap<String, Val>>>) {
        for (k, v) in inputs {
            let _ = self.derived.kept(&self.objects, |v| &mut v.inputs, k, input_weight, || Ok(v));
        }
    }

    pub(crate) fn opening_body(
        &self,
        o: &Opening,
        depth: f64,
        make: impl FnOnce() -> Result<Vec<Piece>, String>,
    ) -> Result<Arc<Vec<Piece>>, String> {
        let make = || make().map(Arc::new);
        let Some(key) = self.insert_key(o, depth) else { return make() };
        let weigh = |(_, text): &(_, String), p: &Arc<Vec<Piece>>| text.capacity() + crate::cut_bodies::bytes(p);
        self.derived.kept(&self.objects, |v| &mut v.inserts, key, weigh, make)
    }

    pub(crate) fn insert_symbols(
        &self,
        o: &Opening,
        depth: f64,
        make: impl FnOnce() -> Result<Vec<Tagged>, String>,
    ) -> Result<Marks, String> {
        let make = || make().map(Arc::new);
        let Some(key) = self.insert_key(o, depth) else { return make() };
        let weigh = |(_, text): &(_, String), marks: &Marks| text.capacity() + crate::component_geometry::marks_weight(marks);
        self.derived.kept(&self.objects, |v| &mut v.insert_marks, key, weigh, make)
    }

    pub(crate) fn insert_voids(&self, o: &Opening, depth: f64, make: impl FnOnce() -> Result<Voids, String>) -> Result<Arc<Voids>, String> {
        let make = || make().map(Arc::new);
        let Some(key) = self.insert_key(o, depth) else { return make() };
        let weigh = |(_, text): &(_, String), cuts: &Arc<Voids>| {
            text.capacity() + cuts.iter().map(|t| std::mem::size_of_val(t) + t.capacity() * size_of::<[P3; 3]>()).sum::<usize>()
        };
        self.derived.kept(&self.objects, |v| &mut v.voids, key, weigh, make)
    }

    fn insert_key(&self, o: &Opening, depth: f64) -> Option<(u64, String)> {
        Some((depth.to_bits(), self.variant(o.object.as_deref()?, &o.type_name, &o.params)?))
    }

    /// Resolved inputs shared by equal variants. Each placement still owns
    /// its transform, adaptive frames, paint and solid operations.
    pub fn component_values(&self, c: &Component) -> Result<Arc<BTreeMap<String, Val>>, String> {
        self.derived.variant_values(&self.objects, &c.object, &c.type_name, &c.params, crate::object::DEFAULT_WALL)
    }

    /// The marks `make` works out of component `c`'s symbols at `detail`: what they are of is what its values are of, so they are
    /// kept as those are, for every view and every copy of the model.
    pub(crate) fn kept_marks(
        &self,
        c: &Component,
        detail: Option<Detail>,
        make: impl FnOnce() -> Result<Vec<Tagged>, String>,
    ) -> Result<Marks, String> {
        let make = || make().map(Arc::new);
        let Some(variant) = self.variant(&c.object, &c.type_name, &c.params) else { return make() };
        let weigh = |(_, text): &(_, String), marks: &Marks| text.capacity() + crate::component_geometry::marks_weight(marks);
        self.derived.kept(&self.objects, |v| &mut v.marks, (detail, variant), weigh, make)
    }

    /// The box the forms of a component of `object`, of type `type_name` with `params` of its own, are within, in its own axes
    /// ([`ObjectDefinition::conservative_bounds`]); none where that isn't known. Asked of each component a view may show: an
    /// imported table's took twelve milliseconds of its formulas each time.
    pub fn component_box(&self, object: &str, type_name: &str, params: &BTreeMap<String, serde_json::Value>) -> Option<[P3; 2]> {
        let definition = self.objects.get(object)?;
        let make = || {
            let values = self.derived.variant_values(&self.objects, object, type_name, params, crate::object::DEFAULT_WALL)?;
            Ok(definition.conservative_bounds(&values))
        };
        let Some(variant) = self.variant(object, type_name, params) else { return make().ok().flatten() };
        self.derived.kept(&self.objects, |v| &mut v.boxes, variant, |text, _| text.capacity(), make).ok().flatten()
    }

    /// A component's object, type and those of its own values its object has, as text: what its values are of.
    fn variant(&self, object: &str, type_name: &str, params: &BTreeMap<String, serde_json::Value>) -> Option<String> {
        let overrides = Model::object_overrides(self.objects.get(object)?, params);
        serde_json::to_string(&(object, type_name, overrides)).ok()
    }
}

impl Derived {
    pub(crate) fn opening_values(&self, objects: &Shared<Objects>, o: &Opening, wall: f64) -> Result<Arc<Inputs>, String> {
        let name = o.object.as_ref().ok_or("missing opening object")?;
        self.variant_values(objects, name, &o.type_name, &o.params, wall)
    }

    fn variant_values(
        &self,
        objects: &Shared<Objects>,
        name: &str,
        variant: &str,
        params: &BTreeMap<String, serde_json::Value>,
        wall: f64,
    ) -> Result<Arc<Inputs>, String> {
        let object = objects.get(name).ok_or_else(|| format!("object `{name}` doesn't exist"))?;
        let make = || object.values_in(variant, params, wall).map(Arc::new);
        // Only declared parameters reach resolve(). Include their exact
        // sorted overrides and compare keys, not just their hashes.
        let overrides = Model::object_overrides(object, params);
        let Ok(key) = serde_json::to_string(&(name, variant, wall.to_bits(), overrides)) else { return make() };
        self.kept(objects, |v| &mut v.inputs, key, input_weight, make)
    }

    /// What `make` works out of `key` and `objects`: kept in `slot` of the values, or made now and kept there.
    fn kept<K: Eq + Hash, V: Clone>(
        &self,
        objects: &Shared<Objects>,
        slot: impl Fn(&mut Values) -> &mut Kept<K, V>,
        key: K,
        weigh: impl Fn(&K, &V) -> usize,
        make: impl FnOnce() -> Result<V, String>,
    ) -> Result<V, String> {
        let current = |v: &Values| v.objects.as_ref().is_some_and(|id| id.is_of(objects));
        if let Ok(mut v) = self.values.lock()
            && current(&v)
            && let Some(kept) = slot(&mut v).entries.get(&key)
        {
            return Ok(kept.clone());
        }
        // Never hold the lock during formula evaluation or while cutting a
        // custom void for the reported opening area. Failures are not cached.
        let made = make()?;
        let bytes = 192 + weigh(&key, &made);
        if bytes <= BUDGET
            && let Ok(mut v) = self.values.lock()
        {
            if !current(&v) {
                *v = Values { objects: Some(objects.identity()), ..Values::default() };
            }
            let kept = slot(&mut v);
            // Another thread worked it out meanwhile: one copy of it is shared.
            if let Some(first) = kept.entries.get(&key) {
                return Ok(first.clone());
            }
            if kept.bytes + bytes > BUDGET {
                *kept = Kept::default();
            }
            kept.entries.insert(key, made.clone());
            kept.bytes += bytes;
        }
        Ok(made)
    }
}

fn input_weight(key: &String, made: &Arc<Inputs>) -> usize {
    key.capacity()
        + made
            .iter()
            .map(|(k, v)| {
                let text = if let Val::Text(s) = v { s.capacity() } else { 0 };
                128 + k.capacity() + text
            })
            .sum::<usize>()
}
