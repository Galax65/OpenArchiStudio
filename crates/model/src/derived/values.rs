//! Object formulas run in local coordinates. Only the definition,
//! variant, overrides and effective wall thickness enter that evaluation.
//! Keep placement, handedness and the wall cut outside this cache.

use super::{BTreeMap, Derived, HashMap};
use crate::model::{Component, Model, Opening};
use crate::object::{ObjectDefinition, Val};
use crate::shared::{Identity, Shared};
use std::sync::Arc;

type Objects = BTreeMap<String, ObjectDefinition>;
type Inputs = BTreeMap<String, Val>;
const BUDGET: usize = 64 << 20;

#[derive(Default)]
pub(super) struct Values {
    objects: Option<Identity<Objects>>,
    entries: HashMap<String, Arc<Inputs>>,
    bytes: usize,
}

impl Model {
    /// Resolved inputs shared by equal variants. Each placement still owns
    /// its transform, adaptive frames, paint and solid operations.
    pub fn component_values(&self, c: &Component) -> Result<Arc<BTreeMap<String, Val>>, String> {
        self.derived.variant_values(&self.objects, &c.object, &c.type_name, &c.params, crate::object::DEFAULT_WALL)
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
        let current = |v: &Values| v.objects.as_ref().is_some_and(|id| id.is_of(objects));
        if let Ok(v) = self.values.lock()
            && current(&v)
            && let Some(values) = v.entries.get(&key)
        {
            return Ok(Arc::clone(values));
        }
        // Never hold the lock during formula evaluation or while cutting a
        // custom void for the reported opening area. Failures are not cached.
        let made = make()?;
        let bytes = 192
            + key.capacity()
            + made
                .iter()
                .map(|(k, v)| {
                    128 + k.capacity()
                        + match v {
                            Val::Text(s) => s.capacity(),
                            Val::Number(_) => 0,
                        }
                })
                .sum::<usize>();
        if bytes <= BUDGET
            && let Ok(mut v) = self.values.lock()
        {
            if !current(&v) || v.bytes + bytes > BUDGET {
                *v = Values { objects: Some(objects.identity()), ..Values::default() };
            }
            if let Some(values) = v.entries.get(&key) {
                return Ok(Arc::clone(values));
            }
            v.entries.insert(key, Arc::clone(&made));
            v.bytes += bytes;
        }
        Ok(made)
    }
}
