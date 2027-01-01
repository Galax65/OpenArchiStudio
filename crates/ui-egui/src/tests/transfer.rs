//! The eyedropper (Alt+click) and the syringe (Ctrl+Alt+click), Archicad's Parameter Transfer.
use super::*;
use crate::shortcuts::{Profile, Shortcuts};

const WALLS: &str = r#"wall {"points": [[0,0],[5000,0]], "type": "Exterior - 300mm", "height": 2400, "location": "exterior-finish"}
wall {"points": [[0,3000],[5000,3000]]}
window {"at": [1000, 3000], "sill": 1200}"#;
const A: P2 = P2(2500.0, 0.0);
const B: P2 = P2(3500.0, 3000.0);
const PICK: Modifiers = Modifiers::ALT;

fn inject() -> Modifiers {
    Modifiers::ALT | Modifiers::COMMAND
}

fn walls(h: &Harness<BimApp>) -> Vec<Id> {
    ids(h, "wall")
}

fn wall(h: &Harness<BimApp>, id: Id) -> openarchistudio_core::model::Wall {
    h.state().session.model.wall(id).unwrap().clone()
}

fn like(h: &Harness<BimApp>, a: Id, b: Id) -> bool {
    let (a, b) = (wall(h, a), wall(h, b));
    (a.type_name, a.height, a.top_level, a.location) == (b.type_name, b.height, b.top_level, b.location)
}

#[test]
fn alt_click_sets_what_the_next_wall_is_drawn_with() {
    let mut h = app(WALLS);
    let had = walls(&h);
    click(&mut h, B);
    click_with(&mut h, A, PICK);
    assert_eq!(h.state().tool, Tool::Wall(Vec::new()), "the tool of what was clicked");
    assert!(!h.state().status.error, "{}", h.state().status.text);
    click(&mut h, P2(500.0, 1000.0));
    click(&mut h, P2(4500.0, 1000.0));
    let new = walls(&h).into_iter().find(|id| !had.contains(id));
    let new = new.unwrap_or_else(|| panic!("no wall drawn: {}", h.state().status.text));
    assert!(like(&h, had[0], new), "{:?}", wall(&h, new));
    // With the Wall tool in hand, before its first point: the other wall's, and no point is put down.
    key(&mut h, Key::Escape);
    tool(&mut h, "Wall");
    click_with(&mut h, B, PICK);
    assert_eq!(h.state().tool, Tool::Wall(Vec::new()));
    click(&mut h, P2(500.0, 2000.0));
    click(&mut h, P2(4500.0, 2000.0));
    let last = walls(&h).into_iter().find(|id| !had.contains(id) && *id != new).unwrap();
    assert!(like(&h, had[1], last), "{:?}", wall(&h, last));
}

/// Alt+click on an element takes up the tool that makes its kind, whatever was in hand; on nothing it changes none.
#[test]
fn alt_click_takes_up_the_tool_of_what_it_is_on() {
    let mut h = app(&format!(
        "{WALLS}\n{}",
        r#"floor {"boundary": [[0,-4000],[5000,-4000],[5000,-1500],[0,-1500]]}
column {"at": [7000, 1000]}
text {"view": "Level 1", "at": [7000, 3000], "text": "Note"}"#
    ));
    for (category, wanted) in [("window", Tool::Window), ("column", Tool::Column), ("text", Tool::Text), ("wall", Tool::Wall(Vec::new()))] {
        let id = ids(&h, category)[0];
        h.state_mut().pick_up_parameters(Some(id), true);
        assert_eq!(h.state().tool, wanted, "{category}: {}", h.state().status.text);
    }
    h.run();
    click_with(&mut h, P2(2500.0, 1500.0), PICK);
    assert_eq!(h.state().tool, Tool::Wall(Vec::new()), "nothing there: the tool stays");
}

/// The Floor tool begins its contour at once: with no line down the eyedropper and the syringe still work over it.
#[test]
fn over_a_contour_with_no_line_both_keys_still_work() {
    let mut h = app(&format!(
        "{WALLS}\n{}",
        r#"floor {"boundary": [[0,-4000],[2000,-4000],[2000,-1500],[0,-1500]], "offset": 150}
floor {"boundary": [[3000,-4000],[5000,-4000],[5000,-1500],[3000,-1500]]}"#
    ));
    let [a, b] = ids(&h, "floor")[..] else { panic!() };
    let offset = |h: &Harness<BimApp>, id: Id| match h.state().session.model.elements.get(id) {
        Some(Element::Floor(f)) => f.offset,
        _ => panic!(),
    };
    click_with(&mut h, P2(0.0, -3000.0), PICK);
    assert!(h.state().sketch.is_some(), "the Floor tool's contour: {}", h.state().status.text);
    click_with(&mut h, P2(5000.0, -3000.0), inject());
    assert_eq!((offset(&h, a), offset(&h, b)), (150.0, 150.0), "{}", h.state().status.text);
    assert!(h.state().sketch.as_ref().is_some_and(|s| s.lines.is_empty()), "no line was put down");
    // Ctrl+Z takes back what was given, once: what came before is not the contour's to undo.
    for _ in 0..2 {
        h.state_mut().unsketch();
        assert_eq!((ids(&h, "floor").len(), offset(&h, b)), (2, 0.0));
    }
    // The eyedropper leaves the empty contour for a wall's tool; once a line is down its keys are the contour's.
    click_with(&mut h, A, PICK);
    assert!(h.state().sketch.is_none());
    assert_eq!(h.state().tool, Tool::Wall(Vec::new()));
    click_with(&mut h, P2(0.0, -3000.0), PICK);
    click(&mut h, P2(6000.0, 500.0));
    click(&mut h, P2(8000.0, 500.0));
    assert!(h.state().transfer_keys(PICK).is_none());
}

#[test]
fn ctrl_alt_click_gives_the_settings_in_one_step() {
    let mut h = app(WALLS);
    let [a, b] = walls(&h)[..] else { panic!() };
    click_with(&mut h, B, inject());
    assert!(h.state().status.error, "nothing is held yet");
    assert!(!like(&h, a, b));
    click_with(&mut h, A, PICK);
    click_with(&mut h, B, inject());
    assert!(like(&h, a, b), "{}", h.state().status.text);
    assert_eq!((wall(&h, b).start, wall(&h, b).end), (P2(0.0, 3000.0), P2(5000.0, 3000.0)));
    assert!(h.state().selection.is_empty());
    h.state_mut().run("undo", serde_json::json!({}));
    assert!(!like(&h, a, b));
    // Over a window: refused, in words, and nothing changes.
    let before = h.state().session.model.clone();
    let w = ids(&h, "window")[0];
    h.state_mut().inject_parameters(&[w]);
    assert!(h.state().status.error);
    assert!(std::sync::Arc::ptr_eq(&before, &h.state().session.model));
    // Over nothing neither begins a selection box.
    for keys in [PICK, inject()] {
        click_with(&mut h, P2(2500.0, 1500.0), keys);
        assert!(h.state().ac.selection_corner.is_none() && h.state().status.error);
    }
}

#[test]
fn a_window_hands_its_object_to_the_next_one_and_its_sill_to_another() {
    let mut h = app(&format!("{WALLS}\nwindow {{\"at\": [1000, 0]}}"));
    let [a, b] = ids(&h, "window")[..] else { panic!() };
    let sill = |h: &Harness<BimApp>, id: Id| match h.state().session.model.elements.get(id) {
        Some(Element::Window(o)) => o.sill,
        _ => panic!(),
    };
    assert_ne!(sill(&h, a), sill(&h, b));
    h.state_mut().pick_up_parameters(Some(a), false);
    let Some(Element::Window(shown)) = h.state().session.model.elements.get(a).cloned() else { panic!() };
    assert_eq!(h.state().opening_pick("window"), (shown.object, Some(shown.type_name)));
    let params = h.state().typed("window", serde_json::json!({}));
    assert_eq!(params["sill"].as_f64(), Some(sill(&h, a)));
    h.state_mut().inject_parameters(&[b]);
    assert_eq!(sill(&h, a), sill(&h, b));
}

#[test]
fn the_keys_work_in_3d_and_the_buttons_on_the_selection() {
    let mut h = app(WALLS);
    let [a, b] = walls(&h)[..] else { panic!() };
    // The toolbar: from the first selected, into all selected.
    click(&mut h, A);
    press(&mut h, "Pick Up Parameters");
    assert_eq!((h.state().tool.clone(), h.state().selection.clone()), (Tool::Modify, vec![a]), "the button takes up no tool");
    assert!(!h.state().status.error, "{}", h.state().status.text);
    click(&mut h, B);
    press(&mut h, "Inject Parameters");
    assert!(like(&h, a, b), "{}", h.state().status.text);
    h.state_mut().run("undo", serde_json::json!({}));
    h.state_mut().ac.transfer = Default::default();
    key(&mut h, Key::Escape);
    press(&mut h, "Default 3D View");
    h.run();
    let click3 = |h: &mut Harness<BimApp>, y: f64, z: f64, modifiers: Modifiers| {
        let pos = h.state().screen3([2500.0, y, z]);
        h.hover_at(pos);
        h.run();
        for pressed in [true, false] {
            h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers });
        }
        h.run();
    };
    click3(&mut h, 0.0, 2300.0, PICK);
    assert_eq!(h.state().tool, Tool::Wall(Vec::new()));
    assert!(!h.state().status.error, "{}", h.state().status.text);
    click3(&mut h, 3000.0, 2900.0, inject());
    assert!(like(&h, a, b), "{}", h.state().status.text);
    assert!(h.state().selection.is_empty());
}

#[test]
fn the_keys_are_free_where_they_had_another_use() {
    // With the empty set of shortcuts, whose keys are BIMCraft's, a click with Alt selects as it did.
    let mut h = app(WALLS);
    let [a, _] = walls(&h)[..] else { panic!() };
    h.state_mut().shortcuts = Shortcuts::defaults(Profile::Empty);
    click_with(&mut h, A, PICK);
    assert_eq!(h.state().selection, [a]);
    // While Find and Select waits for its example, Alt+click is that example's.
    let mut h = app(WALLS);
    h.state_mut().open_find_select();
    h.run();
    assert!(h.state().transfer_keys(PICK | Modifiers::SHIFT).is_none(), "Shift goes on selecting");
    let mut h = app(WALLS);
    h.state_mut().tool = Tool::DetailLine(Vec::new());
    assert!(h.state().transfers_over_tool(PICK));
    h.state_mut().tool = Tool::DetailLine(vec![A]);
    assert!(h.state().transfer_keys(PICK).is_none() && h.state().transfer_keys(inject()).is_none());
}

#[test]
fn toolbar_arms_one_click_and_escape_returns_to_the_previous_tool() {
    let mut h = app(WALLS);
    let [a, b] = walls(&h)[..] else { panic!() };
    press(&mut h, "Pick Up Parameters");
    assert_eq!(h.state().transfer_keys(Modifiers::NONE), Some(crate::transfer::Transfer::PickUp));
    key(&mut h, Key::Escape);
    assert!(h.state().transfer_keys(Modifiers::NONE).is_none());
    press(&mut h, "Pick Up Parameters");
    click(&mut h, A);
    assert_eq!(h.state().tool, Tool::Wall(vec![]));
    assert!(h.state().transfer_keys(Modifiers::NONE).is_none());
    press(&mut h, "Inject Parameters");
    click(&mut h, B);
    assert!(like(&h, a, b), "{}", h.state().status.text);
    assert!(h.state().transfer_keys(Modifiers::NONE).is_none());
}

#[test]
fn transfer_sets_round_trip_as_xml_and_change_only_the_syringe() {
    use crate::transfer::sets::{decode, encode};
    let mut h = app(WALLS);
    let [a, b] = walls(&h)[..] else { panic!() };
    let before = wall(&h, b);
    let sets = serde_json::json!({"Walls & beams":{"omit":["height"],"tools":{"wall":["height","reference"]}}});
    h.state_mut().run("transfer_sets", serde_json::json!({"sets":sets})).unwrap();
    let saved = &h.state().session.model.types.transfer_sets;
    let xml = encode(saved).unwrap();
    assert_eq!(&decode(&xml).unwrap(), saved);
    assert!(decode(&xml.replace("version=\"1\"", "version=\"2\"")).is_err());
    h.state_mut().ac.transfer.set = "Walls & beams".into();
    click_with(&mut h, A, PICK);
    click_with(&mut h, B, inject());
    let partial = wall(&h, b);
    assert_eq!(partial.type_name, wall(&h, a).type_name);
    assert_eq!((partial.height, partial.location), (before.height, before.location));
    h.state_mut().ac.transfer.set = "all".into();
    click_with(&mut h, B, inject());
    assert!(like(&h, a, b), "{}", h.state().status.text);
}

/// The toolbar and the two cursors, before and after, light and dark: `OPENARCHISTUDIO_TRANSFER_DUMP` names the folder.
#[test]
fn pictures_of_the_eyedropper_and_the_syringe() {
    let Some(folder) = std::env::var_os("OPENARCHISTUDIO_TRANSFER_DUMP") else { return };
    let folder = std::path::PathBuf::from(folder);
    for (dark, look) in [(false, "light"), (true, "dark")] {
        let mut h = app(WALLS);
        if dark {
            h.ctx.set_theme(egui::Theme::Dark);
        }
        for (name, at, keys) in [("eyedropper", A, PICK), ("syringe", B, inject())] {
            let pos = h.state().screen(at);
            h.hover_at(pos);
            h.event(Event::ModifiersChanged(keys));
            h.run();
            h.render().unwrap().save(folder.join(format!("{name}-{look}.png"))).unwrap();
            h.event(Event::ModifiersChanged(Modifiers::NONE));
            click_with(&mut h, at, keys);
        }
        h.render().unwrap().save(folder.join(format!("after-{look}.png"))).unwrap();
    }
}
