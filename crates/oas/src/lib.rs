//! Versioned object source mapping. Both import and authoring share this boundary.
//! The caller validates the result against the project model before installing it.
use serde_json::{Value, json};
pub const MAX_PACKAGE: usize = 64 << 20;
pub const MAX_OBJECTS: usize = 10_000;
pub const VERSION: u64 = 1;

const FIELDS: &[(&str, &str)] = &[
    ("id", "library_id"),
    ("names", "localized_names"),
    ("inputs", "parameters"),
    ("variants", "types"),
    ("body", "forms"),
    ("plan", "symbols"),
];

pub fn decode(mut v: Value) -> Result<Value, String> {
    let data = v.as_object_mut().ok_or("object definition expected")?;
    if data.remove("oas").and_then(|v| v.as_u64()) != Some(VERSION) {
        return Err("unsupported OAS version".into());
    }
    for &(name, key) in FIELDS {
        if let Some(value) = data.remove(name)
            && data.insert(key.into(), value).is_some()
        {
            return Err(format!("duplicate field {name}"));
        }
    }
    if !v["name"].as_str().is_some_and(|s| !s.trim().is_empty()) {
        return Err("missing object name".into());
    }
    Ok(v)
}

pub fn encode(mut definition: Value) -> Result<Value, String> {
    let data = definition.as_object_mut().ok_or("object definition expected")?;
    for &(name, key) in FIELDS {
        if let Some(value) = data.remove(key)
            && data.insert(name.into(), value).is_some()
        {
            return Err(format!("duplicate field {key}"));
        }
    }
    data.insert("oas".into(), json!(VERSION));
    Ok(definition)
}

// Reproducible content revision for comparison. Integrity is checked separately by ZIP.
pub fn revision(source: &Value) -> String {
    let hash = source.to_string().bytes().fold(0xcbf29ce484222325u64, |h, byte| (h ^ u64::from(byte)).wrapping_mul(0x100000001b3));
    format!("{hash:016x}")
}
