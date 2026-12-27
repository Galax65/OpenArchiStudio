//! Select All Instances from the canvas and from a type in the Project Browser.
use super::*;

#[test]
fn select_instances_canvas_menu_offers_view_and_project_scopes() {
    let mut h = app(BOX);
    let walls = ids(&h, "wall");
    h.state_mut().session.execute("graphics", &json!({"view":"{3D}","hide_elements":[walls[1],walls[2],walls[3]]})).unwrap();
    press(&mut h, "Default 3D View");
    let at = h.state().screen3([5000.0, -100.0, 1500.0]);
    click_at(&mut h, at);
    assert_eq!(h.state().selection, [walls[0]]);
    right_click_at(&mut h, at);
    choose_item(&mut h, "Select All Instances");
    choose_item(&mut h, "In Entire Project");
    assert_eq!(h.state().selection, walls);
    right_click_at(&mut h, at);
    choose_item(&mut h, "Select All Instances");
    choose_item(&mut h, "Visible in View");
    assert_eq!(h.state().selection, [walls[0]]);
}

#[test]
fn select_instances_browser_type_needs_no_selected_instance() {
    let mut h = app(BOX);
    let walls = ids(&h, "wall");
    type_into(&mut h, "Search the Project Browser", "wall Generic - 200mm");
    let at = h.get_by_label("Generic - 200mm").rect().center();
    right_click_at(&mut h, at);
    choose_item(&mut h, "Select All Instances");
    choose_item(&mut h, "In Entire Project");
    assert_eq!(h.state().selection, walls);
    assert_eq!(h.state().tool, Tool::Modify);
    let level = h.state().session.model.levels()[0].0;
    h.state_mut().session.execute("graphics", &json!({"view":level,"hide_elements":[walls[1]]})).unwrap();
    h.run();
    let at = h.get_by_label("Generic - 200mm").rect().center();
    right_click_at(&mut h, at);
    choose_item(&mut h, "Select All Instances");
    choose_item(&mut h, "Visible in View");
    assert_eq!(h.state().selection, [walls[0], walls[2], walls[3]]);
}

#[test]
fn select_instances_browser_object_types_do_not_select_another_objects_same_named_type() {
    let mut h = app("");
    let mut placed = Vec::new();
    for object in ["First", "Second"] {
        h.state_mut()
            .session
            .execute("object", &json!({"name":object,"types":{"A":{}},"forms":[{"profile":[[0,0],[100,0],[100,100],[0,100]],"to":100}]}))
            .unwrap();
        for x in [0, 200] {
            placed.push(h.state_mut().session.execute("component", &json!({"object":object,"at":[x,0]})).unwrap()["id"].as_u64().unwrap());
        }
    }
    h.run();
    type_into(&mut h, "Search the Project Browser", "First A");
    let at = h.get_by_label("A").rect().center();
    right_click_at(&mut h, at);
    choose_item(&mut h, "Select All Instances");
    choose_item(&mut h, "In Entire Project");
    assert_eq!(h.state().selection, placed[..2]);
    assert_eq!(h.state().tool, Tool::Modify);
}

#[test]
fn select_instances_visible_scope_respects_temporary_hidden_elements() {
    let mut h = app(BOX);
    let walls = ids(&h, "wall");
    press(&mut h, "Default 3D View");
    h.state_mut().selection = vec![walls[1]];
    shortcut(&mut h, "HH");
    h.state_mut().selection = vec![walls[0]];
    shortcut(&mut h, "SA");
    assert!(!h.state().selection.contains(&walls[1]));
    assert_eq!(h.state().selection.len(), 3);
}

#[test]
fn select_instances_screenshots() {
    let Ok(folder) = std::env::var("OPENARCHISTUDIO_T15_DUMP") else { return };
    std::fs::create_dir_all(&folder).unwrap();
    for profile in [true, false] {
        for (name, theme, light_canvas) in [
            ("light", egui::ThemePreference::Light, false),
            ("dark", egui::ThemePreference::Dark, false),
            ("mixed", egui::ThemePreference::Dark, true),
        ] {
            let mut h = harness(BOX, 0.25, profile);
            h.ctx.options_mut(|o| o.theme_preference = theme);
            h.state_mut().light_canvas = light_canvas;
            h.state_mut().selection = ids(&h, "wall")[..1].to_vec();
            h.run();
            let at = h.state().screen(P2(4000.0, 3000.0));
            right_click_at(&mut h, at);
            choose_item(&mut h, "Select All Instances");
            h.render().unwrap().save(std::path::Path::new(&folder).join(format!("t15-{profile:?}-{name}-canvas.png"))).unwrap();
            key(&mut h, Key::Escape);
            key(&mut h, Key::Escape);
            type_into(&mut h, "Search the Project Browser", "wall Generic - 200mm");
            let at = h.get_by_label("Generic - 200mm").rect().center();
            right_click_at(&mut h, at);
            choose_item(&mut h, "Select All Instances");
            h.render().unwrap().save(std::path::Path::new(&folder).join(format!("t15-{profile:?}-{name}-browser.png"))).unwrap();
        }
    }
}

#[test]
fn select_instances_visible_scope_uses_the_named_3d_view() {
    let mut h = app(BOX);
    let walls = ids(&h, "wall");
    let view = h
        .state_mut()
        .session
        .execute("camera", &json!({"eye":[12000,-12000,6000],"target":[4000,3000,1000],"name":"Selection camera"}))
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    h.state_mut().session.execute("graphics", &json!({"view":view,"hide_elements":[walls[1]]})).unwrap();
    h.state_mut().open_3d(Some(view));
    h.run();
    h.state_mut().selection = vec![walls[0]];
    shortcut(&mut h, "SA");
    assert_eq!(h.state().selection, [walls[0], walls[2], walls[3]]);
}

fn apply_palette(h: &mut Harness<'static, BimApp>, button: &str) {
    // The window and its title can have the same accessibility label.
    // Match the actual buttons beside the palette's counters.
    let counts = h.get_by_label("Editable elements").rect().center();
    let node = h
        .query_all_by_label(button)
        .filter(|node| node.rect().center().x > counts.x)
        .min_by(|a, b| (a.rect().center().y - counts.y).abs().total_cmp(&(b.rect().center().y - counts.y).abs()))
        .unwrap_or_else(|| panic!("no {button} in {}", names(h)));
    node.click();
    for _ in 0..400 {
        h.step();
        if h.state().find_select.as_ref().is_some_and(|p| !p.busy()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("still finding elements");
}

// The same palette is left open while the active view and its temporary visibility change.
#[test]
fn find_select_adds_and_subtracts_only_visible_elements_on_plan_and_in_3d() {
    let mut h = app(BOX);
    let walls = ids(&h, "wall");
    h.state_mut().selection = walls[0..2].to_vec();
    h.state_mut().selection_group_action(true);
    assert_eq!(h.state().picked_members(vec![walls[0]]).len(), 2);
    h.state_mut().selection.clear();
    let undo = h.state().session.undo_len();
    h.state_mut().open_find_select();
    h.run();
    assert!(h.query_by_label("All types").is_some());
    h.state_mut().selection = vec![walls[0]];
    apply_palette(&mut h, "+");
    assert_eq!(h.state().selection, walls);
    apply_palette(&mut h, "−");
    assert!(h.state().selection.is_empty());
    press(&mut h, "Default 3D View");
    h.state_mut().selection = vec![walls[0]];
    h.state_mut().temp_hide(false);
    h.state_mut().selection.clear();
    h.run();
    let drawn = h.state_mut().view_model();
    assert!(h.state().orbit.shows(&drawn));
    assert!(h.state().orbit.selection_scene(&drawn, h.state().layer_id()).is_some());
    apply_palette(&mut h, "+");
    assert_eq!(h.state().selection, walls[1..]);
    apply_palette(&mut h, "−");
    assert!(h.state().selection.is_empty());
    assert_eq!(h.state().session.undo_len(), undo);
}

#[test]
fn find_select_tracks_the_active_layout_schedule_and_section() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0],[8000,6000],[0,6000]],"closed":true}
           section {"name":"Across","start":[-1000,3000],"end":[9000,3000],"depth":2000}
           schedule {"name":"Wall list","category":"wall"}
           sheet {"name":"Plans","title_block":"none"}
           place {"sheet":"A101","view":"Level 1","at":[195,148],"scale":50}"#);
    let walls = ids(&h, "wall");
    let viewport = ids(&h, "viewport");
    let sheet = ids(&h, "sheet")[0];
    let section = ids(&h, "section")[0];
    let levels = ids(&h, "level");
    assert_eq!(levels.len(), 2);
    let schedule = ids(&h, "schedule")[0];
    let undo = h.state().session.undo_len();
    h.state_mut().open_find_select();
    h.run();
    // The two level lines and both cut side walls are selectable. The end walls are outside the depth.
    let cut = vec![levels[0], levels[1], walls[1], walls[3]];
    for (view, expected) in [(Sheet::Paper(sheet), viewport), (Sheet::Table(schedule), walls), (Sheet::Section(section), cut)] {
        h.state_mut().open_sheet(view);
        h.state_mut().selection.clear();
        h.run();
        apply_palette(&mut h, "+");
        assert_eq!(h.state().selection, expected, "{view:?}");
        apply_palette(&mut h, "−");
        assert!(h.state().selection.is_empty());
    }
    assert_eq!(h.state().session.undo_len(), undo);
}
