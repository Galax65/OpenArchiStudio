//! What `project_file` has beside its part in `openarchistudio-formats`.

pub use openarchistudio_parametric::project_file::*;
use rayon::prelude::*;
use serde::Serialize;

/// `m` as compact JSON, its elements written on every core: the text `serde_json::to_string` makes of it, byte for byte (a test
/// holds it to that), in a fraction of the time for a project of a million elements.
pub fn json<T: Serialize>(m: T, elements: impl std::borrow::Borrow<crate::ids::Elements>) -> Result<String, String> {
    // The rest of the model, with its elements left empty, then theirs put where its own empty map is.
    let mut rest = serde_json::to_string(&m).map_err(|e| e.to_string())?;
    // The working copy with rekeyed references is finished. Release its
    // object definitions before serializing the independent elements.
    drop(m);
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
    let all: Vec<(crate::ids::Id, crate::ids::Guid, &crate::model::Element)> = elements.borrow().with_guids().collect();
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
    // At this point no part borrows an element. Free the flattened index
    // and any owned chunks before reserving space for the finished text.
    drop(all);
    drop(elements);
    if parts.is_empty() {
        return Ok(rest);
    }
    let size = parts.iter().map(String::len).sum::<usize>() + parts.len() - 1;
    // In a document dominated by pictures and library objects the JSON
    // writer often has room for every element already. Insert the smaller
    // section into the empty braces without duplicating the entire file.
    if size <= rest.capacity() - rest.len() {
        if let [part] = parts.as_slice() {
            rest.insert_str(at + 1, part);
        } else {
            let block = parts.join(",");
            drop(parts);
            rest.insert_str(at + 1, &block);
        }
        return Ok(rest);
    }
    let mut out = String::with_capacity(rest.len() + size);
    out.push_str(&rest[..at + 1]);
    for (i, part) in parts.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&part);
    }
    out.push_str(&rest[at + 1..]);
    Ok(out)
}

#[test]
fn project_member_buffers_preserve_the_registry_and_the_exact_element_text() {
    let mut model = crate::model::Model::new("Storage");
    model.sync_library();
    let registry = serde_json::to_value(&model.library).unwrap();
    let packed: serde_json::Value = serde_json::from_str(&model.to_json().unwrap()).unwrap();
    assert_eq!(packed["library"], registry);
    assert_eq!(serde_json::to_value(&model.library).unwrap(), registry);

    let expected = serde_json::to_string(&model).unwrap();
    let elements = std::mem::take(&mut model.elements);
    assert_eq!(json(&model, &elements).unwrap(), expected);
    assert_eq!(json(model, elements).unwrap(), expected);
}
