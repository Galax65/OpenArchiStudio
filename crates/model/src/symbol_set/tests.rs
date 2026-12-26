use super::*;
use crate::object::MAX_LINE_POINTS;
use crate::object::MAX_SYMBOLS;

const EXPECTED_OBJECTS: usize = 54;

fn names(n: Names) -> Vec<String> {
    objects("iec60617", n).into_iter().map(|(name, _)| name).collect()
}

#[test]
fn the_set_has_fifty_four_objects_with_3d_forms_where_modeled() {
    let all = objects("iec60617", Names::English);
    assert_eq!(all.len(), EXPECTED_OBJECTS);
    let modeled = ["Socket (IEC 60617)", "Dishwasher", "Washing machine", "Tumble dryer", "Refrigerator", "Freezer"];
    for (name, f) in &all {
        if modeled.contains(&name.as_str()) {
            assert!(!f.forms.is_empty(), "{name}: has 3D forms");
        } else {
            assert!(f.forms.is_empty(), "{name}: a flat plan symbol");
        }
        assert!(!f.types.is_empty(), "{name}: at least one type");
        assert!(!f.symbols.is_empty() && f.symbols.len() <= MAX_SYMBOLS, "{name}");
        assert!(f.symbols.iter().all(|s| s.line.len() <= MAX_LINE_POINTS), "{name}");
        assert!(f.parameters.iter().any(|p| p.name == "Circuit" && p.instance), "{name}: Circuit instance parameter");
        assert!(f.parameters.iter().any(|p| p.name == "Label Position" && p.instance), "{name}: Label Position parameter");
    }
    assert_eq!(objects("arei", Names::English).len(), EXPECTED_OBJECTS, "arei alias");
    assert!(objects("nothing", Names::English).is_empty());
}

#[test]
fn names_exist_in_each_language_and_are_unique_in_it_and_against_the_starter_objects() {
    use crate::language::Language;
    for n in [Names::English, Names::Dutch, Names::French] {
        let list = names(n);
        let unique: std::collections::BTreeSet<&String> = list.iter().collect();
        assert_eq!(unique.len(), EXPECTED_OBJECTS, "{n:?}");
        assert!(list.iter().all(|x| !x.trim().is_empty()), "{n:?}");
    }
    assert_ne!(names(Names::English), names(Names::Dutch));
    assert_ne!(names(Names::English), names(Names::French));
    // None collides with an object a new project has, so loading never skips one.
    for language in Language::ALL {
        let m = crate::model::Model::new_in("x", language);
        for n in [Names::English, Names::of(language)] {
            for name in names(n) {
                assert!(!m.objects.contains_key(&name), "{language:?}: {name}");
            }
        }
    }
}

#[test]
fn the_categories_follow_the_kind_of_device() {
    let all: std::collections::BTreeMap<String, ObjectDefinition> = objects("iec60617", Names::English).into_iter().collect();
    let cat = |n: &str| all[n].category;
    assert_eq!(cat("Switch (IEC 60617)"), Category::Switch);
    assert_eq!(cat("Push button"), Category::Switch);
    assert_eq!(cat("Socket (IEC 60617)"), Category::Outlet);
    assert_eq!(cat("Data socket"), Category::DataOutlet);
    assert_eq!(cat("Light point"), Category::Lighting);
    assert_eq!(cat("Cooker"), Category::Generic);
    assert_eq!(cat("Circuit breaker, 20 A curve C"), Category::Generic);
}

#[test]
fn appliances_have_a_form_and_a_power_connector_and_switches_a_second_circuit_label() {
    let all: std::collections::BTreeMap<String, ObjectDefinition> = objects("iec60617", Names::English).into_iter().collect();
    for name in ["Dishwasher", "Washing machine", "Tumble dryer", "Refrigerator", "Freezer"] {
        assert!(!all[name].forms.is_empty(), "{name}");
        assert!(!all[name].connectors.is_empty(), "{name}: a power connector");
    }
    // Single-phase, phase to neutral at 230 V, as in Belgium: the whole load on its one pole.
    for name in ["Socket (IEC 60617)", "Dishwasher", "Washing machine", "Tumble dryer", "Refrigerator", "Freezer"] {
        assert!(
            all[name].connectors.iter().any(|c| c.voltage == crate::object::Expr::Number(230.0)
                && c.poles == 1
                && c.system == Some(crate::object::ConnectorSystem::PowerBalanced)),
            "{name}: a 230 V single-pole power-balanced connector"
        );
    }
    let switch = &all["Switch (IEC 60617)"];
    for p in ["Circuit", "Show Circuit", "Circuit 2", "Show Circuit 2", "Label Position"] {
        assert!(switch.parameters.iter().any(|x| x.name == p && x.instance), "{p}");
    }
    assert!(!all["Cooker"].parameters.iter().any(|x| x.name == "Circuit 2"), "only switches have two");
    // Every symbol can be moved off the component's point on the plan, at no distance until asked.
    for (name, f) in &all {
        for p in [crate::object::SYMBOL_OFFSET_X, crate::object::SYMBOL_OFFSET_Y] {
            assert!(
                f.parameters.iter().any(|x| x.name == p
                    && x.instance
                    && x.kind == crate::object::Kind::Length
                    && x.value.as_f64() == Some(0.0)
                    && x.formula.is_none()),
                "{name}: {p}"
            );
        }
    }
}

#[test]
fn a_label_lists_every_circuit_by_number_named_or_numbered() {
    let circuit = |number: u32, name: &str| crate::electrical::Circuit {
        panel: crate::ids::Guid::default(),
        number,
        name: name.into(),
        rating_a: 16.0,
        poles: 1,
        voltage: None,
        classification: String::new(),
        demand_factor: 1.0,
        devices: Vec::new(),
        wires: None,
    };
    assert_eq!(circuit_label([&circuit(4, ""), &circuit(1, "")]), "1, 4");
    assert_eq!(circuit_label([&circuit(12, "Kitchen"), &circuit(3, "")]), "3, Kitchen");
    assert_eq!(circuit_label(std::iter::empty()), "");
    let long = "x".repeat(crate::model::MAX_TEXT);
    assert_eq!(circuit_label([&circuit(1, &long), &circuit(2, &long)]).chars().count(), crate::model::MAX_TEXT, "capped");
}
