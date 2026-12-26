//! What `object::validate` has beside its part in `openarchistudio-parametric`.

use super::not_a_parameter;
use crate::model::Model;
pub use openarchistudio_parametric::object::validate::*;
use std::collections::BTreeSet;

/// What a command must leave true of the objects it made or changed, which [`ObjectDefinition::check`] doesn't ask of every object
/// because a file from before it may break it and still open: no formula says a name that isn't one of its object's
/// parameters. An object changed that held one before passes while the change adds no new one, so a command that only
/// touches it in passing (a material renamed) isn't refused for what it found; the `object` command, which edits it, asks
/// all of them ([`ObjectDefinition::problems`]). `before` is the project the command began with.
pub fn check_object_edits(now: &Model, before: &Model) -> Result<(), String> {
    if now.objects.same_allocation(&before.objects) {
        return Ok(());
    }
    for (name, f) in now.objects.iter() {
        let was = before.objects.get(name);
        if was == Some(f) {
            continue;
        }
        let old: BTreeSet<(String, String)> = was.map(unknown_names).unwrap_or_default().into_iter().map(|(_, x, n)| (x, n)).collect();
        let new: Vec<String> = unknown_names(f)
            .into_iter()
            .filter(|(_, x, n)| !old.contains(&(x.clone(), n.clone())))
            .map(|(who, formula, n)| format!("object `{name}`: {who}: formula `{formula}`: {}", not_a_parameter(&n, &f.parameters)))
            .collect();
        if !new.is_empty() {
            return Err(new.join("\n"));
        }
    }
    Ok(())
}
