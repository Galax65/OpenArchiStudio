//! What `files` has for the crates below `openarchistudio-core`, which holds the rest of it.

/// Keep resource keys independent of the UI language, even in a translated project.
pub(crate) fn bundled_object(source: &str, language: crate::language::Language) -> Result<serde_json::Value, String> {
    bundled_with_materials(source, |key| language.word(key).to_owned())
}

pub fn bundled_with_materials(source: &str, resolve: impl Fn(&str) -> String) -> Result<serde_json::Value, String> {
    let mut def = openarchistudio_oas::decode(serde_json::from_str(source).map_err(|e| e.to_string())?)?;
    for p in def["parameters"].as_array_mut().ok_or("missing inputs")? {
        if p["kind"] == "material"
            && let Some(key) = p["value"].as_str()
        {
            p["value"] = serde_json::Value::String(resolve(key));
        }
    }
    Ok(def)
}
