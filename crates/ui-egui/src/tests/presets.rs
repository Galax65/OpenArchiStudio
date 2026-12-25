//! OpenArchiStudio's Tools palette as the user has it: the project's scale, the tools taken out of it (Edit Tools), and named presets of
//! all of it with where the palettes are.

use egui_kittest::kittest::NodeT;

use super::*;
use crate::dock::{Docking, Palette, Side, Target};
use crate::presets::{MOST_PANELS, PANEL_KEY, Preset, Scale, panels_from_json, presets_from_json};
use std::collections::BTreeSet;

/// A settings file of a test's own, in a folder of its own.
fn settings_file(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("openarchistudio-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("settings.json")
}

fn kept(file: &std::path::Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

/// The toolbox's lowest widget named `label`: a panel's name under its group's, which may be the same word.
#[track_caller]
fn in_toolbox(h: &Harness<BimApp>, label: &str) -> Option<Pos2> {
    toolbox_node(h, label).map(|n| n.rect().center())
}

fn toolbox_node<'a>(h: &'a Harness<BimApp>, label: &'a str) -> Option<egui_kittest::Node<'a>> {
    let right = h.state().view_rect.left();
    let found = h.query_all_by_label(label).filter(|n| n.rect().center().x < right);
    found.max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
}

/// [`in_toolbox`], scrolled to: the toolbox is longer than the window.
#[track_caller]
fn reach_in_toolbox(h: &mut Harness<BimApp>, label: &str) -> Pos2 {
    toolbox_node(h, label).unwrap_or_else(|| panic!("the toolbox has no {label}")).scroll_to_me();
    h.run();
    in_toolbox(h, label).unwrap()
}

/// Opens the toolbox's group `name`, shut to begin with.
#[track_caller]
fn open_group(h: &mut Harness<BimApp>, name: &str) {
    let at = reach_in_toolbox(h, name);
    click_at(h, at);
}

/// The panels menu, a right click on the name of the toolbox's panel `panel` in the open group.
#[track_caller]
fn panels_menu(h: &mut Harness<BimApp>, panel: &str) {
    let at = reach_in_toolbox(h, panel);
    right_click_at(h, at);
}

/// Tools > Project scale, open: the scales, the presets and Edit Tools.
#[track_caller]
fn scale_menu(h: &mut Harness<BimApp>) {
    assert!(open_menu(h, "Tools"));
    let at = h.get_by_label_contains("Project scale:").rect().center();
    click_at(h, at);
    assert!(h.query_by_label("Manage Presets…").is_some(), "its choices are on screen");
}

/// Whether the menu bar's `menu` offers the tool named `tool`; the menu is left closed.
#[track_caller]
fn offered(h: &mut Harness<BimApp>, menu: &'static str, tool: &str) -> bool {
    assert!(open_menu(h, menu));
    let found = h.query_all_by_label_contains(tool).next().is_some();
    open_menu(h, menu);
    found
}

/// The box named `label` of the menu Design, ticked or cleared in Edit Tools; the menu is left closed.
#[track_caller]
fn tick_in_design(h: &mut Harness<BimApp>, label: &str) {
    assert!(open_menu(h, "Design"));
    let at = |h: &Harness<BimApp>| h.get_all_by_role_and_label(Role::CheckBox, label).last().map(|n| n.rect().center());
    h.get_all_by_role_and_label(Role::CheckBox, label).last().unwrap().scroll_to_me();
    h.run();
    let at = at(h).unwrap();
    click_at(h, at);
    open_menu(h, "Design");
}

#[test]
fn the_project_scale_leaves_out_what_a_project_does_not_need_yet_and_is_switched_at_any_time() {
    let mut h = openarchistudio(BOX);
    assert_eq!(h.state().scale, Scale::Team, "everything to begin with, so nobody loses a tool");
    assert!(offered(&mut h, "Options", "Design Options"));
    // From the Tools menu, at any time: nothing in the project changes.
    let before = h.state().session.model.clone();
    scale_menu(&mut h);
    pick(&mut h, Role::RadioButton, "Studio");
    assert_eq!(h.state().scale, Scale::Studio);
    assert!(!offered(&mut h, "Options", "Design Options"), "a team's tools wait for Team");
    assert!(offered(&mut h, "View", "Place View"), "sheets from Studio up");
    scale_menu(&mut h);
    pick(&mut h, Role::RadioButton, "Sketch");
    assert!(!offered(&mut h, "View", "Place View"));
    assert!(Arc::ptr_eq(&before, &h.state().session.model), "the project is as it was");
}

#[test]
fn edit_tools_takes_a_tool_out_of_the_palette_and_puts_it_back_and_the_settings_file_keeps_it() {
    let file = settings_file("edit-tools");
    let mut h = openarchistudio(BOX);
    h.state_mut().use_settings(file.clone());
    h.run();
    press(&mut h, "Edit Tools");
    let hide = h.get_by_label("Temporary Hide/Isolate").accesskit_node().role();
    assert_eq!(hide, Role::Button, "the view's own buttons stay buttons: Edit Tools is the tools'");
    // Each row is a box to tick: what it shows.
    let door = h.get_by_role_and_label(Role::CheckBox, "Door");
    assert!(door.accesskit_node().toggled().is_some_and(|t| t == egui::accesskit::Toggled::True));
    door.click();
    h.run();
    press(&mut h, "Done");
    assert!(h.query_by_label("Door").is_none(), "out of the palette");
    assert!(in_toolbox(&h, "Window").is_some(), "and nothing else");
    assert_eq!(kept(&file)["tools_hidden"], json!(["Door"]));
    // Find still has it.
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run();
    h.event(egui::Event::Text("door".to_string()));
    h.run();
    key(&mut h, Key::Enter);
    assert!(matches!(h.state().tool, Tool::Door));
    key(&mut h, Key::Escape);
    // Back in.
    press(&mut h, "Edit Tools");
    h.get_by_role_and_label(Role::CheckBox, "Door").click();
    h.run();
    press(&mut h, "Done");
    assert!(h.query_by_label("Door").is_some());
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn a_preset_keeps_the_palettes_the_tools_and_the_scale_and_brings_them_back() {
    let file = settings_file("presets");
    let mut h = openarchistudio(BOX);
    h.state_mut().use_settings(file.clone());
    h.state_mut().scale = Scale::Team;
    h.state_mut().tools_hidden.insert("Window".to_string());
    h.state_mut().docking.put(Palette::Tools, Target::Side(Side::Right));
    h.run();
    press(&mut h, "Settings");
    type_into(&mut h, "Preset name:", "Documentation");
    press(&mut h, "Save Preset");
    press(&mut h, "Close");
    assert_eq!(kept(&file)["presets"][0]["name"], "Documentation");
    // Changed meanwhile, then the preset from the Tools menu.
    h.state_mut().scale = Scale::Sketch;
    h.state_mut().tools_hidden.clear();
    h.state_mut().docking = crate::dock::Docking::default();
    h.run();
    scale_menu(&mut h);
    press(&mut h, "Documentation");
    let s = h.state();
    assert_eq!((s.scale, s.docking.docked(Palette::Tools)), (Scale::Team, Some(Side::Right)));
    assert!(s.tools_hidden.contains("Window"));
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn panels_hidden_reads_back_as_written_and_a_hostile_list_reads_as_sense() {
    let written = json!(["tab:View/Phasing", "tab:plugin:Areas/Rooms"]);
    assert_eq!(panels_from_json(&written), BTreeSet::from(["tab:View/Phasing".to_string(), "tab:plugin:Areas/Rooms".to_string()]));
    let long = format!("tab:View/{}", "x".repeat(PANEL_KEY));
    let hostile = json!(["", "nonsense", "tab:", long, 7, "tab:View/Phasing"]);
    assert_eq!(panels_from_json(&hostile), BTreeSet::from(["tab:View/Phasing".to_string()]));
    let many = Value::Array((0..1000).map(|i| json!(format!("tab:View/P{i}"))).collect());
    assert_eq!(panels_from_json(&many).len(), MOST_PANELS);
}

#[test]
fn a_preset_without_panels_reads_with_none_hidden() {
    let kept = presets_from_json(&json!([{"name": "Old"}]));
    let p = &kept[0];
    assert!(p.panels_hidden.is_empty());
    assert!(p.hidden.is_empty());
}

#[test]
fn resetting_a_preset_gives_the_standard_layout_of_its_profile_and_keeps_it() {
    let mut p = Preset {
        name: "Doc".into(),
        docking: Docking::default(),
        panels_hidden: BTreeSet::from(["tab:View/Phasing".to_string()]),
        hidden: BTreeSet::from(["Door".to_string()]),
        scale: Scale::Sketch,
        compact: true,
    };
    p.reset_to_standard();
    assert_eq!(p.docking, Docking::default(), "the standard view of its own profile, not the window's");
    assert!(p.panels_hidden.is_empty() && p.hidden.is_empty());
    assert_eq!((p.scale, p.compact), (Scale::Team, true));
    assert_eq!(p.name, "Doc");
}

#[test]
fn a_panel_taken_out_in_edit_tools_leaves_the_toolbox_and_comes_back() {
    let mut h = openarchistudio(BOX);
    // Hide the panel with its box, in the menu that has it.
    press(&mut h, "Edit Tools");
    tick_in_design(&mut h, "Build");
    press(&mut h, "Done");
    assert!(h.state().panels_hidden.contains("tab:Architecture/Build"));
    assert!(in_toolbox(&h, "Wall").is_none(), "the panel and its tools left the toolbox");
    assert!(!offered(&mut h, "Design", "Curtain Wall"), "and the menu");
    // Find still has the tool.
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run();
    h.event(egui::Event::Text("wall".to_string()));
    h.run();
    key(&mut h, Key::Enter);
    assert!(matches!(h.state().tool, Tool::Wall(_)), "Find still has the tool");
    key(&mut h, Key::Escape);
    // The same box brings it back.
    press(&mut h, "Edit Tools");
    tick_in_design(&mut h, "Build");
    press(&mut h, "Done");
    assert!(!h.state().panels_hidden.contains("tab:Architecture/Build"));
    assert!(in_toolbox(&h, "Wall").is_some());
}

#[test]
fn a_hidden_panel_is_still_listed_in_edit_tools_with_its_tools_tickable() {
    let mut h = openarchistudio(BOX);
    h.state_mut().panels_hidden.insert("tab:Architecture/Build".to_string());
    h.run();
    press(&mut h, "Edit Tools");
    assert!(open_menu(&mut h, "Design"));
    let panel = h.get_by_role_and_label(Role::CheckBox, "Build");
    assert_eq!(panel.accesskit_node().toggled(), Some(egui::accesskit::Toggled::False), "the panel is drawn, unticked");
    open_menu(&mut h, "Design");
    // The toolbox's own row of the tool.
    pick(&mut h, Role::CheckBox, "Wall");
    press(&mut h, "Done");
    assert!(h.state().tools_hidden.contains("Wall"), "its tools are ticked on their own");
    assert!(h.state().panels_hidden.contains("tab:Architecture/Build"));
}

#[test]
fn a_tab_whose_panels_are_all_hidden_says_so_and_the_button_brings_them_back() {
    let mut h = openarchistudio(BOX);
    for panel in ["Select", "Build", "Circulation", "Room & Area", "Opening", "Datum"] {
        h.state_mut().panels_hidden.insert(format!("tab:Architecture/{panel}"));
    }
    h.run();
    assert!(open_menu(&mut h, "Design"));
    assert!(h.query_by_label("Every panel of this tab is hidden.").is_some());
    h.get_by_label("Show the panels").scroll_to_me();
    h.run();
    let at = h.get_by_label("Show the panels").rect().center();
    click_at(&mut h, at);
    assert!(h.state().panels_hidden.iter().all(|k| !k.starts_with("tab:Architecture/")));
    assert!(in_toolbox(&h, "Wall").is_some());
}

#[test]
fn a_preset_switches_palettes_panels_tools_and_scale_together() {
    let mut h = openarchistudio(BOX);
    let a = Preset {
        name: "Concept".into(),
        docking: Docking::default(),
        panels_hidden: BTreeSet::from(["tab:View/Phasing".to_string()]),
        hidden: BTreeSet::from(["Window".to_string()]),
        scale: Scale::Sketch,
        compact: false,
    };
    let mut b = a.clone();
    b.name = "Docs".into();
    b.docking = Docking::default();
    b.panels_hidden.clear();
    b.hidden.clear();
    b.scale = Scale::Team;
    b.compact = true;
    h.state_mut().presets = vec![a.clone(), b.clone()];
    // From the Tools menu, as a user switches, in either order.
    scale_menu(&mut h);
    press(&mut h, "Docs");
    assert_eq!(h.state().docking, Docking::default());
    assert!(h.state().panels_hidden.is_empty() && h.state().tools_hidden.is_empty());
    assert_eq!((h.state().scale, h.state().compact), (Scale::Team, true));
    scale_menu(&mut h);
    press(&mut h, "Concept");
    assert_eq!(h.state().docking, Docking::default());
    assert!(h.state().panels_hidden.contains("tab:View/Phasing"));
    assert!(h.state().tools_hidden.contains("Window"));
    assert_eq!((h.state().scale, h.state().compact), (Scale::Sketch, false));
}

#[test]
fn revs_profile_does_not_rewrite_the_saved_palettes_or_the_presets() {
    let file = settings_file("rev-rewrite");
    let mut h = app(BOX);
    h.state_mut().use_settings(file.clone());
    let p = Preset {
        name: "Own".into(),
        docking: Docking::default(),
        panels_hidden: BTreeSet::from(["tab:View/Phasing".to_string()]),
        hidden: BTreeSet::new(),
        scale: Scale::Sketch,
        compact: false,
    };
    h.state_mut().docking = Docking::default();
    h.state_mut().presets = vec![p.clone()];
    h.run();
    let before = std::fs::read_to_string(&file).unwrap();
    h.run_steps(5);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before, "Rev's profile writes nothing");
    assert_eq!(h.state().docking, Docking::default());
    assert_eq!(h.state().presets, vec![p]);
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn a_preset_reset_to_the_standard_view_keeps_its_name_profile_and_leaves_the_window_alone() {
    let mut h = openarchistudio(BOX);
    let p = Preset {
        name: "Doc".into(),
        docking: Docking::default(),
        panels_hidden: BTreeSet::from(["tab:View/Phasing".to_string()]),
        hidden: BTreeSet::from(["Door".to_string()]),
        scale: Scale::Sketch,
        compact: true,
    };
    h.state_mut().presets = vec![p];
    h.state_mut().scale = Scale::Team;
    h.run();
    let before = (h.state().docking.clone(), h.state().panels_hidden.clone(), h.state().tools_hidden.clone());
    press(&mut h, "Settings");
    // The preset's own Edit, under the menu bar's.
    let at = h.get_all_by_label("Edit").map(|n| n.rect().center()).max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
    click_at(&mut h, at);
    assert!(h.query_by_label("Preset: Doc").is_some());
    press(&mut h, "Reset to Standard View");
    press(&mut h, "OK");
    let kept = &h.state().presets[0];
    assert_eq!(kept.name, "Doc");
    assert_eq!(kept.docking, Docking::default(), "the standard view of its profile");
    assert!(kept.panels_hidden.is_empty() && kept.hidden.is_empty());
    assert_eq!((kept.scale, kept.compact), (Scale::Team, true));
    assert_eq!((h.state().docking.clone(), h.state().panels_hidden.clone(), h.state().tools_hidden.clone()), before);
}

#[test]
fn several_presets_are_kept_and_chosen_from_the_project_scale_menu() {
    let mut h = openarchistudio(BOX);
    press(&mut h, "Settings");
    type_into(&mut h, "Preset name:", "Concept");
    press(&mut h, "Save Preset");
    assert!(h.state().preset_name.is_empty(), "the field starts blank for the next preset");
    type_into(&mut h, "Preset name:", "Docs");
    press(&mut h, "Save Preset");
    press(&mut h, "Close");
    assert_eq!(h.state().presets.len(), 2, "two names, two presets");
    assert_eq!(h.state().active_preset.as_deref(), Some("Docs"), "the last saved is the one the window wears");
    // The Project scale menu lists every preset, the one applied ticked, to choose any at any time.
    scale_menu(&mut h);
    assert!(h.query_by_label("Concept").is_some() && h.query_by_label("Docs").is_some());
    press(&mut h, "Concept");
    assert_eq!(h.state().active_preset.as_deref(), Some("Concept"));
}

#[test]
fn edit_tools_done_keeps_the_palette_layout_and_panels_in_the_selected_preset() {
    let mut h = openarchistudio(BOX);
    let p = Preset {
        name: "Design".into(),
        docking: Docking::default(),
        panels_hidden: BTreeSet::new(),
        hidden: BTreeSet::new(),
        scale: Scale::Sketch,
        compact: false,
    };
    h.state_mut().presets = vec![p.clone()];
    h.state_mut().apply_preset(&p);
    h.run();
    // The user moves a palette and takes a panel out, then presses Done: both go into the preset the window wears.
    h.state_mut().docking.put(Palette::Browser, Target::Side(Side::Bottom));
    press(&mut h, "Edit Tools");
    tick_in_design(&mut h, "Build");
    press(&mut h, "Done");
    let kept = &h.state().presets[0];
    assert_eq!(kept.docking.docked(Palette::Browser), Some(Side::Bottom), "the palette layout is kept in the preset");
    assert!(kept.panels_hidden.contains("tab:Architecture/Build"), "the panel taken out is kept too");
    assert_eq!(h.state().active_preset.as_deref(), Some("Design"));
}

/// Find opens with Ctrl+F, and Enter takes the tool of the very name typed over those that only have it in theirs.
#[test]
fn find_opens_with_ctrl_f() {
    let mut h = app(BOX);
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run();
    h.event(egui::Event::Text("wall".to_string()));
    h.run();
    key(&mut h, Key::Enter);
    assert!(matches!(h.state().tool, Tool::Wall(_)));
}

#[test]
fn panel_groups_list_every_tab_once_in_ribbon_order() {
    let h = openarchistudio(BOX);
    let groups = h.state().panel_groups();
    let tabs: Vec<&str> = groups.iter().map(|(tab, _)| tab.as_str()).collect();
    let expected = [
        "Architecture",
        "Structure",
        "Plumbing",
        "Electrical",
        "Lightning Protection",
        "Data",
        "Insert",
        "Annotate",
        "Massing",
        "Collaborate",
        "View",
        "Manage",
        "PyAddins",
        "Modify",
    ];
    assert_eq!(tabs, expected, "the built-in tabs in the order the ribbon draws them");
    let view = groups.iter().find(|(tab, _)| tab == "View").map(|(_, panels)| panels.clone());
    assert_eq!(view, Some(["Graphics", "Create", "Sheet Composition", "Windows"].map(String::from).to_vec()));
    let keys: Vec<String> = groups.iter().flat_map(|(tab, panels)| panels.iter().map(move |panel| format!("tab:{tab}/{panel}"))).collect();
    assert_eq!(keys.iter().collect::<BTreeSet<_>>().len(), keys.len(), "each panel key once");
}

#[test]
fn known_panel_keys_is_the_flat_panel_groups() {
    let h = openarchistudio(BOX);
    let flat: BTreeSet<String> =
        h.state().panel_groups().iter().flat_map(|(tab, panels)| panels.iter().map(move |panel| format!("tab:{tab}/{panel}"))).collect();
    assert_eq!(h.state().known_panel_keys(), flat, "one list for the menu and the preset editor");
}

#[test]
fn right_clicking_a_panel_name_lists_its_tabs_panels_with_their_boxes() {
    let mut h = app(BOX);
    open_group(&mut h, "Insert");
    panels_menu(&mut h, "Link");
    for panel in ["Link", "Import"] {
        let node = h.get_by_role_and_label(Role::CheckBox, panel);
        assert_eq!(node.accesskit_node().toggled(), Some(egui::accesskit::Toggled::True), "{panel} is shown and ticked");
    }
}

#[test]
fn clearing_a_box_in_the_menu_takes_a_panel_out_and_ticking_it_brings_it_back() {
    let mut h = app(BOX);
    open_group(&mut h, "Insert");
    panels_menu(&mut h, "Link");
    let shown = |h: &Harness<BimApp>| h.query_by_role_and_label(Role::Button, "Import 3D Model").is_some();
    assert!(shown(&h));
    h.get_by_role_and_label(Role::CheckBox, "Import").click();
    h.run();
    assert!(h.state().panels_hidden.contains("tab:Insert/Import"), "the box taken out hides the panel at once");
    assert!(!shown(&h), "the panel left the toolbox");
    // The menu is still there, hung from Link: its box ticks Import back.
    h.get_by_role_and_label(Role::CheckBox, "Import").click();
    h.run();
    assert!(!h.state().panels_hidden.contains("tab:Insert/Import"));
    assert!(shown(&h), "and the panel is back");
}

#[test]
fn the_menu_stays_open_for_several_panels_and_closes_when_its_own_panel_goes() {
    let mut h = app(BOX);
    open_group(&mut h, "Electrical");
    panels_menu(&mut h, "Symbols");
    for panel in ["Conduit & Wire", "Electrical"] {
        h.get_by_role_and_label(Role::CheckBox, panel).click();
        h.run();
        assert!(h.state().panels_hidden.contains(&format!("tab:Electrical/{panel}")), "{panel}");
        assert!(h.query_by_label("Other Tabs ⏵").is_some(), "the menu stays open after {panel}");
    }
    // Its own panel goes, and the menu goes with the name it hung from.
    h.get_by_role_and_label(Role::CheckBox, "Symbols").click();
    h.run();
    assert!(h.state().panels_hidden.contains("tab:Electrical/Symbols"));
    assert!(h.query_by_label("Other Tabs ⏵").is_none(), "the menu closed with its panel");
    assert!(in_toolbox(&h, "Symbols").is_none());
}

#[test]
fn every_tabs_panels_are_under_other_tabs() {
    let mut h = app(BOX);
    open_group(&mut h, "Insert");
    panels_menu(&mut h, "Link");
    press(&mut h, "Other Tabs ⏵");
    press(&mut h, "Manage ⏵");
    h.get_by_role_and_label(Role::CheckBox, "Phasing").click();
    h.run();
    assert!(h.state().panels_hidden.contains("tab:Manage/Phasing"), "another tab's panel is hidden from this one");
}

#[test]
fn a_panel_the_scale_leaves_out_is_listed_unticked_and_cannot_be_ticked() {
    let mut h = app(BOX);
    scale_menu(&mut h);
    pick(&mut h, Role::RadioButton, "Sketch");
    open_group(&mut h, "Insert");
    panels_menu(&mut h, "Import");
    press(&mut h, "Other Tabs ⏵");
    press(&mut h, "View ⏵");
    let node = h.get_by_role_and_label(Role::CheckBox, "Sheet Composition");
    assert_eq!(node.accesskit_node().toggled(), Some(egui::accesskit::Toggled::False), "the scale leaves it out");
    assert!(node.accesskit_node().is_disabled(), "and it cannot be ticked");
    node.click();
    h.run();
    assert!(!h.state().panels_hidden.contains("tab:View/Sheet Composition"), "a click on it writes nothing");
}

#[test]
fn the_menu_leaves_the_edit_tools_box_alone() {
    let mut h = app(BOX);
    press(&mut h, "Edit Tools");
    open_group(&mut h, "Insert");
    panels_menu(&mut h, "Link");
    let ticked = h.get_all_by_role_and_label(Role::CheckBox, "Link").all(|n| {
        let on = n.accesskit_node().toggled();
        on == Some(egui::accesskit::Toggled::True)
    });
    assert!(ticked, "the box is not flipped by a right click");
    assert!(!h.state().panels_hidden.contains("tab:Insert/Link"));
    // A panel of another tab, from the menu: the same queue and the same keys as Edit Tools' boxes.
    press(&mut h, "Other Tabs ⏵");
    press(&mut h, "Manage ⏵");
    h.get_by_role_and_label(Role::CheckBox, "Phasing").click();
    h.run();
    assert!(h.state().panels_hidden.contains("tab:Manage/Phasing"));
}

#[test]
fn a_menu_toggle_reaches_the_settings_file_and_waits_for_done_to_reach_the_preset() {
    let file = settings_file("panel-menu");
    let mut h = openarchistudio(BOX);
    h.state_mut().use_settings(file.clone());
    let p = Preset {
        name: "Design".into(),
        docking: Docking::default(),
        panels_hidden: BTreeSet::new(),
        hidden: BTreeSet::new(),
        scale: Scale::Team,
        compact: false,
    };
    h.state_mut().presets = vec![p.clone()];
    h.state_mut().apply_preset(&p);
    h.run();
    open_group(&mut h, "Insert");
    panels_menu(&mut h, "Link");
    h.get_by_role_and_label(Role::CheckBox, "Import").click();
    h.run();
    assert_eq!(kept(&file)["panels_hidden"], json!(["tab:Insert/Import"]), "the window's setting is kept at once");
    assert!(!h.state().presets[0].panels_hidden.contains("tab:Insert/Import"), "the preset waits for Done");
    press(&mut h, "Edit Tools");
    press(&mut h, "Done");
    assert!(h.state().presets[0].panels_hidden.contains("tab:Insert/Import"));
    assert_eq!(kept(&file)["presets"][0]["panels_hidden"], json!(["tab:Insert/Import"]));
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn a_menu_never_reopens_by_itself_when_its_panel_returns() {
    let mut h = app(BOX);
    open_group(&mut h, "Insert");
    panels_menu(&mut h, "Link");
    h.get_by_role_and_label(Role::CheckBox, "Link").click();
    h.run();
    assert!(h.query_by_label("Other Tabs ⏵").is_none(), "the menu closed with its panel");
    h.state_mut().panels_hidden.remove("tab:Insert/Link");
    h.run();
    assert!(in_toolbox(&h, "Link").is_some(), "the panel is back");
    assert!(h.query_by_label("Other Tabs ⏵").is_none(), "and the menu did not come back with it");
}
