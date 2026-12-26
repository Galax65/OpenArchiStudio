//! What `project_file` has beside its part in `openarchistudio-formats`.

pub use openarchistudio_parametric::project_file::*;
use rayon::prelude::*;
use serde::Serialize;

/// `m` as compact JSON, its elements written on every core: the text `serde_json::to_string` makes of it, byte for byte (a test
/// holds it to that), in a fraction of the time for a project of a million elements.
pub fn json<T: Serialize>(m: &T, elements: &crate::ids::Elements) -> Result<String, String> {
    // The rest of the model, with its elements left empty, then theirs put where its own empty map is.
    let rest = serde_json::to_string(m).map_err(|e| e.to_string())?;
    let Some(at) = top_level_key(&rest, "elements") else { return Err("a model's JSON has no `elements`".into()) };
    let empty = "{}";
    if rest.get(at..at + empty.len()) != Some(empty) {
        return Err("a model's elements weren't left empty to be written apart".into());
    }
    #[derive(Serialize)]
    struct With<'a> {
        guid: crate::ids::Guid,
        #[serde(flatten)]
        e: &'a crate::model::Element,
    }
    let all: Vec<(crate::ids::Id, crate::ids::Guid, &crate::model::Element)> = elements.with_guids().collect();
    let parts: Vec<String> = all
        .par_chunks(4096)
        .map(|chunk| {
            let mut out = Vec::with_capacity(chunk.len() * 256);
            for (i, (id, guid, e)) in chunk.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                serde_json::to_writer(&mut out, &id.to_string()).map_err(|e| e.to_string())?;
                out.push(b':');
                serde_json::to_writer(&mut out, &With { guid: *guid, e }).map_err(|e| e.to_string())?;
            }
            String::from_utf8(out).map_err(|e| e.to_string())
        })
        .collect::<Result<_, String>>()?;
    let mut out = String::with_capacity(rest.len() + parts.iter().map(String::len).sum::<usize>() + parts.len() + 2);
    out.push_str(&rest[..at]);
    out.push('{');
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(part);
    }
    out.push('}');
    out.push_str(&rest[at + empty.len()..]);
    Ok(out)
}
