use super::*;
use serde_json::Value;
use serde_json::json;

#[test]
fn every_file_of_the_folder_is_listed_reads_and_holds_sections_that_can_be() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/codes");
    let mut on_disk = Vec::new();
    for d in Discipline::ALL {
        for f in std::fs::read_dir(root.join(d.key())).unwrap() {
            on_disk.push(format!("{}/{}", d.key(), f.unwrap().file_name().to_string_lossy()));
        }
    }
    on_disk.sort();
    let mut listed: Vec<String> = data::FILES.iter().map(|(p, _)| p.to_string()).collect();
    listed.sort();
    assert_eq!(listed, on_disk, "a code's file is listed in codes/data.rs");
    for (path, text) in data::FILES {
        let c: BuildingCode = serde_json::from_str(text).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert!(path.starts_with(c.discipline.key()), "{path} is a {} code", c.discipline.key());
        // A code's file is named by it; an edition the library keeps for the projects pinned to it, by it and its edition.
        let file = if c.superseded_by.is_empty() { format!("{}.json", c.code) } else { format!("{}@{}.json", c.code, c.edition) };
        assert_eq!(path.rsplit('/').next(), Some(file.as_str()), "{path}");
        c.check_rules().unwrap_or_else(|e| panic!("{path}: {e}"));
        assert!(!c.name.is_empty(), "{path}");
        for (key, v) in &c.sections {
            assert!(section_def(c.discipline, key).is_some(), "{path}: `{key}` is no {} section", c.discipline.key());
            assert!(v.is_object(), "{path}: {key}");
        }
        // A source names a section or a rule the code has, and cites a document it lists.
        for (at, s) in &c.sources {
            let (key, rule) = at.split_once('.').unwrap_or((at, ""));
            let has = c.section(key).is_some_and(|o| rule.is_empty() || o.contains_key(rule));
            assert!(has, "{path}: a source for `{at}`, which it hasn't");
            if let Source::Cited(cite) = s {
                assert!(c.documents.contains_key(&cite.doc), "{path}: `{at}` cites `{}`, which it doesn't list", cite.doc);
            }
        }
        // An amendment amends a code there is.
        if !c.amends.is_empty() {
            assert!(find(c.discipline, &c.amends).is_some(), "{path} amends `{}`, which isn't there", c.amends);
        }
    }
    assert_eq!(codes().len(), data::FILES.len(), "every file reads");
    for d in Discipline::ALL {
        let defaults: Vec<&str> = of(d).filter(|c| c.default).map(|c| c.code.as_str()).collect();
        assert_eq!(defaults.len(), 1, "{}: one default, not {defaults:?}", d.key());
        // One current edition of each code, and no edition twice.
        let mut seen = std::collections::BTreeSet::new();
        for c in codes().iter().filter(|c| c.discipline == d) {
            assert!(seen.insert((c.code.clone(), c.edition.clone())), "{} {} twice", c.code, c.edition);
        }
        for c in of(d) {
            assert_eq!(of(d).filter(|o| o.code == c.code).count(), 1, "{}: one current edition", c.code);
        }
        // Every section a module reads is somewhere in the library, and reads as the module's.
        for def in sections().iter().filter(|s| s.discipline == d && !s.read_by.is_empty()) {
            let lib = library(d, def.key).unwrap_or_else(|| panic!("{} {}: in no code", d.key(), def.key));
            def.check(&lib.sections[def.key]).unwrap_or_else(|e| panic!("{} {}: {e}", lib.code, def.key));
        }
    }
    for p in presets() {
        for (d, pick) in &p.choices {
            let base = find(*d, &pick.code).unwrap_or_else(|| panic!("preset {}: no {} code {}", p.name, d.key(), pick.code));
            assert!(base.amends.is_empty(), "preset {}: {} is an amendment", p.name, pick.code);
            for a in &pick.amendments {
                assert!(find(*d, a).is_some_and(|c| !c.amends.is_empty()), "preset {}: {a}", p.name);
            }
        }
    }
}

/// A code of the project's own, in discipline `d`, amending `amends`, with `section`'s `rules`.
fn own(name: &str, d: Discipline, amends: &str, section: &str, rules: Value) -> BuildingCode {
    let mut c = BuildingCode { code: name.into(), name: name.into(), discipline: d, amends: amends.into(), ..BuildingCode::default() };
    c.sections.insert(section.into(), rules);
    c
}

#[test]
fn a_section_none_of_the_layers_has_comes_from_the_library_and_says_so() {
    let m = Model::new("x");
    let lib = library(Discipline::Architectural, "stairs").unwrap();
    assert!(lib.default, "the default code has the stairs");
    // A discipline's default with no section of it: the library's is read, and named.
    for def in sections().iter().filter(|s| !s.read_by.is_empty()) {
        let r = m.resolve_code(def.discipline, def.key);
        assert!(!r.value.is_empty(), "{}", def.key);
        let base = m.codes.base(def.discipline);
        if !base.sections.contains_key(def.key) {
            assert!(r.from.values().all(|l| matches!(l, Layer::Library(_))), "{}: {:?}", def.key, r.from);
        }
    }
}

#[test]
fn a_code_goes_out_as_xml_with_its_documents_and_tables_and_comes_back_the_same() {
    let mut code = own(
        "Office rules",
        Discipline::Architectural,
        "",
        "egress",
        json!({"exits_by_load": [[500, 2], [1000, 3]], "corridor_width_min": 1118.0, "sprinklers": true, "method": "IBC"}),
    );
    code.region = "Somewhere & co".into();
    code.edition = "3".into();
    code.documents.insert(
        "ibc".into(),
        Document {
            title: "International Building Code".into(),
            edition: "2024".into(),
            url: "https://example.org/ibc?a=1&b=2".into(),
            accessed: "2026-11-16".into(),
            ..Document::default()
        },
    );
    code.sources.insert(
        "egress.corridor_width_min".into(),
        Source::Cited(Citation { doc: "ibc".into(), item: "1020.3".into(), page: "10-62".into(), ..Citation::default() }),
    );
    code.sources.insert("egress".into(), Source::Text("Chapter 10 <means of egress>".into()));
    code.kinds.insert("egress.method".into(), Kind::Practice);
    code.note = "Two lines\nof note".into();
    let text = code.to_xml();
    assert!(text.contains("<rule name=\"exits_by_load\" json=\"[[500,2],[1000,3]]\""), "{text}");
    assert!(text.contains("source-doc=\"ibc\" source-item=\"1020.3\" source-page=\"10-62\""), "{text}");
    let (back, left) = BuildingCode::from_xml(&text, None).unwrap();
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(back, code);
    assert_eq!(back.source("egress", "corridor_width_min").as_deref(), Some("International Building Code (2024), 1020.3, p. 10-62"));
    assert_eq!(back.source("egress", "sprinklers").as_deref(), Some("Chapter 10 <means of egress>"), "the section's");

    // Unknown sections and rules are listed, never refused.
    let odd = "<building-code format='2' discipline='plumbing' name='P'><section name='garden'><rule name='x' value='1'/></section><extra/></building-code>";
    let (p, left) = BuildingCode::from_xml(odd, None).unwrap();
    assert_eq!(p.discipline, Discipline::Plumbing);
    assert_eq!(left, ["section `garden`", "<extra>"]);
    assert!(BuildingCode::from_xml("<building-code discipline='garden' name='G'/>", None).is_err(), "no code it can be");
}

/// Ukraine's architectural code (DBN): every section is filled, the typed ones pass their own check, and every rule says
/// where its number is from. `checked` is empty until a person has read the official text.
#[test]
fn the_ukrainian_code_fills_every_architectural_section_from_its_documents() {
    let c = code("ua-dbn").unwrap();
    assert_eq!(c.region, "Ukraine");
    assert_eq!(c.edition, "2019-2021");
    assert!(c.checked.is_empty(), "not checked against the official text yet");
    let keys: Vec<&str> = c.sections.keys().map(String::as_str).collect();
    assert_eq!(keys, ["accessibility", "doors", "egress", "envelope", "fire", "ramps", "rooms", "stairs"]);
    c.stairs().check().unwrap();
    let ramps: checks::RampRules = serde_json::from_value(Value::Object(c.section("ramps").unwrap().clone())).unwrap();
    ramps.check().unwrap();
    let doors: checks::DoorRules = serde_json::from_value(Value::Object(c.section("doors").unwrap().clone())).unwrap();
    doors.check().unwrap();
    let rooms: checks::RoomRules = serde_json::from_value(Value::Object(c.section("rooms").unwrap().clone())).unwrap();
    rooms.check().unwrap();
    // Every rule of a typed section has a source, its own or its section's.
    for key in ["stairs", "ramps", "doors"] {
        for rule in c.section(key).unwrap().keys() {
            assert!(c.source(key, rule).is_some(), "{key}.{rule} names no source");
        }
    }
    for rule in ORDER {
        assert!(c.source("stairs", rule).is_some(), "{rule}");
    }
    assert!(c.source("rooms", "kinds").is_some(), "the kinds of room say where their numbers are from");
    assert!(rooms.kinds.len() >= 8);
    assert!(rooms.kinds.iter().any(|k| k.names.iter().any(|n| n == "спальня")));
    assert!(!c.documents.is_empty(), "the documents are listed");
    assert_eq!(c.documents.get("dbn-15").map(|d| d.title.as_str()), Some("DBN V.2.2-15:2019 Zhytlovi budynky. Osnovni polozhennia"));
}

/// §3.5: the file names DBN and DSTU in Latin letters; only the names of rooms are the project's Ukrainian words.
#[test]
fn the_ukrainian_code_names_its_standards_in_latin_letters() {
    let text = include_str!("../../data/codes/architectural/ua-dbn.json");
    let mut c: BuildingCode = serde_json::from_str(text).unwrap();
    // The names of rooms are the project's words, and are Ukrainian; every other text names DBN and DSTU in Latin.
    let rooms: checks::RoomRules = serde_json::from_value(Value::Object(c.section("rooms").unwrap().clone())).unwrap();
    assert!(rooms.kinds.iter().any(|k| k.names.iter().any(|n| n == "спальня")), "the rooms are Ukrainian");
    let kinds = c.sections.get_mut("rooms").and_then(|v| v.get_mut("kinds")).and_then(Value::as_array_mut).unwrap();
    for k in kinds {
        k["names"] = Value::Array(Vec::new());
    }
    let rest = serde_json::to_string(&c).unwrap();
    let cyrillic = rest
        .chars()
        .find(|c| ('\u{0400}'..='\u{052F}').contains(c) || ('\u{2DE0}'..='\u{2DFF}').contains(c) || ('\u{A640}'..='\u{A69F}').contains(c));
    assert!(cyrillic.is_none(), "ua-dbn.json names a standard in Cyrillic: {cyrillic:?}");
}

#[test]
fn every_column_of_every_utility_s_entrance_tables_has_its_kind_and_every_cell_fits_it() {
    // What the window takes a cell typed in as, against every value OpenArchiStudio's codes hold there.
    let def = section_def(Discipline::Electrical, "entrance").unwrap();
    let mut cells = 0;
    let mut by_code = std::collections::BTreeMap::new();
    fn walk(at: &mut Vec<String>, v: &Value, out: &mut Vec<(Vec<String>, Value)>) {
        match v {
            Value::Object(o) => {
                for (k, x) in o {
                    at.push(k.clone());
                    walk(at, x, out);
                    at.pop();
                }
            }
            other => out.push((at.clone(), other.clone())),
        }
    }
    for code in of(Discipline::Electrical) {
        let Some(e) = code.sections.get("entrance") else { continue };
        for table in e["tables"].as_array().into_iter().flatten() {
            for row in table["rows"].as_array().into_iter().flatten() {
                let mut out = Vec::new();
                walk(&mut Vec::new(), row, &mut out);
                for (col, v) in out {
                    let mut at: Vec<String> = ["tables", "[]", "rows", "[]"].map(String::from).to_vec();
                    at.extend(col.iter().cloned());
                    let kind = (def.columns)(&at);
                    // The kind `entrance::Row` gives each field, written out here, not asked of the registry.
                    let want = match col.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
                        ["name"] | ["measurement"] => ColumnKind::Text,
                        ["phases"] | ["demand_kva" | "installed_kw", "over" | "up_to"] => ColumnKind::Number,
                        ["breaker_a"] => ColumnKind::Numbers,
                        ["columns", ..] => ColumnKind::Printed,
                        other => panic!("{} {other:?}: a field `entrance::Row` doesn't have", code.code),
                    };
                    assert_eq!(kind, Some(want), "{} {}", code.code, col.join("."));
                    *by_code.entry(code.code.clone()).or_insert(0) += 1;
                    let fits = match kind {
                        Some(ColumnKind::Number) => v.is_number(),
                        Some(ColumnKind::Numbers) => v.as_array().is_some_and(|a| a.iter().all(Value::is_number)),
                        Some(ColumnKind::Text) => v.is_string(),
                        Some(ColumnKind::Printed) => !v.is_object(),
                        None => false,
                    };
                    assert!(fits, "{} {}: {v} is no {kind:?}", code.code, col.join("."));
                    cells += 1;
                }
            }
        }
    }
    assert!(cells > 500, "cells asked ({cells})");
    // Every utility OpenArchiStudio has an entrance for is asked.
    let with_entrance = of(Discipline::Electrical).filter(|c| c.sections.get("entrance").is_some_and(|e| e["tables"].is_array())).count();
    assert_eq!(by_code.len(), with_entrance, "{by_code:?}");
}

#[test]
fn every_column_of_every_building_demand_method_s_tables_has_its_kind_and_every_cell_fits_it() {
    // The kinds `building_demand::Method` gives its tables' fields, written out here, against every value OpenArchiStudio holds.
    let def = section_def(Discipline::Electrical, "building_demand").unwrap();
    let want = |at: &[&str]| -> Option<ColumnKind> {
        match at {
            ["diversity", "errata", "[]", "why"]
            | ["dwelling", "grades", "[]", "name" | "source"]
            | ["common", "[]", "class" | "source"]
            | ["premises", "[]", "use" | "source"]
            | ["entrance", "rows", "[]", "columns", _] => Some(ColumnKind::Text),
            ["diversity", "errata", "[]", _]
            | ["dwelling", "grades", "[]", _]
            | ["common", "[]", "power_factor"]
            | ["common", "[]", "bands", "[]", _]
            | ["premises", "[]", _]
            | ["entrance", "rows", "[]", _] => Some(ColumnKind::Number),
            _ => None,
        }
    };
    // Every leaf of every list of objects, by its keys from the section down.
    fn walk(at: &mut Vec<String>, v: &Value, in_table: bool, out: &mut Vec<(Vec<String>, Value)>) {
        match v {
            Value::Object(o) => {
                for (k, x) in o {
                    at.push(k.clone());
                    walk(at, x, in_table, out);
                    at.pop();
                }
            }
            Value::Array(a) if a.iter().all(Value::is_object) && !a.is_empty() => {
                at.push("[]".into());
                for x in a {
                    walk(at, x, true, out);
                }
                at.pop();
            }
            other if in_table => out.push((at.clone(), other.clone())),
            _ => {}
        }
    }
    let (mut cells, mut methods) = (0, 0);
    for code in of(Discipline::Electrical) {
        let Some(m) = code.sections.get("building_demand") else { continue };
        methods += 1;
        let mut out = Vec::new();
        walk(&mut Vec::new(), m, false, &mut out);
        for (at, v) in out {
            let keys: Vec<&str> = at.iter().map(String::as_str).collect();
            let kind = (def.columns)(&at);
            assert_eq!(kind, want(&keys), "{} {}", code.code, at.join("."));
            let fits = match kind {
                Some(ColumnKind::Number) => v.is_number() || v.is_null(),
                Some(ColumnKind::Text) => v.is_string() || v.is_null(),
                _ => true,
            };
            assert!(fits, "{} {}: {v} is no {kind:?}", code.code, at.join("."));
            cells += usize::from(kind.is_some());
        }
    }
    assert!(methods >= 5 && cells > 100, "methods {methods}, cells {cells}");
}

#[test]
fn every_column_of_every_unit_demand_method_s_tables_has_its_kind_and_every_cell_fits_it() {
    // The kinds `demand::Method`'s tables give their fields, written out here, against every value OpenArchiStudio holds.
    let def = section_def(Discipline::Electrical, "unit_demand").unwrap();
    let texts = ["name", "measurement", "junction_box", "system", "kind", "use", "network", "annex", "beyond"];
    let want = |at: &[&str]| -> Option<ColumnKind> {
        let leaf = *at.last()?;
        match at {
            ["method", "annexes", "by_current", "rows", "[]", "names"] => None,
            ["method", "annexes", "by_current", "rows", "[]", "phases"] => Some(ColumnKind::Numbers),
            ["method", "terms", "special", "[]", "factors", "beyond"] => Some(ColumnKind::Number),
            _ if texts.contains(&leaf) => Some(ColumnKind::Text),
            ["method", ..] => Some(ColumnKind::Number),
            _ => None,
        }
    };
    fn walk(at: &mut Vec<String>, v: &Value, in_table: bool, out: &mut Vec<(Vec<String>, Value)>) {
        match v {
            Value::Object(o) => {
                for (k, x) in o {
                    at.push(k.clone());
                    walk(at, x, in_table, out);
                    at.pop();
                }
            }
            Value::Array(a) if a.iter().all(Value::is_object) && !a.is_empty() => {
                at.push("[]".into());
                for x in a {
                    walk(at, x, true, out);
                }
                at.pop();
            }
            other if in_table => out.push((at.clone(), other.clone())),
            _ => {}
        }
    }
    let (mut cells, mut methods) = (0, 0);
    for code in of(Discipline::Electrical) {
        let Some(m) = code.sections.get("unit_demand") else { continue };
        methods += 1;
        let mut out = Vec::new();
        walk(&mut Vec::new(), m, false, &mut out);
        for (at, v) in out {
            let keys: Vec<&str> = at.iter().map(String::as_str).collect();
            // A list that isn't numbers (a list of pairs, the by-current rows' names) has no kind: the window reads it as
            // before.
            if v.is_array() && !v.as_array().is_some_and(|a| a.iter().all(Value::is_number)) {
                assert_eq!((def.columns)(&at), None, "{} {}", code.code, at.join("."));
                continue;
            }
            let kind = (def.columns)(&at);
            assert_eq!(kind, want(&keys), "{} {}", code.code, at.join("."));
            let fits = match kind {
                Some(ColumnKind::Number) => v.is_number() || v.is_null(),
                Some(ColumnKind::Numbers) => v.as_array().is_some_and(|a| a.iter().all(Value::is_number)),
                Some(ColumnKind::Text) => v.is_string() || v.is_null(),
                _ => true,
            };
            assert!(fits, "{} {}: {v} is no {kind:?}", code.code, at.join("."));
            cells += usize::from(kind.is_some());
        }
    }
    assert!(methods >= 3 && cells > 300, "methods {methods}, cells {cells}");
}

#[test]
fn the_other_sections_say_of_every_field_of_their_tables_the_kind_its_values_have() {
    // Every field of every row and card of these sections, in every library code, has the kind its values have there: a
    // text a text, a number a number, a list of numbers a list; a truth or a list of texts has none (the window reads it as
    // before).
    fn walk(at: &mut Vec<String>, v: &Value, in_rows: bool, out: &mut Vec<(Vec<String>, Value)>) {
        match v {
            Value::Object(o) => {
                for (k, x) in o {
                    at.push(k.clone());
                    walk(at, x, in_rows, out);
                    at.pop();
                }
            }
            Value::Array(a) if !a.is_empty() && a.iter().all(Value::is_object) => {
                at.push("[]".into());
                for x in a {
                    walk(at, x, true, out);
                }
                at.pop();
            }
            other if in_rows => out.push((at.clone(), other.clone())),
            _ => {}
        }
    }
    let mut asked = std::collections::BTreeMap::new();
    let sections = [
        (Discipline::Electrical, "rcd"),
        (Discipline::Electrical, "bath_volumes"),
        (Discipline::Electrical, "load_points"),
        (Discipline::Electrical, "circuits"),
        (Discipline::Electrical, "conduit_fill"),
        (Discipline::Electrical, "surge"),
        (Discipline::Electrical, "wire_types"),
        (Discipline::Plumbing, "drainage"),
        (Discipline::Plumbing, "fixtures"),
        (Discipline::Plumbing, "hydrants"),
        (Discipline::Plumbing, "storm"),
    ];
    for (d, key) in sections {
        let def = section_def(d, key).unwrap();
        for code in of(d) {
            let Some(section) = code.sections.get(key) else { continue };
            // A wire type is its own card, by its name: its fields are a row's.
            let mut out = Vec::new();
            if key == "wire_types" {
                for (name, w) in section.as_object().into_iter().flatten() {
                    walk(&mut vec![name.clone()], w, true, &mut out);
                }
            } else {
                walk(&mut Vec::new(), section, false, &mut out);
            }
            for (at, v) in out {
                let want = match &v {
                    Value::String(_) => Some(ColumnKind::Text),
                    Value::Number(_) => Some(ColumnKind::Number),
                    Value::Array(a) if !a.is_empty() && a.iter().all(Value::is_number) => Some(ColumnKind::Numbers),
                    Value::Null => continue,
                    _ => None,
                };
                // A list of pairs (a conduit object's sizes) is shown by place: it has no kind.
                if v.as_array().is_some_and(|a| a.iter().any(Value::is_array)) {
                    assert_eq!((def.columns)(&at), None, "{} {key} {}", code.code, at.join("."));
                    continue;
                }
                assert_eq!((def.columns)(&at), want, "{} {key} {}", code.code, at.join("."));
                *asked.entry(key).or_insert(0) += 1;
            }
        }
    }
    assert_eq!(asked.len(), sections.len(), "{asked:?}");
    // Fields the library leaves empty everywhere, so its values can't say their kind: written out here.
    let path = |p: &[&str]| p.iter().map(|k| k.to_string()).collect::<Vec<_>>();
    for (d, key, at, want) in [
        (Discipline::Plumbing, "fixtures", path(&["fixtures", "[]", "hot_flow"]), ColumnKind::Number),
        (Discipline::Electrical, "bath_volumes", path(&["volumes", "[]", "selv_max_v"]), ColumnKind::Number),
        (Discipline::Electrical, "rcd", path(&["rules", "[]", "lights_from_mm"]), ColumnKind::Number),
    ] {
        assert_eq!((section_def(d, key).unwrap().columns)(&at), Some(want), "{key} {}", at.join("."));
    }
}
