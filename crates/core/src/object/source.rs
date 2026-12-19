//! Original values at import. Kept apart from editable inputs so a later
//! change of variant never rewrites the provenance of a placement.
use crate::model::{Guid, Id, Model};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub name: String,
    pub kind: String,
    pub value: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<[usize; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub descriptions: Vec<String>,
    #[serde(default)]
    pub flags: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableRef {
    /// Source identity is independent of the shared native data.
    pub source: Guid,
    pub data: Guid,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    /// Name and revision stored in the placement, and those resolved by
    /// its library when the project was last updated.
    pub original_name: String,
    pub name: String,
    pub resolved_revision: Guid,
    pub object: Guid,
    pub revision: Guid,
    pub user: TableRef,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<TableRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<TableRef>,
}
impl Origin {
    pub fn tables(&self) -> impl Iterator<Item = &TableRef> {
        std::iter::once(&self.user).chain(&self.current).chain(&self.program)
    }
}

/// Tables are shared between instances and between history snapshots.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub placements: BTreeMap<Guid, Origin>,
    pub tables: BTreeMap<Guid, Vec<Field>>,
}

impl Source {
    pub fn is_empty(&self) -> bool {
        self.placements.is_empty() && self.tables.is_empty()
    }
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.placements.values().any(|o| o.tables().any(|t| !self.tables.contains_key(&t.data))) {
            return Err("Missing source parameter table".into());
        }
        for f in self.tables.values().flatten() {
            let valid = match f.shape {
                Some([rows, columns]) => {
                    rows > 0
                        && rows
                            .checked_mul(columns.max(1))
                            .is_some_and(|count| f.value.as_array().is_some_and(|a| a.len() == count && a.iter().all(scalar)))
                }
                None => scalar(&f.value),
            };
            if !valid || f.name.is_empty() || f.kind.is_empty() {
                return Err("Invalid source field".into());
            }
        }
        Ok(())
    }
}

fn scalar(v: &serde_json::Value) -> bool {
    v.is_boolean() || v.is_number() || v.is_string()
}

impl Model {
    /// Keep a placement's original table when a paste or an insertion
    /// gives the placement a new GUID. Different revisions of one project
    /// can carry different data under the same external table ID.
    pub(crate) fn import_source_inputs(&mut self, from: &Model, ids: &BTreeMap<Id, Id>) {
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
    pub(crate) fn trim_source_inputs(&mut self) {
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
