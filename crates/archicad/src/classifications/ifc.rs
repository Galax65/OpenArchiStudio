//! Translator presets contain a local number-to-IFC dictionary and
//! classification assignments. Use neither localised names nor fixed IDs.
use super::{Data, HashMap, Id, Records};
use openarchistudio_core::ifc::classes as schema;
use openarchistudio_core::object::{IfcClass, MAX_IFC_NAME};

/// The file can hold several presets. Retain only unambiguous definitions.
fn agree<K: Eq + std::hash::Hash, V: Eq>(map: &mut HashMap<K, Option<V>>, id: K, value: V) {
    map.entry(id)
        .and_modify(|previous| {
            if previous.as_ref() != Some(&value) {
                *previous = None;
            }
        })
        .or_insert(Some(value));
}

fn name(v: Data<'_>, at: usize) -> Option<String> {
    if v.int(at).ok()? > MAX_IFC_NAME {
        return None;
    }
    v.text(at).ok()
}

fn dictionary(v: Data<'_>) -> HashMap<usize, Option<String>> {
    let mut names = HashMap::new();
    for (at, row) in v.0.windows(26).enumerate() {
        // Number, version, property count and the first property's
        // triplet (entity, set, attribute). The entity starts with Ifc.
        if &row[20..] != b"I\0f\0c\0" || row[4..6] != [1, 0] || row[10..16] != [1, 0, 1, 0, 1, 0] {
            continue;
        }
        let row = Data(&v.0[at..]);
        if row.int(6).is_ok_and(|n| n > 0)
            && let Ok(number) = row.int(0)
            && let Some(key) = name(row, 16)
            && key.bytes().all(|c| c.is_ascii_alphanumeric())
        {
            agree(&mut names, number, key.to_ascii_uppercase());
        }
    }
    names
}

fn assignment(v: Data<'_>, names: &HashMap<usize, Option<String>>) -> Option<IfcClass> {
    // The classification record holds three strings in the preset's
    // language. Only the item GUID is stable across changes to those texts.
    let mut at = 22;
    for _ in 0..3 {
        if v.short(at).ok()? != 1 {
            return None;
        }
        let len = v.int(at + 2).ok()?;
        if len > 65536 {
            return None;
        }
        at += 6 + 2 * len;
    }
    if v.bytes(at, 4).ok()? != [2, 0, 1, 0] {
        return None;
    }
    at += 4;
    let mut entity = || {
        let class = names.get(&v.int(at).ok()?)?.as_ref()?;
        if v.short(at + 4).ok()? != 1 {
            return None;
        }
        let kind = name(v, at + 6)?;
        at += 10 + 2 * kind.encode_utf16().count();
        // User-defined names have another payload. Neither guess its
        // boundary nor substitute a name for an unknown enumeration.
        if v.byte(at).ok()? != 0 {
            return None;
        }
        at += 1;
        Some((class.as_str(), kind))
    };
    let (product, kind) = entity()?;
    let (ty, type_kind) = entity()?;
    let class = schema::class(product)?;
    if ty.strip_suffix("TYPE")? != product || class.2.is_none() || type_kind != kind || kind == "USERDEFINED" {
        return None;
    }
    let predefined = (!kind.is_empty() && kind != "NOTDEFINED").then_some(kind);
    if predefined.as_deref().is_some_and(|name| !schema::takes(class, name)) {
        return None;
    }
    Some(IfcClass { class: product.to_string(), predefined, object_type: None })
}

fn decode(v: Data<'_>, item: impl Fn(Id) -> bool) -> HashMap<Id, IfcClass> {
    let names = dictionary(v);
    let mut classes = HashMap::new();
    for (at, head) in v.0.windows(24).enumerate() {
        // Version 2 has a pair of occurrence and type declarations. An
        // older single-entity table cannot prove the exported type.
        if head[..4] == [2, 0, 1, 0]
            && head[20..] == [3, 0, 1, 0]
            && let Ok(id) = Data(head).id(4)
            && item(id)
            && let Some(class) = assignment(Data(&v.0[at..]), &names)
        {
            agree(&mut classes, id, class);
        }
    }
    classes.into_iter().filter_map(|(id, c)| c.map(|c| (id, c))).collect()
}

pub(super) fn classes(db: &Records) -> HashMap<Id, IfcClass> {
    let [id] = db.ids("ifc-translators") else { return HashMap::new() };
    decode(db.get(*id), |id| db.is(id, "classification-item"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Compatibility, ObjectDefinitions, Progress, Session, object_definitions::Shape};
    use openarchistudio_core::classification::{Binding, Item, Table};
    use openarchistudio_core::model::{Model, ProjectParameter};
    use serde_json::json;

    fn string(out: &mut Vec<u8>, value: &str) {
        out.extend(1u16.to_le_bytes());
        out.extend((value.encode_utf16().count() as u32).to_le_bytes());
        out.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
    }

    fn dictionary_entry(out: &mut Vec<u8>, number: u32, class: &str) {
        out.extend(number.to_le_bytes());
        out.extend([1, 0, 1, 0, 0, 0, 1, 0, 1, 0]);
        for s in [class, "", "PredefinedType"] {
            string(out, s);
        }
    }

    fn pair(out: &mut Vec<u8>, code: Id, ty: u32, kind: &str) {
        out.extend([2, 0, 1, 0]);
        out.extend(code.to_be_bytes());
        out.extend([3, 0]);
        for s in ["Other language", "", ""] {
            string(out, s);
        }
        out.extend([2, 0, 1, 0]);
        for number in [8103, ty] {
            out.extend(number.to_le_bytes());
            string(out, kind);
            out.push(0);
        }
    }

    fn preset() -> Vec<u8> {
        let mut v = Vec::new();
        dictionary_entry(&mut v, 8103, "IfcFurniture");
        dictionary_entry(&mut v, 9301, "IfcFurnitureType");
        pair(&mut v, 47, 9301, "SHELF");
        v
    }

    #[test]
    fn ifc_translator_requires_matching_ids_dictionary_type_and_kind() {
        let mut v = preset();
        let classify = |v: &[u8]| decode(Data(v), |_| true);
        assert!(decode(Data(&v), |_| false).is_empty());
        assert!(classify(&v[..v.len() - 1]).is_empty());
        pair(&mut v, 48, 8103, "SHELF");
        pair(&mut v, 49, 9301, "INVALID");
        assert_eq!(classify(&v).len(), 1);
        pair(&mut v, 47, 9301, "TABLE");
        pair(&mut v, 47, 9301, "SHELF");
        assert!(classify(&v).is_empty());
        let mut ambiguous = preset();
        dictionary_entry(&mut ambiguous, 8103, "IfcPlate");
        assert!(classify(&ambiguous).is_empty());
    }

    #[test]
    fn ifc_translator_uses_the_current_classification_of_each_placement_after_reload() {
        let mut definitions = ObjectDefinitions::default();
        for i in 0u64..2 {
            let mut shape = Shape { dims: json!({"Width":300,"Depth":150,"Height":900}), ..Shape::default() };
            shape.block(["0", "Width"], ["0", "Height"], ["0", "Depth"], "");
            definitions.register(
                "generic",
                "Case",
                shape,
                Some((0x31415926000043219876000000000001u128 + u128::from(i), json!({"at":[i*500,0]}))),
            );
        }
        let mut session = Session::new();
        let mut report = Compatibility::default();
        definitions.install(&mut session, &Progress::new(), &mut report).unwrap();
        assert!(report.skipped.is_empty());
        session.model_mut().resolve();
        crate::sync_attributes(session.model_mut());
        let m = session.model_mut();
        let ids = m.rare("component");
        assert_eq!(ids.len(), 2);
        let mut table = Table { system: "custom".into(), ..Table::default() };
        table.items.push(Item { code: "F-8".into(), ..Item::default() });
        let class = decode(Data(&preset()), |id| id == 47).remove(&47).unwrap();
        table.ifc_classes.insert("F-8".into(), class);
        m.classification.tables.insert("Fitout".into(), table);
        m.parameters.insert("Code".into(), ProjectParameter { categories: vec!["component".into()], ..ProjectParameter::default() });
        m.classification.bindings.push(Binding { table: "Fitout".into(), parameter: "Code".into(), ..Binding::default() });
        m.elements.get_mut(ids[0]).unwrap().params_mut().unwrap().insert("Code".into(), json!("F-8"));
        let (mut saved, _) = Model::read(&m.to_json().unwrap()).unwrap();
        let file = openarchistudio_core::ifc::export(&saved);
        assert_eq!(file.matches("=IFCFURNITURE(").count(), 1);
        assert_eq!(file.matches("=IFCFURNITURETYPE(").count(), 1);
        assert_eq!(file.matches("=IFCBUILDINGELEMENTPROXY(").count(), 1);
        assert!(file.lines().any(|l| l.contains("=IFCFURNITURE(") && l.contains(".SHELF.")));
        saved.elements.get_mut(ids[0]).unwrap().params_mut().unwrap().remove("Code");
        assert_eq!(openarchistudio_core::ifc::export(&saved).matches("=IFCBUILDINGELEMENTPROXY(").count(), 2);
    }
}
