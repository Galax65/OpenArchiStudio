//! What `object::select` has beside its part in `openarchistudio-parametric`.

use super::ObjectDefinition;
use crate::ids::Guid;
use crate::ids::Id;
pub use openarchistudio_parametric::object::select::*;

/// The parts of `object` `text` names, as Select by ID finds a project's elements (`inquiry::find`): by id or by GUID
/// (dashed or not, braced or not, in either case, or as an IFC GlobalId's 22 characters), any number of them, separated by
/// spaces, commas, semicolons or lines; too long a list is cut as a project's is. A part with no id yet is found by its
/// GUID alone, one with neither by nothing.
pub fn find(object: &ObjectDefinition, text: &str) -> Found {
    let parts: Vec<(Picked, Id, Guid)> = all(object).into_iter().filter_map(|p| ident(object, p).map(|(id, g)| (p, id, g))).collect();
    let mut out = Found::default();
    for word in crate::inquiry::words(text) {
        let named = crate::inquiry::guid_of(word).and_then(|g| {
            parts.iter().find(|(_, id, guid)| match g.pending() {
                Some(n) => !crate::ids::unset(id) && *id == n,
                None => !guid.is_nil() && *guid == g,
            })
        });
        match named {
            Some((p, ..)) if out.picked.contains(p) => {}
            Some((p, ..)) => out.picked.push(*p),
            None => out.missing.push(word.to_string()),
        }
    }
    out
}
