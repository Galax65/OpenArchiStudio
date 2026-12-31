//! Parameter transfer: an element's settings read, and given to others of its category (`openarchistudio_core::transfer`).

use super::*;
use crate::transfer;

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
    let (matched, skipped): (Vec<Id>, Vec<Id>) =
        ids_param(c, m, p)?.into_iter().partition(|id| m.elements.get(*id).is_some_and(|e| e.category() == category));
    if matched.is_empty() {
        return Err(bad(c, format!("none of the elements is a {category}: settings go to elements of the same category")));
    }
    let mut modified = Vec::new();
    for id in matched {
        let mut fields = transfer::changes(&s.model, id, settings).map_err(|e| bad(c, e))?;
        if fields.is_empty() {
            continue;
        }
        fields.insert("id".into(), json!(id));
        modify(s, &Value::Object(fields))?;
        modified.push(id);
    }
    Ok(json!({"modified": modified, "skipped": skipped}))
}
