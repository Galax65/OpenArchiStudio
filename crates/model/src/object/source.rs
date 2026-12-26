//! What `object::source` has beside its part in `openarchistudio-parametric`.

use crate::model::Id;
use crate::model::Model;
pub use openarchistudio_parametric::object::source::*;
use std::collections::BTreeMap;

impl Model {
    /// Keep a placement's original table when a paste or an insertion
    /// gives the placement a new GUID. Different revisions of one project
    /// can carry different data under the same external table ID.
    pub fn import_source_inputs(&mut self, from: &Model, ids: &BTreeMap<Id, Id>) {
        if from.source_inputs.is_empty() {
            return;
        }
        let mut mapped = BTreeMap::new();
        for (&old, &new) in ids {
            let Some((source, _)) = from.source_parameters(old) else { continue };
            let mut entry = source.clone();
            let key = self.guid(new);
            let book = std::sync::Arc::make_mut(&mut self.source_inputs);
            for row in std::iter::once(&mut entry.user).chain(&mut entry.current).chain(&mut entry.program) {
                let Some(fields) = from.source_inputs.tables.get(&row.data) else { continue };
                row.data = *mapped.entry(row.data).or_insert_with(|| {
                    let mut table = row.data;
                    if book.tables.get(&table).is_some_and(|prior| prior != fields) {
                        while book.tables.contains_key(&table) || from.source_inputs.tables.contains_key(&table) {
                            table = self.elements.fresh();
                        }
                    }
                    book.tables.entry(table).or_insert_with(|| fields.clone());
                    table
                });
            }
            book.placements.insert(key, entry);
        }
    }

    /// The clipboard must not carry metadata belonging to unselected objects.
    pub fn trim_source_inputs(&mut self) {
        if self.source_inputs.is_empty() {
            return;
        }
        let mut out = Source::default();
        for (&guid, entry) in &self.source_inputs.placements {
            if self.elements.contains_key(guid) {
                out.placements.insert(guid, entry.clone());
                for t in entry.tables() {
                    if let Some(fields) = self.source_inputs.tables.get(&t.data) {
                        out.tables.entry(t.data).or_insert_with(|| fields.clone());
                    }
                }
            }
        }
        self.source_inputs = std::sync::Arc::new(out);
    }
}

impl Model {
    pub fn source_parameters(&self, id: Id) -> Option<(&Origin, &[Field])> {
        let source = &self.source_inputs;
        if source.is_empty() {
            return None;
        }
        let key = self.elements.guid(id)?;
        let origin = source.placements.get(&key)?;
        Some((origin, source.tables.get(&origin.user.data)?))
    }
}
