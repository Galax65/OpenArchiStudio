//! What `framing::edit` has beside its part in `openarchistudio-model`.

use crate::commands::bad;
use crate::engine::Session;
pub use openarchistudio_exchange::framing::edit::*;
use serde_json::Value;
use serde_json::json;

/// `framing_member`: members of a framed wall given another section or plies, left out, taken back in, or reset.
pub(crate) fn command(s: &mut Session, p: &Value) -> Result<Value, String> {
    let c = "framing_member";
    crate::commands::only(c, p, &["id", "key", "keys", "section", "plies", "exclude", "reset"])?;
    let m = &s.model;
    let ids = crate::commands::ids_param(c, m, p)?;
    let [id] = ids[..] else { return Err(bad(c, "`id`, one framed wall, is required")) };
    let w = m.wall(id).ok_or_else(|| bad(c, format!("{id} isn't a wall: only a wall's framing members are edited one by one")))?;
    if m.wall_framing(w).is_none() {
        return Err(bad(c, format!("wall {id} isn't framed: `frame` it first")));
    }
    let mut keys: Vec<String> = match (p.get("key"), p.get("keys")) {
        (Some(k), None) => vec![k.as_str().ok_or_else(|| bad(c, "`key` is a member's key, as `framing` lists it"))?.to_string()],
        (None, Some(Value::Array(ks))) => ks
            .iter()
            .map(|k| k.as_str().map(String::from).ok_or_else(|| bad(c, "`keys` are members' keys, as `framing` lists them")))
            .collect::<Result<_, _>>()?,
        _ => return Err(bad(c, "give `key`, one member's key, or `keys`, a list of them, as `framing` lists them")),
    };
    keys.dedup();
    if keys.is_empty() || keys.len() > MAX_EDITS {
        return Err(bad(c, format!("1 to {MAX_EDITS} keys")));
    }
    let section = match p.get("section") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let a: Vec<f64> = v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
            match a[..] {
                [t, d] if [t, d].iter().all(|x| x.is_finite() && *x >= 1.0 && *x <= MAX_SECTION) => Some([t, d]),
                _ => return Err(bad(c, format!("`section` is [thickness, depth], each 1 to {MAX_SECTION} mm"))),
            }
        }
    };
    let plies = match p.get("plies") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| (1..=MAX_PLIES).contains(n))
                .ok_or_else(|| bad(c, format!("`plies` is a whole number from 1 to {MAX_PLIES}")))?,
        ),
    };
    let flag = |k: &str| match p.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(bad(c, format!("`{k}` is true or false"))),
    };
    let (exclude, reset) = (flag("exclude")?, flag("reset")?.unwrap_or(false));
    if !reset && section.is_none() && plies.is_none() && exclude.is_none() {
        return Err(bad(c, "give `section`, `plies`, `exclude` or `reset`"));
    }
    // Every key must name a member the wall has, as it is framed without its edits; a reset may name an edit that sleeps.
    let all = super::unedited(m, id).map_err(|e| bad(c, format!("wall {id}: {e}")))?.map(|f| f.members).unwrap_or_default();
    let edited = |k: &String| reset && w.framing_edits.iter().any(|e| &e.key == k);
    if let Some(k) = keys.iter().find(|k| !all.iter().any(|x| &x.key == *k) && !edited(k)) {
        return Err(bad(c, format!("wall {id} has no framing member `{k}`; `framing {{id: {id}}}` lists its members' keys")));
    }
    let Some(crate::model::Element::Wall(w)) = s.model_mut().elements.get_mut(id) else { return Err(bad(c, "no such wall")) };
    for k in &keys {
        let at = w.framing_edits.iter().position(|e| &e.key == k);
        let mut e = at.map(|i| w.framing_edits[i].clone()).unwrap_or_else(|| MemberEdit { key: k.clone(), ..MemberEdit::default() });
        if reset {
            e = MemberEdit { id: e.id, guid: e.guid, key: k.clone(), ..MemberEdit::default() };
        }
        if section.is_some() {
            e.section = section;
        }
        if plies.is_some() {
            e.plies = plies;
        }
        if let Some(x) = exclude {
            e.excluded = x;
        }
        match (at, e.is_empty()) {
            (Some(i), true) => {
                w.framing_edits.remove(i);
            }
            (Some(i), false) => w.framing_edits[i] = e,
            (None, false) => w.framing_edits.push(e),
            (None, true) => {}
        }
    }
    let m = &s.model;
    let f = super::wall(m, id).map_err(|e| bad(c, format!("wall {id}: {e}")))?;
    let members: Vec<Value> = f
        .as_ref()
        .map(|f| f.members.iter().filter(|x| keys.contains(&x.key)).map(|x| super::member_json(f, x)).collect())
        .unwrap_or_default();
    let edits = m.wall(id).map(|w| serde_json::to_value(&w.framing_edits).unwrap_or(Value::Null)).unwrap_or(Value::Null);
    Ok(json!({"id": id, "members": members, "edits": edits, "warnings": f.map(|f| f.warnings.clone()).unwrap_or_default()}))
}
