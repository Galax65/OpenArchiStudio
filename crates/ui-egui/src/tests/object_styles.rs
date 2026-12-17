//! An object carries the line styles and filled region types it is drawn in (`object/styles.rs`): Properties picks a line's
//! style and a fill's type among the object's own and the project's, and the object keeps a copy of the project's it uses
//! when it is loaded, so it brings them into another project.
use super::object_views::{click_object, editor};
use super::*;
use egui_kittest::kittest::NodeT;
use openarchistudio_core::object::Category;

#[test]
fn a_line_picks_a_project_style_and_the_object_keeps_it_when_loaded() {
    let mut h = app("line_style {\"name\": \"Blue Lines\", \"pen\": 2, \"color\": [0, 0, 255], \"pattern\": \"Dash\"}");
    h.set_size(vec2(1600., 1000.));
    h.state_mut().new_object(Category::Annotation);
    h.run();
    press(&mut h, "Annotate");
    h.get_all_by_label("Line").find(|n| n.accesskit_node().role() == Role::Button).unwrap().click();
    h.run();
    click_object(&mut h, [0.0, 0.0, 0.0]);
    click_object(&mut h, [40.0, 0.0, 0.0]);
    key(&mut h, egui::Key::Enter);
    h.state_mut().active_object_mut().unwrap().select_symbol(0);
    h.run();
    // Line Style is a drop-down of the styles there are.
    h.get_by_label("Symbol Line Style 1").click();
    h.run();
    press_near(&mut h, "Blue Lines", "Symbol Line Style 1");
    assert_eq!(editor(&h).draft_object().unwrap().symbols[0].style.as_deref(), Some("Blue Lines"));
    press(&mut h, "Load into Project");
    let m = &h.state().session.model;
    let (_, f) = m.objects.iter().find(|(_, f)| f.is_annotation()).expect("loaded");
    assert_eq!(f.line_styles.get("Blue Lines").map(|s| s.color), Some([0, 0, 255]), "it carries the style it is drawn in");
    assert!(f.line_patterns.contains_key("Dash"), "and the pattern that is drawn in");
}
