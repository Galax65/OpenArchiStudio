//! A library ID belongs to a definition. Names are display and lookup aliases only.
//! Project keys are kept verbatim because instance, type and nested references use them.

use super::ObjectDefinition;
use crate::model::Model;

impl Model {
    /// Number of linked placements and exceptions for each field of a variant.
    pub fn variant_impact(&self, key: &str, variant: &str) -> (usize, std::collections::BTreeMap<String, usize>) {
        let mut count = 0;
        let mut exceptions = std::collections::BTreeMap::new();
        if let Some(definition) = self.objects.get(key) {
            let names: std::collections::BTreeSet<_> = definition.variant_inputs().map(|p| p.name.as_str()).collect();
            for e in self.elements.values().filter(|e| e.object_ref() == Some((key, variant))) {
                count += 1;
                if let Some(params) = e.params() {
                    for name in params.keys().filter(|k| names.contains(k.as_str())) {
                        *exceptions.entry(name.clone()).or_default() += 1;
                    }
                }
            }
        }
        (count, exceptions)
    }

    /// Resolve once on input. Never store a translated alias in an instance.
    pub fn library_key<'a>(&'a self, query: &str) -> Result<Option<&'a str>, String> {
        if let Some((key, _)) = self.objects.get_key_value(query) {
            return Ok(Some(key));
        }
        if query.trim().is_empty() {
            return Ok(None);
        }
        let query = query.trim();
        if let Some((key, _)) = self.objects.iter().find(|(_, f)| f.library_id == query) {
            return Ok(Some(key));
        }
        let needle = query.to_lowercase();
        let mut keys = self
            .objects
            .iter()
            .filter(|(k, f)| k.to_lowercase() == needle || f.localized_names.values().any(|s| s.to_lowercase() == needle));
        let found = keys.next().map(|(key, _)| key.as_str());
        if keys.next().is_some() {
            return Err(format!("Ambiguous library name `{query}`; use the project key or library ID"));
        }
        Ok(found)
    }
}

impl Model {
    /// Build a project-local definition without removing the originals. Its anchor
    /// is the insertion point of the first component. Keep the construction of
    /// each part and feed it the actual variant and individual parameter values.
    pub fn object_from_selection(&self, ids: &[crate::ids::Id]) -> Result<ObjectDefinition, String> {
        use super::{Expr, ObjectPart, PartPlacement, nested};
        use crate::model::Element;
        use std::collections::{BTreeMap, BTreeSet};
        if ids.is_empty() || ids.len() > nested::MAX_NESTED_INSTANCES {
            return Err(format!("select 1 to {} components", nested::MAX_NESTED_INSTANCES));
        }
        let mut object = ObjectDefinition {
            library_id: format!("project.{}", crate::ids::Guid::new()),
            types: BTreeMap::from([("Standard".into(), BTreeMap::new())]),
            ..ObjectDefinition::default()
        };
        let mut seen = BTreeSet::new();
        let mut first = None;
        for &id in ids {
            let Some(Element::Component(c)) = self.elements.get(id) else {
                return Err(format!("select free-standing components only, check {id}"));
            };
            if !seen.insert(id) {
                return Err(format!("repeated component {id}"));
            }
            let part = self.objects.get(&c.object).ok_or("missing object")?;
            if self.placed_by_points(c)
                || c.host.is_some()
                || c.tilt.is_some()
                || c.mirrored
                || c.panel.is_some()
                || !part.connectors.is_empty()
            {
                return Err(format!("component {id} has a special placement or connections that cannot be nested"));
            }
            if object.nested_object(&c.object).is_none() {
                if object.nested.len() >= nested::MAX_NESTED {
                    return Err("too many different objects in the selection".into());
                }
                object.nested.push(ObjectPart { name: c.object.clone(), object: part.clone(), ..Default::default() });
            }
            let params = part
                .parameters
                .iter()
                .filter_map(|p| Some((&p.name, c.params.get(&p.name)?)))
                .map(|(name, v)| {
                    let expr = if let Some(n) = v.as_f64() {
                        Expr::Number(n)
                    } else if let Some(flag) = v.as_bool() {
                        Expr::Number(f64::from(flag))
                    } else if let Some(text) = v.as_str() {
                        Expr::Formula(text.into())
                    } else {
                        return Err(format!("cannot embed {name} on component {id}"));
                    };
                    Ok((name.clone(), expr))
                })
                .collect::<Result<_, String>>()?;
            let height = self.elevation(c.level) + c.offset;
            let (origin, z) = *first.get_or_insert((c.at, height));
            let delta = c.at - origin;
            object.nested_instances.push(PartPlacement {
                object: c.object.clone(),
                type_name: c.type_name.clone(),
                params,
                at: [Expr::Number(delta.0), Expr::Number(delta.1)],
                offset: Expr::Number(height - z),
                angle: Expr::Number(c.angle),
                ..Default::default()
            });
        }
        object.check(&|n| self.materials.contains_key(n))?;
        Ok(object)
    }
}
