//! Original values at import. Kept apart from editable inputs so a later
//! change of variant never rewrites the provenance of a placement.

use crate::model::Guid;
use serde::Deserialize;
use serde::Serialize;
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
    pub fn check(&self) -> Result<(), String> {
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
