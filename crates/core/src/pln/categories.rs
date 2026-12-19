//! The structural function and the position in the building are independent
//! of the library, renovation status and the classification tree. Each value
//! owns a set of member GUIDs. Rows and predicates refer to the same set.
use super::{Data, Project, Result, native_guid};
use crate::model::ProjectParameter;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn value(row: Data<'_>) -> Option<(&'static str, &'static str)> {
    let v = row.id(57).ok()?;
    match v {
        0x5a559bcd91f83b42aeec8f32e44d5ea2 => Some(("Building Position", "Exterior")),
        0x6573c1d60fbc2d4db1b106ffd602f746 => Some(("Building Position", "Interior")),
        0xa00ed94db963474f80105f2d12ecb162 => Some(("Structural Function", "Load-bearing")),
        0x63cd359dfc15be4684e4f9a2cd373aa5 => Some(("Structural Function", "Non-load-bearing")),
        _ => None,
    }
}

impl Project<'_> {
    pub(super) fn category_values(&mut self) -> Result<()> {
        let db = self.db;
        let m = self.session.model_mut();
        let mut categories = BTreeMap::<&str, BTreeSet<String>>::new();
        for &id in db.ids("category-value") {
            self.progress.check()?;
            let row = db.get(id);
            if row.0.len() == 115 && matches!(row.id(57)?, 0xb8820cd9b6240048879d263f74f7681d | 0xc25e1eaf5511064abdd9436ddc83b49f) {
                continue; // unassigned
            }
            let Some((field, value)) = value(row) else {
                self.report.partial(id, "unrecognised category value");
                continue;
            };
            let n = row.int(98)?;
            if n.checked_mul(16).and_then(|v| v.checked_add(136)) != Some(row.0.len()) {
                self.report.partial(id, "inconsistent category member list");
                continue;
            }
            for i in 0..n {
                let key = row.id(102 + 16 * i)?;
                let Some(e) = m.elements.get_mut(native_guid(key)) else {
                    self.report.partial(key, "missing category member");
                    continue;
                };
                let category = e.category().to_owned();
                if let Some(params) = e.params_mut() {
                    categories.entry(field).or_default().insert(category);
                    if params.insert(field.into(), value.into()).is_some() {
                        self.report.partial(key, "duplicate category membership");
                    }
                } else {
                    self.report.partial(key, "category not editable");
                }
            }
        }
        // Distinguish geometric components by role, independently of
        // their translated names or the material on their first face.
        for (role, value) in [("shell", "shell"), ("morph", "morph"), ("opening", "void")] {
            for &id in db.ids(role) {
                if let Some(e @ crate::model::Element::Component(_)) = m.elements.get_mut(native_guid(id))
                    && let Some(params) = e.params_mut()
                {
                    params.insert(crate::schedule::ROLE.into(), value.into());
                    if role == "shell" {
                        let row = db.get(id);
                        params.insert(crate::schedule::GAUGE.into(), row.mm(135)?.into());
                        if let Some(name) = self.building_names.get(&row.int(183)?) {
                            params.insert(crate::schedule::CORE_MATERIAL.into(), name.clone().into());
                        }
                    }
                }
            }
        }
        use crate::model::ParameterKind;
        for (key, kind) in [
            (crate::schedule::ROLE, ParameterKind::Text),
            (crate::schedule::GAUGE, ParameterKind::Length),
            (crate::schedule::CORE_MATERIAL, ParameterKind::Text),
        ] {
            if m.elements.iter().any(|(_, e)| e.params().is_some_and(|p| p.contains_key(key))) {
                m.parameters.insert(key.into(), ProjectParameter { kind, categories: vec!["component".into()], ..Default::default() });
            }
        }
        for (field, group) in categories {
            m.parameters.insert(field.to_owned(), ProjectParameter { categories: group.into_iter().collect(), ..Default::default() });
        }
        Ok(())
    }
}
