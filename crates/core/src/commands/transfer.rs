//! Parameter transfer: an element's settings read, and given to others of its category (`openarchistudio_core::transfer`).

use super::*;
use crate::transfer;

pub(super) fn transfer_sets(s: &mut Session, p: &Value) -> R {
    let c = "transfer_sets";
    only(c, p, &["sets"])?;
    let sets: transfer::Sets = serde_json::from_value(p["sets"].clone()).map_err(|e| bad(c, e.to_string()))?;
    transfer::validate_sets(&sets).map_err(|e| bad(c, e))?;
    if sets != s.model.types.transfer_sets {
        s.model_mut().types.transfer_sets = sets;
    }
    Ok(json!({"sets":s.model.types.transfer_sets}))
}

pub(super) fn pick_up_settings(s: &mut Session, p: &Value) -> R {
    let c = "pick_up_settings";
    let id = element_id(c, &s.model, p.get("from").ok_or_else(|| bad(c, "`from` (an element id or GUID) is required"))?)?;
    picked(c, &s.model, id)
}

fn picked(c: &str, m: &Model, id: Id) -> R {
    let e = m.elements.get(id).ok_or_else(|| bad(c, format!("no element {id}")))?;
    let settings = transfer::settings(m, id).ok_or_else(|| bad(c, format!("a {} has no settings to pick up", e.category())))?;
    Ok(json!({"category": e.category(), "settings": settings}))
}

pub(super) fn inject_settings(s: &mut Session, p: &Value) -> R {
    let c = "inject_settings";
    let m = &s.model;
    let given = match (p.get("from"), p.get("settings")) {
        (Some(from), None) => picked(c, m, element_id(c, m, from)?)?,
        (None, Some(_)) => p.clone(),
        _ => return Err(bad(c, "give `from` (an element id or GUID), or `category` and `settings` as `pick_up_settings` returns them")),
    };
    let category = given["category"].as_str().ok_or_else(|| bad(c, "`category` is required with `settings`"))?;
    let settings = given["settings"].as_object().ok_or_else(|| bad(c, "`settings` is an object, as `pick_up_settings` returns it"))?;
    let mut filtered = settings.clone();
    if let Some(name) = p.get("set") {
        let set = transfer::Set::named(&m.types.transfer_sets, name.as_str().ok_or_else(|| bad(c, "set must be a name"))?)
            .map_err(|e| bad(c, e))?;
        filtered.retain(|field, _| set.includes(category, field));
    }
    let settings = &filtered;
    let (matched, skipped): (Vec<Id>, Vec<Id>) =
        ids_param(c, m, p)?.into_iter().partition(|id| m.elements.get(*id).is_some_and(|e| e.category() == category));
    if matched.is_empty() {
        return Err(bad(c, format!("none of the elements is a {category}: settings go to elements of the same category")));
    }
    let mut modified = Vec::new();
    for id in matched {
        let mut fields = transfer::changes(&s.model, id, settings).map_err(|e| bad(c, e))?;
        let mut moved = false;
        if let Some(value) = settings.get("layer")
            && s.model.layer_owner(id) == id
        {
            let m = &s.model;
            let layer = value
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .filter(|k| m.project_layers.catalogue.layers.contains_key(k))
                .ok_or_else(|| bad(c, "unknown project layer"))?;
            let old = m.project_layer(id);
            if layer != old {
                if s.layer_context
                    .0
                    .and_then(|view| m.layer_state(view))
                    .is_some_and(|state| state.locked.contains(&old) || state.locked.contains(&layer) || state.hidden.contains(&layer))
                {
                    return Err(bad(c, "layer locked or hidden"));
                }
                let guid = m.guid(id);
                s.model_mut().project_layers.members.insert(guid, layer);
                moved = true;
            }
        }
        if !fields.is_empty() {
            fields.insert("id".into(), json!(id));
            modify(s, &Value::Object(fields))?;
        } else if !moved {
            continue;
        }
        modified.push(id);
    }
    Ok(json!({"modified": modified, "skipped": skipped}))
}

/// Apply non-geometric defaults before validation and history, in the placement's own transaction.
pub(crate) fn apply_defaults(s: &mut Session, first: Id, category: &str, defaults: &Value) -> Result<(), String> {
    let settings = defaults.as_object().ok_or("picked_defaults must be an object")?;
    for id in first..s.model.next_id {
        if s.model.elements.get(id).is_none_or(|e| e.category() != category) {
            continue;
        }
        let mut edits = transfer::changes(&s.model, id, settings)?;
        if !edits.is_empty() {
            edits.insert("id".into(), json!(id));
            modify(s, &Value::Object(edits))?;
        }
    }
    Ok(())
}
