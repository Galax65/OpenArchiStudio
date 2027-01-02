//! A framed opening may have two translations of the same revision because
//! the seat of the frame was measured from opposite sides. Preserve both
//! drawings and both surface choices, selected by the placement's own side.
use super::{BTreeMap, KEEP_TABLES, Placed, Value, counters, json};
use openarchistudio_oas::{
    MAX_PARAMETERS,
    formula::{MAX_FORMULA, parse},
};

const SIDE: &str = "RevealSide";
const SOURCE: &str = "wido_reveal_side";

fn inputs(row: &Placed) -> Option<BTreeMap<&str, &Value>> {
    let mut fields = BTreeMap::new();
    for field in row.0["definition"]["parameters"].as_array()? {
        let name = field["name"].as_str()?;
        if name.eq_ignore_ascii_case(SIDE)
            || field["input"]["id"].as_str().is_some_and(|id| id.eq_ignore_ascii_case(SOURCE))
            || fields.insert(name, field).is_some()
            || serde_json::to_string(field).ok()?.contains("Value_")
        {
            return None;
        }
    }
    Some(fields)
}

fn parameters(front: &Placed, back: &Placed) -> Option<Vec<Value>> {
    let a = inputs(front)?;
    let b = inputs(back)?;
    let mut fields = front.0["definition"]["parameters"].as_array()?.clone();
    // Different frame faces can read different hidden material slots.
    // Never equate the material ids, even if the two paints currently match.
    let hidden_surface = |p: &Value| p["kind"] == "material" && p["input"]["hidden"] == "1" && p["formula"].is_null();
    for (&name, &field) in &a {
        let Some(&other) = b.get(name) else {
            if !hidden_surface(field) {
                return None;
            }
            continue;
        };
        if field == other {
            continue;
        }
        let mut with_default = other.clone();
        with_default["value"] = field["value"].clone();
        if field != &with_default
            || !field["formula"].is_null()
            || !front.1.values().chain(back.1.values()).all(|values| values.contains_key(name))
        {
            return None;
        }
    }
    for (name, field) in b {
        if !a.contains_key(name) {
            if !hidden_surface(field) {
                return None;
            }
            fields.push(field.clone());
        }
    }
    if fields.len() + 4 > MAX_PARAMETERS {
        return None;
    }
    fields.push(json!({"name":SIDE,"kind":"yesno","value":false,"input":{"id":SOURCE,"hidden":"1","locked":"1"}}));
    Some(fields)
}

fn host_formulas(a: &Value, b: &Value) -> Option<Vec<Value>> {
    let a = a["locals"].as_array()?;
    let b = b["locals"].as_array()?;
    let mut shared = Vec::new();
    if a.first()?["name"] == "Wall_Thickness" {
        if a.first()? != b.first()? {
            return None;
        }
        shared.push(a[0].clone());
    }
    let left = a.get(shared.len())?;
    let right = b.get(shared.len())?;
    if [left, right].iter().any(|f| f["name"] != "Face" || f.as_object().is_none_or(|m| m.len() != 2)) {
        return None;
    }
    let formula = format!("if({SIDE},{},{})", right["formula"].as_str()?, left["formula"].as_str()?);
    if formula.contains("Value_") || formula.len() > MAX_FORMULA || parse(&formula).is_err() {
        return None;
    }
    shared.push(json!({"name":"Face","formula":formula}));
    Some(shared)
}

fn eligible(row: &Placed) -> bool {
    let (meta, placed) = row;
    let def = &meta["definition"];
    meta["whole"] == true
        && !placed.is_empty()
        && meta.get("surface_tiles").is_none()
        && matches!(def["category"].as_str(), Some("door" | "window"))
        && def["library_source"]["guid"].as_str().is_some_and(|id| !id.is_empty())
        && def["library_source"]["revision"].as_str().is_some_and(|id| !id.is_empty())
        && (def["plan_forms"].is_null() || def["plan_forms"].is_number())
        && def["forms"].as_array().is_some_and(|forms| forms.iter().any(|f| f["cuts"] == "host") && forms.iter().any(|f| f["void"] != true))
}

/// Try a pair of complete translations from one entry. Use only a side
/// recorded for every placement. Handing, facing and screen orientation do
/// not determine which reveal the source used. The caller validates the
/// resulting native definition before discarding the two original programs.
pub fn join_reveals(rows: &[Placed], side: impl Fn(u128) -> Option<bool>) -> Option<Placed> {
    let [first, second] = rows else { return None };
    if !rows.iter().all(eligible) {
        return None;
    }
    let (front, back) = if side(*first.1.keys().next()?)? { (second, first) } else { (first, second) };
    let mut values = BTreeMap::new();
    let mut bytes = 0;
    for (row, selected) in [(front, false), (back, true)] {
        bytes += serde_json::to_vec(&row.0).ok()?.len();
        if bytes > KEEP_TABLES / 2 {
            return None;
        }
        for (&id, inputs) in &row.1 {
            if side(id)? != selected || inputs.contains_key(SIDE) {
                return None;
            }
            let mut fields = inputs.clone();
            fields.insert(SIDE.to_owned(), json!(selected));
            if values.insert(id, fields).is_some() {
                return None;
            }
        }
    }
    let a = &front.0["definition"];
    let b = &back.0["definition"];
    let meta = |key: &str| !matches!(key, "parameters" | "locals" | "forms" | "symbols");
    for key in a.as_object()?.keys().chain(b.as_object()?.keys()) {
        if meta(key) && a.get(key) != b.get(key) {
            return None;
        }
    }
    let mut combined = front.0.clone();
    let dst = &mut combined["definition"];
    let shared = host_formulas(a, b)?;
    let prefix = shared.len();
    dst["parameters"] = Value::Array(parameters(front, back)?);
    dst["locals"] = Value::Array(shared);
    dst["forms"] = json!([]);
    dst["symbols"] = json!([]);
    counters::append_program(dst, a, "RevealSide=0", prefix)?;
    counters::append_program(dst, b, "RevealSide=1", prefix)?;
    if serde_json::to_vec(dst).ok()?.len() > KEEP_TABLES / 2 {
        return None;
    }
    if let Some(notes) = back.0["issues"].as_array() {
        if combined["issues"].is_null() {
            combined["issues"] = json!([]);
        }
        let out = combined["issues"].as_array_mut()?;
        for note in notes {
            if !out.contains(note) {
                out.push(note.clone());
            }
        }
    }
    Some((combined, values))
}
