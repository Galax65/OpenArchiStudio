//! The keys held while selecting: Archicad's with its set of shortcuts, Ctrl adds and Shift takes away with the empty one.
use super::*;
use crate::shortcuts::{Profile, Shortcuts};

const TWO: &str = r#"wall {"points": [[0,0],[5000,0]]}
wall {"points": [[0,3000],[5000,3000]]}"#;
const A: P2 = P2(2500.0, 0.0);
const B: P2 = P2(2500.0, 3000.0);

fn walls(h: &Harness<BimApp>) -> [Id; 2] {
    let w = ids(h, "wall");
    [w[0], w[1]]
}

fn empty_set(h: &mut Harness<BimApp>) {
    h.state_mut().shortcuts = Shortcuts::defaults(Profile::Empty);
}

#[test]
fn shift_adds_what_is_not_selected_and_takes_away_what_is() {
    let mut h = app(TWO);
    let [a, b] = walls(&h);
    click(&mut h, A);
    click_with(&mut h, B, Modifiers::SHIFT);
    assert_eq!(h.state().selection, [a, b]);
    click_with(&mut h, A, Modifiers::SHIFT);
    assert_eq!(h.state().selection, [b]);
    // Ctrl goes on adding.
    click_with(&mut h, A, Modifiers::COMMAND);
    assert_eq!(h.state().selection, [b, a]);
    // A shortcut changed makes the set Custom: Shift stays as it was.
    h.state_mut().shortcuts.profile = Profile::Custom;
    click_with(&mut h, A, Modifiers::SHIFT);
    click_with(&mut h, A, Modifiers::SHIFT);
    assert_eq!(h.state().selection, [b, a]);
}

#[test]
fn a_box_with_shift_adds_or_takes_away() {
    let mut h = app(TWO);
    let [a, b] = walls(&h);
    let boxed = |h: &mut Harness<BimApp>| {
        click_with(h, P2(-500.0, -500.0), Modifiers::SHIFT);
        click_with(h, P2(5500.0, 3500.0), Modifiers::SHIFT);
    };
    click(&mut h, A);
    boxed(&mut h);
    assert_eq!(h.state().selection, [a, b], "one of the two was selected: the other joins it");
    boxed(&mut h);
    assert!(h.state().selection.is_empty(), "all selected: all taken away");
}

#[test]
fn the_empty_set_keeps_shift_for_taking_away() {
    let mut h = app(TWO);
    empty_set(&mut h);
    let [a, b] = walls(&h);
    click(&mut h, A);
    click_with(&mut h, B, Modifiers::SHIFT);
    assert_eq!(h.state().selection, [a]);
    click_with(&mut h, B, Modifiers::COMMAND);
    click_with(&mut h, A, Modifiers::SHIFT);
    assert_eq!(h.state().selection, [b]);
}

#[test]
fn shift_click_selects_with_a_tool_in_hand_until_its_first_point() {
    let mut h = app(TWO);
    let [a, b] = walls(&h);
    tool(&mut h, "Wall");
    click_with(&mut h, P2(1000.0, 1500.0), Modifiers::SHIFT);
    assert_eq!(h.state().tool, Tool::Wall(Vec::new()), "a missed selection must not start a wall");
    click_with(&mut h, A, Modifiers::SHIFT);
    click_with(&mut h, B, Modifiers::SHIFT);
    assert_eq!(h.state().selection, [a, b]);
    assert_eq!(h.state().tool, Tool::Wall(Vec::new()), "the tool stays in hand, with no point down");
    // From the first point on, Shift is the drawing's.
    click(&mut h, P2(1000.0, 1500.0));
    let selection = h.state().selection.clone();
    click_with(&mut h, B, Modifiers::SHIFT);
    assert_eq!(h.state().selection, selection);
    assert_eq!(ids(&h, "wall").len(), 3);
    // With the empty set the same click is the wall's first point.
    let mut h = app(TWO);
    empty_set(&mut h);
    tool(&mut h, "Wall");
    click_with(&mut h, A, Modifiers::SHIFT);
    assert!(h.state().selection.is_empty() && h.state().tool != Tool::Wall(Vec::new()));
}

#[test]
fn shift_click_selects_before_the_first_line_of_a_new_outline() {
    for name in ["Floor", "Ceiling", "Roof"] {
        let mut h = app(TWO);
        let [a, b] = walls(&h);
        press(&mut h, name);
        h.run();
        assert!(h.state().sketch.is_some(), "{name} begins its outline at once");
        click_with(&mut h, A, Modifiers::SHIFT);
        click_with(&mut h, B, Modifiers::SHIFT);
        assert_eq!(h.state().selection, [a, b], "{name}");
        assert_eq!(h.state().tool, Tool::SketchLine(Vec::new()), "{name} stays in hand, with no point down");
        // From its first point on, Shift is the outline's.
        click(&mut h, P2(1000.0, 1500.0));
        let selection = h.state().selection.clone();
        click_with(&mut h, P2(4000.0, 1500.0), Modifiers::SHIFT);
        assert_eq!(h.state().selection, selection, "{name}");
        assert_eq!(h.state().sketch.as_ref().map(|s| s.lines.len()), Some(1), "{name}");
    }
}

#[test]
fn shift_click_selects_before_a_dimension_or_a_ruler_begins() {
    for tool in [Tool::Measure(None), Tool::Dimension(DimMode::Aligned, Vec::new()), Tool::Spot] {
        let mut h = app(TWO);
        let [a, _] = walls(&h);
        h.state_mut().tool = tool.clone();
        h.run();
        click_with(&mut h, A, Modifiers::SHIFT);
        assert_eq!(h.state().selection, [a]);
        assert_eq!(h.state().tool, tool);
    }
}

#[test]
fn an_imported_project_opens_on_the_storey_it_names() {
    let mut h = app(TWO);
    let upper = h.state().session.model.levels()[1].0;
    let path = std::path::Path::new("House.pln");
    h.state_mut().opened(path, &json!({"format": "PLN", "elements": {}, "start": upper}));
    assert_eq!(h.state().sheet, Sheet::Plan(upper));
    // A level that isn't there leaves the lowest plan.
    h.state_mut().opened(path, &json!({"format": "PLN", "elements": {}, "start": 7}));
    assert_eq!(h.state().sheet, Sheet::Plan(h.state().session.model.levels()[0].0));
}

#[test]
fn shift_selects_in_3d_too() {
    let mut h = app(TWO);
    let [a, b] = walls(&h);
    press(&mut h, "Default 3D View");
    h.run();
    let click3 = |h: &mut Harness<BimApp>, y: f64| {
        let pos = h.state().screen3([2500.0, y, 2900.0]);
        h.hover_at(pos);
        h.run();
        for pressed in [true, false] {
            h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::SHIFT });
        }
        h.run();
    };
    click3(&mut h, 0.0);
    click3(&mut h, 3000.0);
    assert_eq!(h.state().selection, [a, b]);
    click3(&mut h, 0.0);
    assert_eq!(h.state().selection, [b]);
}

#[test]
fn space_temporarily_selects_by_surface_without_flipping_the_selection() {
    // So thick that its middle is far from its edges and its ends.
    let thick = r#"type {"category": "wall", "name": "Thick", "thickness": 3000}
wall {"points": [[0,2000],[6000,2000]], "type": "Thick"}"#;
    let mut h = app(thick);
    h.state_mut().ac.nodes_only = true;
    let inside = P2(3000.0, 2000.0);
    let space = |h: &mut Harness<BimApp>, pressed: bool| {
        h.event(Event::Key { key: Key::Space, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
        h.run();
    };
    click(&mut h, inside);
    key(&mut h, Key::Escape);
    assert!(h.state().selection.is_empty(), "its inside takes no click");
    space(&mut h, true);
    click(&mut h, inside);
    space(&mut h, false);
    assert_eq!(h.state().selection, ids(&h, "wall"));
    let before = h.state().session.model.clone();
    space(&mut h, true);
    click(&mut h, inside);
    space(&mut h, false);
    assert_eq!(h.state().selection, ids(&h, "wall"));
    assert!(std::sync::Arc::ptr_eq(&before, &h.state().session.model));
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Space);
    h.run();
    assert!(!std::sync::Arc::ptr_eq(&before, &h.state().session.model));
    // Not with the empty set.
    let mut h = app(thick);
    empty_set(&mut h);
    h.state_mut().ac.nodes_only = true;
    space(&mut h, true);
    click(&mut h, inside);
    space(&mut h, false);
    assert!(h.state().selection.is_empty());
}
