//! The starter catalogue's building materials: their codes, surfaces, priorities, and the physical values with a source.

use openarchistudio_core::engine::Session;
use openarchistudio_core::language::Language;
use openarchistudio_core::model::{BuildingMaterial, Material, Model};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn built(m: &Model) -> BTreeMap<String, (String, Material, BuildingMaterial)> {
    m.materials.iter().filter_map(|(n, x)| x.building.as_ref().map(|b| (b.code.clone(), (n.clone(), x.clone(), b.clone())))).collect()
}

#[test]
fn every_building_material_has_a_code_a_priority_and_a_surface_of_its_own() {
    let s = Session::new();
    let all = built(&s.model);
    assert_eq!(all.len(), s.model.materials.values().filter(|x| x.building.is_some()).count(), "a code names one material");
    // Three original BM presets, 24 starter constructions and 28 additions.
    assert!(all.len() >= 55, "{}", all.len());
    let mut ranks = BTreeSet::new();
    for (code, (name, x, b)) in &all {
        assert!(ranks.insert(b.priority), "{name} ({code}) shares priority {}", b.priority);
        assert!(s.model.materials[&b.finish].building.is_none(), "{name}");
        if let Some(fill) = &x.cut_pattern {
            assert!(s.model.fill_patterns.contains_key(fill), "{name} is cut with {fill}");
        }
    }
}

#[test]
fn physical_values_are_the_cited_tables_or_unset() {
    let s = Session::new();
    let all = built(&s.model);
    let file: Value = serde_json::from_str(include_str!("../../../model/data/material-properties.json")).unwrap();
    assert!(file["source"]["title"].as_str().unwrap().contains("Approved Document L1"));
    let rows = file["materials"].as_object().unwrap();
    for (code, row) in rows {
        let (name, _, b) = all.get(code).unwrap_or_else(|| panic!("no material {code}"));
        assert_eq!(b.conductivity, row["conductivity"].as_f64().unwrap(), "{name}");
    }
    for (code, (name, _, b)) in &all {
        assert!(rows.contains_key(code) || b.conductivity == 0.0, "{name} has a value with no source");
        assert_eq!((b.heat_capacity, b.embodied_energy, b.embodied_carbon), (0.0, 0.0, 0.0), "{name}");
    }
    assert_eq!((all["IN-50"].1.density, all["IN-50"].2.conductivity), (15.0, 0.04), "expanded polystyrene");
    assert_eq!((all["MT-40"].1.density, all["MT-40"].2.conductivity), (0.0, 0.0), "the table has no aluminium");
}

#[test]
fn the_catalogue_is_whole_in_every_language() {
    let standard = built(&Session::new().model);
    for language in [Language::Russian, Language::Italian, Language::German] {
        let m = Model::new_in("P", language);
        let local = built(&m);
        assert!(local.keys().eq(standard.keys()), "{language:?}");
        for (code, (name, mat, b)) in local {
            let (_, base, original) = &standard[&code];
            assert_eq!(b.conductivity, original.conductivity, "{name}");
            assert_eq!(mat.density, base.density, "{name}");
            assert!(m.materials[&b.finish].building.is_none(), "{name}");
            if let Some(fill) = &mat.cut_pattern {
                assert!(m.fill_patterns.contains_key(fill), "{name} is cut with {fill}");
            }
        }
    }
    assert!(Model::new_in("P", Language::Italian).materials.contains_key("Muratura · arenaria · MS-40"));
}

#[test]
fn a_saved_project_gains_no_materials_when_opened() {
    let mut s = Session::new();
    let name = built(&s.model)["MS-40"].0.clone();
    s.execute("material", &json!({"name": name, "delete": true})).unwrap();
    let back = Model::read(&serde_json::to_string(&s.model).unwrap()).unwrap().0;
    assert!(!back.materials.contains_key(&name), "what was deleted stays deleted");
}
