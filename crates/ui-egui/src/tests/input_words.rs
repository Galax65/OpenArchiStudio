//! An object's inputs by the titles and words their library gives them: in the palette and in Type Properties.
use super::*;

fn press(h: &mut Harness<BimApp>, label: &str) {
    h.query_all_by_label(label).last().unwrap_or_else(|| panic!("no {label}")).click();
    h.run();
}

/// A rail with a type's level of detail, a type's length out of three, and an instance's way it opens.
const RAIL: &str = r#"
object {"name":"Rail","types":{"A":{}},"forms":[{"profile":[[0,0],["Width",0],["Width",500],[0,500]],"to":900}],"parameters":[{"name":"Width","value":600,"input":{"id":"width","labels":{"und":"Breite"},"choices":[600,900.5,1200],"choice_labels":{"und":["Schmal","Normal","Breit"]}}},{"name":"Detail","kind":"integer","value":2,"input":{"id":"detail","labels":{"und":"Darstellung"},"choices":[1,2,3],"choice_labels":{"und":["Grob","Mittel","Fein"]}}},{"name":"Opens","kind":"integer","value":1,"instance":true,"input":{"id":"opens","labels":{"und":"Aufschlag"},"choices":[1,2],"choice_labels":{"und":["Innen","Aussen"]}}},{"name":"Steps","kind":"integer","value":4,"instance":true,"input":{"id":"steps","choices":[4,8]}}]}
component {"object":"Rail","at":[3000,2000]}
"#;

#[test]
fn input_panels_use_the_active_control_caption_and_keep_the_original_edit_key() {
    let rail = RAIL
        .replace(r#""id":"steps""#, r#""id":"steps","hidden":1,"controls":[{"page":3,"order":0,"title":"Settings","group":"Height","caption":"Count","show":"Opens = 1"}]"#)
        .replace(r#""id":"detail""#, r#""id":"detail","controls":[{"page":1,"title":"Settings","caption":"View"}]"#);
    let mut h = app(&rail);
    let id = ids(&h, "component")[0];
    h.state_mut().selection = vec![id];
    h.run();
    assert_eq!(combo_value(&h, "Count"), "4");
    choose(&mut h, "Count", "8");
    choose(&mut h, "Aufschlag", "Aussen");
    assert!(h.query_by_label("Count").is_none());
    assert_eq!(value(&h, id, "Steps"), Some(8.));
    press(&mut h, "Edit Type");
    assert_eq!(combo_value(&h, "View"), "Mittel");
}

#[test]
fn input_access_a_hidden_field_keeps_its_value_when_it_reappears() {
    let rail = RAIL.replace(r#""id":"steps""#, r#""id":"steps","hidden":"Opens = 2""#);
    let mut h = app(&rail);
    let id = ids(&h, "component")[0];
    h.state_mut().selection = vec![id];
    h.run();
    choose(&mut h, "Steps", "8");
    choose(&mut h, "Aufschlag", "Aussen");
    assert!(h.query_by_label("Steps").is_none());
    assert_eq!(value(&h, id, "Steps"), Some(8.));
    choose(&mut h, "Aufschlag", "Innen");
    assert_eq!(combo_value(&h, "Steps"), "8");
}

fn value(h: &Harness<BimApp>, id: Id, name: &str) -> Option<f64> {
    openarchistudio_core::element_json(&h.state().session.model, id)["values"][name].as_f64()
}

#[test]
fn the_palette_and_type_properties_say_a_librarys_words() {
    let mut h = app(RAIL);
    let id = ids(&h, "component")[0];
    h.state_mut().selection = vec![id];
    h.run();
    // The palette has the instance's own, one without words by its values.
    assert_eq!(combo_value(&h, "Aufschlag"), "Innen");
    assert_eq!(combo_value(&h, "Steps"), "4");
    choose(&mut h, "Aufschlag", "Aussen");
    choose(&mut h, "Steps", "8");
    assert_eq!((value(&h, id, "Opens"), value(&h, id, "Steps")), (Some(2.), Some(8.)), "{}", h.state().status.text);
    // Type Properties have the type's.
    press(&mut h, "Edit Type");
    assert_eq!((combo_value(&h, "Darstellung"), combo_value(&h, "Breite")), ("Mittel".into(), "Schmal".into()));
    choose(&mut h, "Darstellung", "Fein");
    choose(&mut h, "Breite", "Normal");
    press(&mut h, "OK");
    assert!(h.state().object_dialog.is_none());
    assert_eq!((value(&h, id, "Detail"), value(&h, id, "Width")), (Some(3.), Some(900.5)), "{}", h.state().status.text);
}
