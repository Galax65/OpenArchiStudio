//! What `commands` has for the crates below `openarchistudio-core`, which holds the rest of it.

use crate::model::Element;
use crate::model::Id;
use crate::model::Model;
pub use openarchistudio_drawing::commands::*;
use std::collections::BTreeSet;

/// The element taken by `mo`. Levels have no place in plan; a door or window on its own goes
/// only along its wall, by a translation, else only with its wall.
pub fn transformed(c: &str, m: &Model, id: Id, mo: &Motion, with: &BTreeSet<Id>) -> Result<Element, String> {
    let e = m.elements.get(id).cloned().ok_or_else(|| bad(c, format!("no element {id}")))?;
    transform(c, m, e, id, mo, with)
}
