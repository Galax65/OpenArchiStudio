//! Opening surrounds in the window: Properties gives a window one of its own and its type's, and makes and edits them.

use super::*;
use openarchistudio_core::surround::Turned;

const WINDOW: &str = "wall {\"points\": [[0,0],[6000,0]]}\nwindow {\"at\": [3000,0]}";

fn one(h: &Harness<BimApp>, name: &str) -> openarchistudio_core::surround::Surround {
    h.state().session.model.types.opening_surround.get(name).cloned().unwrap_or_else(|| panic!("no surround `{name}`"))
}

fn picked(commands: &str) -> (Harness<'static, BimApp>, u64) {
    let mut h = app(&format!("{WINDOW}\n{commands}"));
    let id = ids(&h, "window")[0];
    h.state_mut().selection = vec![id];
    h.run();
    (h, id)
}

#[test]
fn a_new_surround_is_made_from_a_window_and_given_to_it() {
    let (mut h, id) = picked("");
    press(&mut h, "New Opening Surround");
    press(&mut h, "OK");
    assert_eq!(field(&h, id, "surround"), json!("Opening Surround 1"), "{}", h.state().status.text);
    let turned = Turned { layers: 1, ..Default::default() };
    assert_eq!(one(&h, "Opening Surround 1").outside, turned);
    press(&mut h, "Edit Opening Surround");
    let all: Vec<_> = h.get_all_by_role_and_label(Role::CheckBox, "Lintel").collect();
    all.last().expect("the lintel's box").click_accesskit();
    drop(all);
    h.run();
    for (label, text) in [("Height", "200"), ("Bearing Each Side", "250")] {
        let all: Vec<_> = h.get_all_by_role_and_label(Role::TextInput, label).collect();
        let field = all.last().expect("the field");
        field.focus();
        field.type_text(text);
        drop(all);
        h.run();
    }
    let all: Vec<_> = h.get_all_by_role_and_label(Role::CheckBox, "Outer Sill").collect();
    all.last().expect("the sill's box").click_accesskit();
    drop(all);
    h.run();
    for (label, text) in [("Thickness", "30"), ("Past the Wall Face", "40"), ("Slope, %", "2.5"), ("Widen Each Side", "60")] {
        let all: Vec<_> = h.get_all_by_role_and_label(Role::TextInput, label).collect();
        let field = all.last().expect("the field");
        field.focus();
        field.type_text(text);
        drop(all);
        h.run();
    }
    press(&mut h, "OK");
    let made = one(&h, "Opening Surround 1");
    let sill = made.outer_sill.unwrap_or_else(|| panic!("no sill: {}", h.state().status.text));
    assert_eq!((sill.thickness, sill.overhang, sill.sides, sill.slope), (30.0, 40.0, 0.0, 2.5));
    let reveal = made.inner_reveal.expect("a reveal");
    assert_eq!((reveal.widen, reveal.shape), (60.0, openarchistudio_core::surround::RevealShape::Splayed));
    assert!(made.head && !made.fixed_hole && made.inner_sill.is_none());
    let lintel = one(&h, "Opening Surround 1").lintel.expect("a lintel");
    assert_eq!((lintel.height, lintel.bearing, lintel.depth), (200.0, 250.0, None), "{}", h.state().status.text);
}

#[test]
fn a_window_has_its_type_s_surround_its_own_or_none() {
    let (mut h, id) = picked("type {\"category\": \"opening surround\", \"name\": \"Coat\", \"outside\": {\"layers\": 1}}");
    choose(&mut h, "Opening Surround of Type", "Coat");
    let name = |h: &Harness<BimApp>| {
        let m = &h.state().session.model;
        openarchistudio_core::surround::name_of(m, m.elements.get(id).unwrap()).map(str::to_owned)
    };
    assert_eq!(name(&h).as_deref(), Some("Coat"), "{}", h.state().status.text);
    assert_eq!(field(&h, id, "surround"), Value::Null);
    choose(&mut h, "Opening Surround", "None");
    assert_eq!((name(&h), field(&h, id, "surround")), (None, json!("")));
    choose(&mut h, "Opening Surround", "By Type");
    assert_eq!(name(&h).as_deref(), Some("Coat"));
}
