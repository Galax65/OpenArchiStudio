//! What `object::nested` has beside its part in `openarchistudio-parametric`.

use super::*;
pub use openarchistudio_parametric::object::nested::*;

/// The shared objects nested in `incoming` (an object loaded into a target holding `has`) made one definition each within it
/// ([`ObjectDefinition::unify_shared`]), then reconciled with the target's, as `answers` say for each the target has otherwise (none:
/// the target's own): `Keep::Project` gives `incoming` the target's,
/// `Keep::Object` overwrites the target's with `incoming`'s, its values too (as `version_and_values` does, keeping the
/// target's own types and part identities). What the target
/// takes: each shared object it gains or has overwritten, by name; and the names it was asked about.
pub fn reconcile_shared(
    incoming: &mut ObjectDefinition,
    name: &str,
    has: &dyn Fn(&str) -> Option<ObjectDefinition>,
    answers: &BTreeMap<String, Keep>,
) -> (Vec<(String, ObjectDefinition)>, Vec<String>) {
    let mut work = incoming.clone();
    match try_reconcile_shared(&mut work, name, has, answers) {
        Ok(result) => {
            *incoming = work;
            result
        }
        Err(_) => Default::default(),
    }
}

pub fn try_reconcile_shared(
    incoming: &mut ObjectDefinition,
    name: &str,
    has: &dyn Fn(&str) -> Option<ObjectDefinition>,
    answers: &BTreeMap<String, Keep>,
) -> Result<SharedLoad, String> {
    let (mut takes, mut asked): (Vec<(String, ObjectDefinition)>, Vec<String>) = (Vec::new(), Vec::new());
    // Its copies of each shared object made one first (the first met), so what the target takes of one never brings back
    // another's copy that differs.
    incoming.try_unify_shared()?;
    for (s, def) in incoming.shared_within() {
        if s == name {
            continue;
        }
        match has(&s) {
            Some(own) if own != def => {
                asked.push(s.clone());
                match answers.get(&s).copied().unwrap_or_default() {
                    Keep::Project => {
                        incoming.try_replace_shared(&s, &own)?;
                    }
                    Keep::Object => {
                        let overwritten = crate::commands::object_reload(def, &own, false);
                        incoming.try_replace_shared(&s, &overwritten)?;
                        takes.push((s, overwritten));
                    }
                }
            }
            Some(_) => {}
            None => takes.push((s, def)),
        }
    }
    // A shared object taken from the target (Keep::Project) or overwritten may be nested in another taken before it, whose
    // definition was read before the change: each taken as `incoming` holds it once all are made, so every definition the
    // target takes holds the same copies, in whatever order they are applied.
    incoming.try_unify_shared()?;
    let now = incoming.shared_within();
    for (s, def) in &mut takes {
        if let Some((_, current)) = now.iter().find(|(n, _)| n == s) {
            def.clone_from(current);
        }
    }
    Ok((takes, asked))
}

/// Object `incoming` loaded into the nested objects `list` under `name`, as Revit's Insert > Load Object in an object does:
/// the shared objects nested in it reconciled with `list`'s as `answers` say ([`reconcile_shared`]) and the ones `list`
/// hasn't added to it; then `incoming` itself, added, or over one of that name defined otherwise as `overwrite` says (`Some(true)`:
/// `version`, keeping `list`'s values where they fit; `Some(false)`: `version_and_values`), refused when it doesn't say. A
/// shared object is one definition across `list`, at every depth. `list` is unchanged on a refusal.
pub fn nest_into(
    list: &mut Vec<ObjectPart>,
    name: &str,
    incoming: ObjectDefinition,
    overwrite: Option<bool>,
    answers: &BTreeMap<String, Keep>,
) -> Result<Nesting, String> {
    nest_with_instances(list, &mut [], name, incoming, overwrite, answers)
}

/// Load into a host with placed instances, carrying their parameter associations over a reload.
pub fn nest_with_instances(
    list: &mut Vec<ObjectPart>,
    instances: &mut [PartPlacement],
    name: &str,
    mut incoming: ObjectDefinition,
    overwrite: Option<bool>,
    answers: &BTreeMap<String, Keep>,
) -> Result<Nesting, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a nested object needs a name".into());
    }
    if incoming.nests(name) {
        return Err(format!("`{name}` nests an object of its own name: an object can't be loaded into itself"));
    }
    let mut report = Nesting::default();
    let at = list.iter().position(|n| n.name == name);
    if let Some(i) = at
        && list[i].object != incoming
        && overwrite.is_none()
    {
        return Err(format!(
            "it nests an object `{name}` already, defined otherwise: load it with `overwrite` `version` or `version_and_values`"
        ));
    }
    let mut work = list.clone();
    let mut bindings = instances.to_vec();
    let has = |n: &str| find(&work, n).map(|f| f.object.clone());
    let (takes, asked) = try_reconcile_shared(&mut incoming, name, &has, answers)?;
    report.shared_asked = asked;
    for (s, def) in takes {
        match work.iter().position(|n| n.name == s) {
            Some(j) => {
                reload_bindings(&mut bindings, &s, &work[j].object, &def)?;
                work[j].object = ObjectDefinition { placed_origin: work[j].object.placed_origin, ..def.clone() };
            }
            None => {
                report.shared_added.push(s.clone());
                work.push(ObjectPart { name: s.clone(), object: def.clone(), ..Default::default() });
            }
        }
        replace_shared(&mut work, &mut bindings, &s, &def, MAX_NESTING + 1)?;
    }
    let now = match at {
        Some(i) if work[i].object == incoming => {
            report.unchanged = true;
            incoming
        }
        Some(i) => {
            let keep = overwrite.unwrap_or(true);
            let now = crate::commands::object_reload(incoming, &work[i].object, keep);
            reload_bindings(&mut bindings, name, &work[i].object, &now)?;
            work[i].object = now.clone();
            report.overwritten = true;
            now
        }
        None => {
            work.push(ObjectPart { name: name.to_string(), object: incoming.clone(), ..Default::default() });
            incoming
        }
    };
    if now.shared {
        replace_shared(&mut work, &mut bindings, name, &now, MAX_NESTING + 1)?;
    }
    *list = work;
    instances.clone_from_slice(&bindings);
    Ok(report)
}
