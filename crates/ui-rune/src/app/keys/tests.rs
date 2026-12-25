use openarchistudio_core::geom::P2;
use openarchistudio_core::ids::Id;
use openarchistudio_core::shortcuts;
use openarchistudio_core::snap::Kind as Snap;

use super::*;
use crate::library::Source;
use crate::select::How;

fn command(app: &mut App, id: &'static str) -> bool {
    app.run_target(Target::Command(id))
}

fn desktop(app: &mut App, label: &'static str) -> bool {
    app.run_target(Target::Desktop(label))
}

fn first(app: &App, category: &str) -> Id {
    app.session.model.elements.iter().find(|(_, e)| e.category() == category).map(|(id, _)| *id).expect("one in the sample house")
}

#[test]
fn a_command_of_the_palette_puts_its_tool_in_hand_and_modify_puts_it_down() {
    let mut app = App::sample();
    assert!(command(&mut app, "wall"));
    assert_eq!(app.tool, Some("wall"));
    assert!(command(&mut app, "wall"));
    assert_eq!(app.tool, Some("wall"), "run again it stays in hand: a button's press may put it down");
    assert!(desktop(&mut app, "Modify"));
    assert_eq!(app.tool, None);
    command(&mut app, "wall");
    command(&mut app, "door");
    assert_eq!(app.tool, Some("door"), "a second tool takes the first's place");
}

#[test]
fn an_action_of_the_window_acts_through_the_buttons_methods() {
    let mut app = App::sample();
    let fitted = app.camera;
    app.zoom_by(2.0);
    assert_ne!(app.camera, fitted);
    assert!(desktop(&mut app, "Zoom to Fit"));
    assert_eq!(app.camera, fitted);
    assert!(desktop(&mut app, "3D View"));
    assert_eq!(app.view, ViewKind::View3D(None));
    let level = app.level.expect("a level");
    app.set_level(level);
    assert_eq!(app.view, ViewKind::Plan(level));
}

#[test]
fn a_tool_and_an_action_work_whatever_the_view_shown() {
    for name in ["section", "elevation", "sheet", "schedule", "ceiling", "3d"] {
        let mut app = App::sample();
        assert!(app.open_named(name), "{name}");
        let shown = app.view;
        command(&mut app, "beam");
        assert_eq!(app.tool, Some("beam"), "Beam in the {name}");
        desktop(&mut app, "Zoom to Fit");
        assert_eq!(app.view, shown, "Zoom to Fit fits the {name}, it does not leave it");
        desktop(&mut app, "Modify");
        assert_eq!(app.tool, None, "Modify in the {name}");
    }
}

#[test]
fn create_similar_and_select_all_instances_work_on_the_selection() {
    let mut app = App::sample();
    let (wall, door) = (first(&app, "wall"), first(&app, "door"));
    app.select(vec![door]);
    assert!(desktop(&mut app, "Create Similar"));
    assert_eq!(app.tool, Some("door"), "Create Similar picks the tool of the selected element's category");
    app.select(vec![wall]);
    assert!(desktop(&mut app, "Select All Instances"));
    let walls = app.session.model.elements.iter().filter(|(_, e)| e.category() == "wall").count();
    assert!(app.selection.contains(&wall) && app.selection.len() > 1 && app.selection.len() <= walls, "{:?} of {walls}", app.selection);
    app.select(vec![]);
    assert!(!desktop(&mut app, "Create Similar"));
    assert!(app.message.as_deref().is_some_and(|m| m.starts_with("Create Similar")), "{:?}", app.message);
}

#[test]
fn undo_redo_and_delete_are_commands_chords_run() {
    let mut app = App::sample();
    let wall = first(&app, "wall");
    app.select(vec![wall]);
    assert_eq!(shortcuts::chord("Delete"), Some("cmd.delete"));
    assert!(app.run_action("cmd.delete"));
    assert!(app.session.model.elements.get(wall).is_none(), "Delete deletes");
    assert!(app.run_action("cmd.undo"));
    assert!(app.session.model.elements.get(wall).is_some(), "Ctrl+Z gives it back");
    assert!(app.run_action("cmd.redo"));
    assert!(app.session.model.elements.get(wall).is_none());
    assert!(app.run_action("ui.view.3d") && app.view == ViewKind::View3D(None));
    assert!(app.run_action("ui.view.plan") && matches!(app.view, ViewKind::Plan(_)));
    assert!(app.run_action("ui.find") && app.dialogs.any());
    app.close_dialogs();
    assert!(!app.run_action("ui.palette.properties") && app.message.as_deref().is_some_and(|m| m.ends_with("not in this window yet")));
}

#[test]
fn every_action_of_the_window_does_what_it_names_or_says_why_it_cannot() {
    let mut refused: Vec<&str> = Vec::new();
    for &label in keys::ACTIONS {
        let mut app = App::sample();
        let wall = first(&app, "wall");
        app.select(vec![wall]);
        if desktop(&mut app, label) {
            continue;
        }
        let why = app.message.as_deref().unwrap_or_default();
        assert!(!why.is_empty() && !why.ends_with("not in this window yet"), "{label} did nothing: {why:?}");
        refused.push(label);
    }
    // A wall is selected: what needs a stair refuses.
    for label in ["Convert to Sketch", "Separate Storeys"] {
        assert!(refused.contains(&label), "{label} on a wall: {refused:?}");
    }
    assert!(!desktop(&mut App::sample(), "No Such Action"), "a label that is no action's");
}

#[test]
fn a_command_that_has_a_dialog_of_its_own_opens_it_and_not_the_generic_form() {
    for kind in Kind::ALL {
        let Some(id) = kind.command() else { continue };
        let mut app = App::sample();
        assert!(command(&mut app, id), "{id}");
        assert!(app.dialogs.form.is_none(), "{id} is not the command's generic form");
        // One that needs a host selected says so; the rest open on the project as it is, on the page the kind opens.
        let open = app.dialogs.discipline.as_ref().map(|o| (o.dialog.title(), o.dialog.tab()));
        match kind.open(&app.session.model, &[]) {
            Ok(want) => assert_eq!(open, Some((want.title(), want.tab())), "{id} opens {kind:?}"),
            Err(why) => assert_eq!((open.is_none(), app.message.as_deref()), (true, Some(why.as_str())), "{id}"),
        }
    }
    let mut app = App::sample();
    command(&mut app, "rebar_detail");
    assert!(app.message.as_deref().is_some_and(|m| m.contains("Select")), "it asks for a host: {:?}", app.message);
}

#[test]
fn a_chord_or_action_of_a_command_that_has_a_dialog_opens_the_dialog_too() {
    let mut app = App::sample();
    assert!(app.run_action("cmd.building_code"));
    assert!(app.dialogs.discipline.is_some() && app.dialogs.form.is_none());
    app.close_dialogs();
    assert!(app.run_action("cmd.quantities"));
    assert!(app.dialogs.discipline.is_some() && app.dialogs.form.is_none());
}

/// The Wall tool in hand over a corner of the sample house, the pointer 3 px off it: the pointer's place, and the app.
fn over_a_corner() -> (App, (f32, f32)) {
    let mut app = App::sample();
    app.set_tool("wall");
    let view = app.camera.view(app.size.0, app.size.1);
    let (x, y) = view.px(P2(10000.0, 7000.0));
    let at = (x + 3.0, y - 2.0);
    app.hover(at.0, at.1);
    (app, at)
}

fn lands_free(app: &App) -> bool {
    app.landing.as_ref().is_some_and(|l| l.found.kind == Snap::Free)
}

#[test]
fn a_snap_override_is_for_the_next_point_and_ends_by_a_click_escape_its_own_action_or_another_tool() {
    let (mut app, (x, y)) = over_a_corner();
    assert!(!lands_free(&app), "the corner snaps as Manage > Snaps says");
    assert!(desktop(&mut app, "Snaps Off"));
    assert_eq!(app.snapper.once, Some(Once::Off));
    assert!(lands_free(&app), "Snaps Off: the same pointer lands on nothing");
    assert!(app.status().contains("Snaps off (next point)"), "{}", app.status());
    app.release((x, y), (x, y), How::Replace);
    assert_eq!(app.picked.len(), 1, "the click picked its point");
    assert_eq!(app.snapper.once, None, "and spent the override");
    assert!(!lands_free(&app), "the next point snaps again");
    assert!(!app.status().contains("next point"));

    desktop(&mut app, "Snap to Endpoints");
    assert_eq!(app.snapper.once, Some(Once::Only(Snap::Endpoint)));
    assert!(app.status().contains("Snap: Endpoint (next point)"), "{}", app.status());
    assert!(app.escape(), "Escape goes first for the override");
    assert_eq!((app.snapper.once, app.picked.len()), (None, 1), "it leaves the point picked");
    assert!(app.escape() && app.picked.is_empty(), "the next Escape gives the point up");

    desktop(&mut app, "Snap to Midpoints");
    desktop(&mut app, "Turn Snap Override Off");
    assert_eq!(app.snapper.once, None, "taken away");
    desktop(&mut app, "Snap to Midpoints");
    app.set_tool("door");
    assert_eq!(app.snapper.once, None, "a tool put in hand ends it");
    desktop(&mut app, "Snap to Nearest");
    assert_eq!(app.snapper.once, Some(Once::Only(Snap::Nearest)));
    desktop(&mut app, "Modify");
    assert_eq!(app.snapper.once, None, "Modify ends it");
}

#[test]
fn every_snap_override_among_the_actions_is_set_by_its_label() {
    let mut found = 0;
    for &label in keys::ACTIONS {
        let Some(once) = Once::of_label(label) else { continue };
        let mut app = App::sample();
        assert!(desktop(&mut app, label), "{label}");
        assert_eq!(app.snapper.once, Some(once), "{label}");
        found += 1;
    }
    assert_eq!(found, 9, "eight snaps alone, and none");
}

#[test]
fn alignment_guides_and_f8_switch_the_guides() {
    let mut app = App::sample();
    assert!(app.snapper.snaps.alignment_guides);
    assert!(desktop(&mut app, "Alignment Guides") && !app.snapper.snaps.alignment_guides);
    assert_eq!(shortcuts::chord("F8"), Some("ui.view.alignment_guides"));
    assert!(app.run_action("ui.view.alignment_guides") && app.snapper.snaps.alignment_guides, "F8");
}

#[test]
fn the_command_of_a_library_opens_its_manager_not_the_generic_form() {
    for (id, source) in [("location", Source::Locations), ("phase", Source::Phases)] {
        let mut app = App::sample();
        assert!(command(&mut app, id), "{id}");
        assert_eq!(app.dialogs.library.as_ref().map(|d| d.info.source), Some(source), "{id}");
        assert!(app.dialogs.form.is_none(), "{id} is not the generic form");
    }
}

#[test]
fn keyboard_shortcuts_and_its_chord_open_the_list_of_the_chords() {
    let mut app = App::sample();
    assert!(desktop(&mut app, "Keyboard Shortcuts"));
    let title = |app: &App| app.dialogs.discipline.as_ref().map(|o| o.dialog.title());
    assert_eq!(title(&app).as_deref(), Some("Keyboard Shortcuts"));
    app.close_dialogs();
    assert_eq!(shortcuts::chord("Ctrl+Shift+K"), Some("ui.settings.shortcuts"));
    assert!(app.run_action("ui.settings.shortcuts"));
    assert_eq!(title(&app).as_deref(), Some("Keyboard Shortcuts"));
}

#[test]
fn convert_to_sketch_and_separate_storeys_work_on_the_selection_and_say_when_there_is_none() {
    let mut app = App::sample();
    assert!(!desktop(&mut app, "Convert to Sketch"));
    assert_eq!(app.message.as_deref(), Some("Convert to Sketch: select a stair"));
    assert!(!desktop(&mut app, "Separate Storeys"));
    assert_eq!(app.message.as_deref(), Some("Separate Storeys: select a stair"));
    let wall = first(&app, "wall");
    app.select(vec![wall]);
    app.message = None;
    assert!(!desktop(&mut app, "Separate Storeys"));
    assert!(app.message.as_deref().is_some_and(|m| m.contains("not a stair")), "the core's refusal: {:?}", app.message);
}
