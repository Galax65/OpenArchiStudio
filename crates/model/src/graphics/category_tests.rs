use super::COMPONENT;
use super::COMPONENTS;
use super::MODEL;
use super::ViewKind;
use crate::language::Language;
use crate::model::Model;
use serde_json::json;

#[test]
fn model_categories_hold_each_object_category_and_no_component_row() {
    assert!(COMPONENTS.iter().all(|c| MODEL.contains(c)), "every object category is a row");
    assert!(!MODEL.contains(&COMPONENT), "`component` is the name of them all, not a row of its own");
    assert!(super::drawn(COMPONENT) && COMPONENTS.iter().all(|c| super::drawn(c)));
    // The keys are the names an object's category goes by in a file, and every category a component may be of has one.
    for c in crate::object::Category::PLACED.into_iter().chain([crate::object::Category::Casework]) {
        let named = serde_json::to_value(c).unwrap();
        let key = super::component_category(c).unwrap_or_else(|| panic!("{named} has no row"));
        assert_eq!(named, json!(key));
        assert!(COMPONENTS.contains(&key), "{key}");
    }
    // A door's or a window's object is placed in a wall, as a door or a window: it is no component.
    assert!(super::component_category(crate::object::Category::Door).is_none());
    assert!(super::component_category(crate::object::Category::Window).is_none());
    assert_eq!(COMPONENTS.len(), 18);
}

#[test]
fn a_new_project_starts_with_the_electrical_templates_named_in_its_language() {
    for l in Language::ALL {
        let m = Model::new_in("p", l);
        for name in ["Electrical Power", "Electrical Lighting", "Electrical Ceiling"] {
            let t = m.view_templates.get(l.word(name)).unwrap_or_else(|| panic!("{l:?}: no {name}"));
            assert_eq!(t.kind, Some(ViewKind::Plan), "{name}");
            assert_eq!(m.check(), Ok(()));
        }
        assert_eq!(m.view_templates.len(), 3);
    }
}
