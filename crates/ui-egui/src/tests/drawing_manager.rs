use super::*;

// One full view and one enlarged, framed detail from the same source.
// Both cover the proposed wall, so refreshing the wrong one is detectable.
fn plans() -> Harness<'static, BimApp> {
    let mut h = harness(
        r#"wall {"points":[[0,0],[4200,0]]}
           sheet {"name":"Ground floor","title_block":"none"}
           place {"sheet":"A101","view":"Level 1","at":[105,140],"scale":100}
           place {"sheet":"A101","view":"Level 1","at":[265,140],"scale":25,"crop":[[1200,-500],[3400,2500]]}"#,
        0.25,
        true,
    );
    let sheet = ids(&h, "sheet")[0];
    h.state_mut().open_sheet(Sheet::Paper(sheet));
    h.run();
    h
}

fn wait(h: &mut Harness<BimApp>) {
    h.step();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while h.state().drawing_manager.busy() || h.query_all_by_label("Checking drawings…").next().is_some() {
        assert!(std::time::Instant::now() < until, "the drawing request didn't finish");
        std::thread::sleep(std::time::Duration::from_millis(3));
        h.step();
    }
    h.run();
    assert!(!h.state().status.error, "{}", h.state().status.text);
}

fn choose(h: &mut Harness<BimApp>, label: &str) {
    highest(h, label).unwrap_or_else(|| panic!("no drawing control named {label}")).click();
    wait(h);
}

fn stored(h: &Harness<BimApp>, id: Id) -> (bool, bool) {
    match h.state().session.model.elements.get(id).unwrap() {
        Element::Viewport(v) => (v.manual_update, v.drawing.is_some() && !v.external_only),
        Element::Image(v) => (v.manual_update, !v.external_only),
        _ => panic!("a drawing placement was expected"),
    }
}

fn manager(h: &mut Harness<BimApp>, id: Id) {
    h.state_mut().selection = vec![id];
    h.state_mut().act(Action::DrawingManager);
    h.state_mut().selection.clear();
    wait(h);
}

fn manager_change(h: &mut Harness<BimApp>, label: &str) {
    choose(h, "Drawing Settings");
    choose(h, label);
    choose(h, "OK");
}

fn settings(h: &mut Harness<BimApp>, id: Id) {
    h.state_mut().selection = vec![id];
    assert!(h.state_mut().edit_drawing());
    // The properties palette has its own live controls with the same labels.
    h.state_mut().selection.clear();
    wait(h);
}

#[test]
fn drawing_manager_info_bar_handles_a_mixed_selection_and_keeps_manual_copies() {
    use egui_kittest::kittest::NodeT;
    let mut h = plans();
    let v = ids(&h, "viewport");
    let check = "Store Drawing in Project file";
    h.state_mut().selection = vec![v[0]];
    h.run();
    assert!(highest(&h, check).unwrap().rect().center().y < 160.);
    choose(&mut h, check);
    assert_eq!(stored(&h, v[0]), (false, true));
    assert_eq!(stored(&h, v[1]), (false, false));
    choose(&mut h, "Manual");
    assert!(highest(&h, check).unwrap().accesskit_node().is_disabled());
    h.state_mut().selection.clone_from(&v);
    h.run();
    choose(&mut h, check);
    assert_eq!(stored(&h, v[0]), (true, true));
    assert_eq!(stored(&h, v[1]), (false, true));
    assert!(highest(&h, check).unwrap().accesskit_node().is_disabled());
    h.state_mut().exec("undo", &json!({})).unwrap();
    wait(&mut h);
    assert_eq!(stored(&h, v[0]), (true, true));
    assert_eq!(stored(&h, v[1]), (false, false));
}

#[test]
fn drawing_manager_dialog_defers_edits_and_saves_scale_with_mode_in_one_step() {
    use egui_kittest::kittest::NodeT;
    let mut h = plans();
    let id = ids(&h, "viewport")[1];
    let scale = |h: &Harness<BimApp>| {
        let Some(Element::Viewport(v)) = h.state().session.model.elements.get(id) else { panic!("no drawing") };
        v.scale
    };
    let before = h.state().session.history().len();
    settings(&mut h, id);
    choose(&mut h, "Size and appearance");
    choose(&mut h, "Manual");
    assert_eq!(stored(&h, id), (false, false));
    assert!(h.get_by_label("Store Drawing in Project file").accesskit_node().is_disabled());
    assert!(h.get_by_label("1:50").accesskit_node().is_disabled());
    choose(&mut h, "Cancel");
    assert_eq!(h.state().session.history().len(), before);
    assert_eq!(scale(&h), 25.);

    settings(&mut h, id);
    if h.query_by_label("1:50").is_none() {
        choose(&mut h, "Size and appearance");
    }
    choose(&mut h, "1:50");
    choose(&mut h, "Manual");
    choose(&mut h, "OK");
    assert!(h.state().select_title_block.is_none());
    assert_eq!(stored(&h, id), (true, true));
    assert_eq!(scale(&h), 50.);
    assert_eq!(h.state().session.history().len(), before + 1);
    settings(&mut h, id);
    if h.query_by_label("1:20").is_none() {
        choose(&mut h, "Size and appearance");
    }
    choose(&mut h, "Automatic");
    choose(&mut h, "1:20");
    choose(&mut h, "Store Drawing in Project file");
    choose(&mut h, "OK");
    assert_eq!(stored(&h, id), (false, false));
    assert_eq!(scale(&h), 20.);
    h.state_mut().exec("undo", &json!({})).unwrap();
    wait(&mut h);
    assert_eq!(stored(&h, id), (true, true));
    assert_eq!(scale(&h), 50.);
}

#[test]
fn drawing_manager_dialog_checks_the_placement_without_an_edit() {
    let mut h = plans();
    let v = ids(&h, "viewport");
    let history = h.state().session.history().len();
    settings(&mut h, v[0]);
    assert!(h.query_all_by_label("Not checked yet").next().is_some());
    choose(&mut h, "Check Status");
    assert!(h.query_all_by_label("Up to date").next().is_some() || h.query_all_by_label("Not Loaded").next().is_some());
    choose(&mut h, "Manual");
    choose(&mut h, "Automatic");
    choose(&mut h, "OK");
    assert_eq!(h.state().session.history().len(), history);
    assert_eq!(stored(&h, v[0]), (false, false));
}

#[test]
fn drawing_manager_dialog_for_a_sheet_image_can_embed_an_external_picture() {
    let path = std::env::temp_dir().join(format!("openarchistudio-ui-sheet-picture-{}.png", std::process::id()));
    let view = openarchistudio_core::render::View { angle: 0.0, scale: 1.0, cx: 0.0, cy: 0.0, width: 9, height: 7 };
    std::fs::write(&path, openarchistudio_core::render::png(&openarchistudio_core::render::Drawing::new(view)).unwrap()).unwrap();
    let mut h = plans();
    let sheet = ids(&h, "sheet")[0];
    let args = json!({"sheet":sheet, "path":path.to_string_lossy(), "at":[64,60], "width":50, "link":true});
    let id = h.state_mut().exec("image", &args).unwrap()["id"].as_u64().unwrap();
    settings(&mut h, id);
    choose(&mut h, "Store Drawing in Project file");
    choose(&mut h, "OK");
    assert_eq!(stored(&h, id), (false, false));
    settings(&mut h, id);
    choose(&mut h, "Manual");
    choose(&mut h, "Drawing frame");
    choose(&mut h, "Crop drawing to frame");
    choose(&mut h, "OK");
    assert_eq!(stored(&h, id), (true, true));
    assert!(matches!(h.state().session.model.elements.get(id), Some(Element::Image(v)) if v.crop.is_some()));
    h.state_mut().exec("undo", &json!({})).unwrap();
    wait(&mut h);
    assert_eq!(stored(&h, id), (false, false));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn drawing_manager_selected_copy_and_group_have_separate_undo_steps() {
    let mut h = plans();
    let v = ids(&h, "viewport");
    let sheet = ids(&h, "sheet");
    assert_eq!(h.state().on_layout_drawings(&sheet), v);
    let history = h.state().session.history().len();
    manager(&mut h, v[0]);
    choose(&mut h, "Check Status");
    assert_eq!(h.state().session.history().len(), history);
    manager_change(&mut h, "Manual");
    assert_eq!(stored(&h, v[0]), (true, true));
    assert_eq!(stored(&h, v[1]), (false, false));
    assert_eq!(h.state().session.history().len(), history + 1);
    choose(&mut h, "Select layout drawings");
    choose(&mut h, "Drawing Settings");
    choose(&mut h, "Manual");
    choose(&mut h, "Cancel");
    assert_eq!(h.state().session.history().len(), history + 1);
    assert_eq!(stored(&h, v[1]), (false, false));
    manager_change(&mut h, "Store Drawing in Project file");
    assert_eq!(stored(&h, v[1]), (false, true));
    assert_eq!(stored(&h, v[0]), (true, true));
    assert_eq!(h.state().session.history().len(), history + 2);
    manager_change(&mut h, "Manual");
    assert_eq!(stored(&h, v[1]), (true, true));
    h.state_mut().exec("undo", &json!({})).unwrap();
    wait(&mut h);
    assert_eq!(stored(&h, v[1]), (false, true));
    assert_eq!(stored(&h, v[0]), (true, true));
    h.state_mut().exec("redo", &json!({})).unwrap();
    wait(&mut h);
    assert_eq!(stored(&h, v[1]), (true, true));
    manager_change(&mut h, "Automatic");
    assert!(!stored(&h, v[0]).0 && !stored(&h, v[1]).0);
}

#[test]
fn drawing_manager_batch_applies_only_explicit_settings_and_preserves_a_manual_snapshot() {
    let mut h = plans();
    let v = ids(&h, "viewport");
    manager(&mut h, v[0]);
    manager_change(&mut h, "Manual");
    let before = stored(&h, v[0]);
    assert_eq!(before, (true, true));
    let snapshot = |h: &Harness<BimApp>| {
        let Some(Element::Viewport(v)) = h.state().session.model.elements.get(v[0]) else { panic!("no viewport") };
        v.drawing.as_ref().unwrap().data().to_owned()
    };
    let frozen = snapshot(&h);
    h.state_mut().exec("wall", &json!({"points":[[2300,0],[2300,2100]]})).unwrap();
    wait(&mut h);
    let history = h.state().session.history().len();
    choose(&mut h, "Select layout drawings");
    choose(&mut h, "Drawing Settings");
    choose(&mut h, "Automatic");
    choose(&mut h, "Reset");
    choose(&mut h, "OK");
    assert_eq!(h.state().session.history().len(), history);
    manager_change(&mut h, "Store Drawing in Project file");
    assert_eq!(snapshot(&h), frozen);
    assert_eq!(stored(&h, v[0]), before);
    assert_eq!(stored(&h, v[1]), (false, true));
    choose(&mut h, "Drawing Settings");
    choose(&mut h, "Automatic");
    choose(&mut h, "Store Drawing in Project file");
    choose(&mut h, "OK");
    assert_eq!(h.state().session.history().len(), history + 2);
    for id in &v {
        assert_eq!(stored(&h, *id), (false, false));
    }
    h.state_mut().exec("undo", &json!({})).unwrap();
    wait(&mut h);
    assert_eq!(snapshot(&h), frozen);
    assert_eq!(stored(&h, v[0]), before);
    assert_eq!(stored(&h, v[1]), (false, true));
}

#[test]
fn drawing_manager_settings_leave_the_open_view_and_canvas_selection_in_place() {
    let mut h = plans();
    let v = ids(&h, "viewport");
    let wall = ids(&h, "wall")[0];
    let level = ids(&h, "level")[0];
    h.state_mut().open_sheet(Sheet::Plan(level));
    manager(&mut h, v[0]);
    h.state_mut().selection = vec![wall];
    choose(&mut h, "Drawing Settings");
    assert_eq!(h.state().sheet, Sheet::Plan(level));
    assert_eq!(h.state().selection, [wall]);
    choose(&mut h, "Cancel");
    assert_eq!(h.state().selection, [wall]);
}

#[test]
fn drawing_manager_stale_settings_never_apply_to_a_new_revision() {
    let mut h = plans();
    let v = ids(&h, "viewport");
    manager(&mut h, v[0]);
    choose(&mut h, "Drawing Settings");
    choose(&mut h, "Manual");
    h.state_mut().exec("modify", &json!({"id":v[0], "angle":90})).unwrap();
    h.step();
    assert!(h.state().select_title_block.is_none());
    assert!(h.state().status.error);
    assert_eq!(stored(&h, v[0]), (false, false));
}

#[test]
fn drawing_manager_updates_only_the_selected_placement_of_a_changed_view() {
    let mut h = plans();
    let v = ids(&h, "viewport");
    manager(&mut h, v[0]);
    choose(&mut h, "Select layout drawings");
    manager_change(&mut h, "Manual");
    let ink = |h: &Harness<BimApp>, id| {
        let Some(Element::Viewport(v)) = h.state().session.model.elements.get(id) else { panic!("no viewport") };
        v.drawing.as_ref().unwrap().data().to_owned()
    };
    let before = [ink(&h, v[0]), ink(&h, v[1])];
    h.state_mut().exec("wall", &json!({"points":[[2300,0],[2300,2100]]})).unwrap();
    wait(&mut h);
    assert_eq!([ink(&h, v[0]), ink(&h, v[1])], before);
    h.state_mut().open_drawing_selection(&v[..1]);
    wait(&mut h);
    choose(&mut h, "Update Drawings");
    assert_ne!(ink(&h, v[0]), before[0]);
    assert_eq!(ink(&h, v[1]), before[1]);
    h.state_mut().exec("undo", &json!({})).unwrap();
    wait(&mut h);
    assert_eq!([ink(&h, v[0]), ink(&h, v[1])], before);
}

#[test]
fn drawing_manager_discards_a_late_update_after_edit() {
    let mut h = plans();
    let v = ids(&h, "viewport");
    h.state_mut().selection = vec![v[0]];
    assert!(h.state().context_items().iter().flatten().any(|i| i.action == Action::UpdateDrawings && i.enabled));
    h.state_mut().act(Action::UpdateDrawings);
    h.step();
    assert!(h.state().drawing_manager.busy());
    let before = h.state().session.history().len();
    h.state_mut().exec("modify", &json!({"id": v[0], "angle":90})).unwrap();
    h.step();
    assert!(!h.state().drawing_manager.busy());
    assert!(h.state().status.error);
    assert_eq!(h.state().session.history().len(), before + 1);
    assert_eq!(stored(&h, v[0]), (false, false));
}

#[test]
fn drawing_manager_linked_picture_can_use_only_the_file_and_be_stored_again() {
    let path = std::env::temp_dir().join(format!("openarchistudio-ui-drawing-store-{}.png", std::process::id()));
    let view = openarchistudio_core::render::View { angle: 0.0, scale: 1.0, cx: 0.0, cy: 0.0, width: 9, height: 7 };
    let png = openarchistudio_core::render::png(&openarchistudio_core::render::Drawing::new(view)).unwrap();
    std::fs::write(&path, png).unwrap();
    let mut h = app("");
    h.state_mut().image_path(&path, true);
    let id = ids(&h, "image")[0];
    manager(&mut h, id);
    manager_change(&mut h, "Store Drawing in Project file");
    assert_eq!(stored(&h, id), (false, false));
    manager_change(&mut h, "Store Drawing in Project file");
    assert_eq!(stored(&h, id), (false, true));
    choose(&mut h, "Update Drawings");
    assert_eq!(stored(&h, id), (false, true));
    choose(&mut h, "Break Drawing Link");
    assert!(matches!(h.state().session.model.elements.get(id), Some(Element::Image(v)) if v.path.is_none() && !v.external_only));
    h.state_mut().exec("undo", &json!({})).unwrap();
    wait(&mut h);
    assert!(matches!(h.state().session.model.elements.get(id), Some(Element::Image(v)) if v.path.is_some()));
    std::fs::remove_file(path).unwrap();
}
