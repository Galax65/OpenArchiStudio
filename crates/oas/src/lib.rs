//! Versioned object source mapping. Both import and authoring share this boundary.
//! The caller validates the result against the project model before installing it.
use serde_json::{Value, json};
pub const MAX_PACKAGE: usize = 64 << 20;
pub const MAX_OBJECTS: usize = 10_000;
pub const VERSION: u64 = 2;

const FIELDS: &[(&str, &str)] = &[
    ("id", "library_id"),
    ("names", "localized_names"),
    ("inputs", "parameters"),
    ("variants", "types"),
    ("body", "forms"),
    ("plan", "symbols"),
    ("parts", "nested"),
    ("placements", "nested_instances"),
];

const PLACEMENT: &[(&str, &str)] = &[("object", "family"), ("variant", "type"), ("values", "params")];

fn fields(value: &mut Value, keys: &[(&str, &str)], writing: bool) -> Result<(), String> {
    let data = value.as_object_mut().ok_or("object record expected")?;
    for &(native, internal) in keys {
        let (from, to) = if writing { (internal, native) } else { (native, internal) };
        if let Some(v) = data.remove(from)
            && data.insert(to.into(), v).is_some()
        {
            return Err(format!("duplicate field {native}"));
        }
    }
    Ok(())
}

// Descend only through the typed part records. Variant names, input names and
// user values may contain any of the same words and must never be rewritten.
fn map_definition(v: &mut Value, writing: bool, depth: usize) -> Result<(), String> {
    if depth > 32 {
        return Err("object parts nested too deeply".into());
    }
    fields(v, FIELDS, writing)?;
    // Only the input's declared kind is a schema token. A parameter, a
    // variant or an arbitrary value can itself be named "familytype".
    let (inputs, from, to) = if writing { ("inputs", "familytype", "variant") } else { ("parameters", "variant", "familytype") };
    if let Some(inputs) = v.get_mut(inputs).and_then(Value::as_array_mut) {
        for input in inputs {
            if let Some(kind) = input.get_mut("kind")
                && kind == from
            {
                *kind = Value::from(to);
            }
        }
    }
    if let Some(parts) = v.get_mut(if writing { "parts" } else { "nested" }).and_then(Value::as_array_mut) {
        for part in parts {
            fields(part, &[("object", "family")], writing)?;
            if let Some(child) = part.get_mut(if writing { "object" } else { "family" }) {
                map_definition(child, writing, depth + 1)?;
            }
        }
    }
    if let Some(items) = v.get_mut(if writing { "placements" } else { "nested_instances" }).and_then(Value::as_array_mut) {
        for item in items {
            fields(item, PLACEMENT, writing)?;
        }
    }
    Ok(())
}

/// Partial edits use the same fields as a complete definition.
pub fn decode_fields(v: &mut Value) -> Result<(), String> {
    map_definition(v, false, 0)
}

/// Embedded objects inherit their name and version from the project.
pub fn encode_fields(v: &mut Value) -> Result<(), String> {
    map_definition(v, true, 0)
}

pub fn decode(mut v: Value) -> Result<Value, String> {
    let version = v.as_object_mut().ok_or("object definition expected")?.remove("oas").and_then(|v| v.as_u64());
    if !matches!(version, Some(1..=VERSION)) {
        return Err("unsupported OAS version".into());
    }
    decode_fields(&mut v)?;
    if !v["name"].as_str().is_some_and(|s| !s.trim().is_empty()) {
        return Err("missing object name".into());
    }
    Ok(v)
}

pub fn encode(mut definition: Value) -> Result<Value, String> {
    encode_fields(&mut definition)?;
    definition["oas"] = json!(VERSION);
    Ok(definition)
}

// Reproducible content revision for comparison. Integrity is checked separately by ZIP.
pub fn revision(source: &Value) -> String {
    let hash = source.to_string().bytes().fold(0xcbf29ce484222325u64, |h, byte| (h ^ u64::from(byte)).wrapping_mul(0x100000001b3));
    format!("{hash:016x}")
}
