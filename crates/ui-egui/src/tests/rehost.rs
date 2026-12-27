use super::*;

const MODEL: &str = r#"
@a = wall {"points": [[0,0],[6000,0]]}
@b = wall {"points": [[6000,3000],[0,3000]]}
window {"wall": "@a.ids.0", "offset": 2000, "mark": "KEEP", "flip_facing": true}
"#;

#[test]
fn sill_anchor_palette_sets_the_reference_and_edits_millimetres() {
    let mut h = app(MODEL);
    let id = ids(&h, "window")[0];
    h.state_mut().selection = vec![id];
    h.run();
    let before = field(&h, id, "sill");
    list_field(&h, "Sill Reference").click_accesskit();
    h.run();
    h.get_all_by_label("Level 2").last().unwrap().click_accesskit();
    h.run();
    if egui::Popup::is_any_open(&h.ctx) {
        list_field(&h, "Sill Reference").click_accesskit();
        h.run();
    }
    assert_eq!(field(&h, id, "sill"), before);
    assert_eq!(field(&h, id, "sill_anchor")["level"], json!(h.state().session.model.guid(100001)));
    type_into(&mut h, "Sill Offset (mm)", "-1950,5");
    key(&mut h, Key::Enter);
    assert_eq!(field(&h, id, "sill"), json!(1049.5));
    type_into(&mut h, "Sill Offset (mm)", "bad");
    key(&mut h, Key::Enter);
    assert!(h.state().status.error);
    assert_eq!(field(&h, id, "sill"), json!(1049.5));
    choose(&mut h, "Sill Reference", "Wall Base");
    assert!(field(&h, id, "sill_anchor").is_null());
    assert_eq!(field(&h, id, "sill"), json!(1049.5));
    h.state_mut().exec("undo", &json!({})).unwrap();
    assert_eq!(field(&h, id, "sill_anchor")["offset"], json!(-1950.5));
}

#[test]
fn pick_new_host_is_a_contextual_action_and_one_undo() {
    let mut h = app(MODEL);
    let id = ids(&h, "window")[0];
    let before = field(&h, id, "host");
    h.state_mut().selection = vec![id];
    h.state_mut().tab = Tab::Modify;
    h.run();
    press(&mut h, "Pick New Host");
    click(&mut h, P2(3500.0, 3000.0));
    assert_ne!(field(&h, id, "host"), before, "{:?}", h.state().status);
    assert_eq!(field(&h, id, "mark"), json!("KEEP"));
    assert_eq!(field(&h, id, "flip_facing"), json!(true));
    h.state_mut().exec("undo", &json!({})).unwrap();
    assert_eq!(field(&h, id, "host"), before);
}

fn selected(profile: bool) -> (Harness<'static, BimApp>, Id) {
    let mut h = harness(MODEL, 0.25, profile);
    let id = ids(&h, "window")[0];
    h.state_mut().selection = vec![id];
    h.state_mut().tab = Tab::Modify;
    h.run();
    (h, id)
}

#[test]
fn pick_new_host_hover_cancel_and_invalid_click_leave_the_model_untouched() {
    for profile in [true, false] {
        let (mut h, _) = selected(profile);
        let before = Arc::clone(&h.state().session.model);
        let history = h.state().session.history().len();
        press(&mut h, "Pick New Host");
        hover(&mut h, P2(3500.0, 3000.0));
        assert!(Arc::ptr_eq(&before, &h.state().session.model));
        // Between the two walls there is none to host it.
        click(&mut h, P2(3000.0, 1500.0));
        assert!(Arc::ptr_eq(&before, &h.state().session.model));
        assert!(h.state().status.error);
        key(&mut h, Key::Escape);
        assert_eq!(h.state().tool, Tool::Modify);
        assert!(Arc::ptr_eq(&before, &h.state().session.model));
        assert_eq!(h.state().session.history().len(), history);
    }
}

#[test]
fn pick_new_host_does_not_commit_a_preview_after_another_edit_or_view_change() {
    for change_view in [false, true] {
        let (mut h, id) = selected(true);
        let host = field(&h, id, "host");
        press(&mut h, "Pick New Host");
        hover(&mut h, P2(3500.0, 3000.0));
        if change_view {
            h.state_mut().open_sheet(Sheet::View3D);
            h.run();
            assert_eq!(h.state().tool, Tool::Modify);
        } else {
            h.state_mut().exec("modify", &json!({"id": id, "mark": "NEW"})).unwrap();
            h.run();
            click(&mut h, P2(3500.0, 3000.0));
            assert_eq!(field(&h, id, "mark"), json!("NEW"));
        }
        assert_eq!(field(&h, id, "host"), host);
    }
}

#[test]
fn pick_new_host_is_disabled_outside_plans_or_for_pinned_openings() {
    let (mut h, id) = selected(true);
    assert!(h.state().context_items().iter().flatten().any(|i| i.action == Action::PickNewHost && i.enabled));
    h.state_mut().exec("pin", &json!({"ids": [id]})).unwrap();
    assert!(h.state().context_items().iter().flatten().any(|i| i.action == Action::PickNewHost && !i.enabled));
    h.state_mut().exec("unpin", &json!({"ids": [id]})).unwrap();
    h.state_mut().open_sheet(Sheet::View3D);
    assert!(h.state().context_items().iter().flatten().any(|i| i.action == Action::PickNewHost && !i.enabled));
}

#[test]
fn pick_new_host_cancels_when_the_selection_changes() {
    let (mut h, _) = selected(true);
    press(&mut h, "Pick New Host");
    let before = Arc::clone(&h.state().session.model);
    h.state_mut().selection = ids(&h, "wall");
    h.run();
    assert_eq!(h.state().tool, Tool::Modify);
    assert!(Arc::ptr_eq(&before, &h.state().session.model));
}

#[test]
fn pick_new_host_screenshots() {
    let Ok(folder) = std::env::var("OPENARCHISTUDIO_REHOST_DUMP") else { return };
    std::fs::create_dir_all(&folder).unwrap();
    for (profile, name) in [(true, "compact"), (false, "floating")] {
        for (theme, light_canvas, look) in
            [(egui::Theme::Light, false, "light"), (egui::Theme::Dark, false, "dark"), (egui::Theme::Dark, true, "light-canvas")]
        {
            let (mut h, id) = selected(profile);
            h.set_size(vec2(1600.0, 1000.0));
            h.ctx.set_theme(theme);
            h.state_mut().theme_wanted =
                Some(if theme == egui::Theme::Dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
            h.state_mut().light_canvas = light_canvas;
            h.run();
            let save = |h: &mut Harness<BimApp>, stage: &str| {
                h.run();
                h.render().unwrap().save(std::path::Path::new(&folder).join(format!("{name}-{look}-{stage}.png"))).unwrap();
            };
            save(&mut h, "before");
            press(&mut h, "Pick New Host");
            hover(&mut h, P2(3500.0, 3000.0));
            save(&mut h, "preview");
            click(&mut h, P2(3500.0, 3000.0));
            assert_eq!(field(&h, id, "host"), json!(ids(&h, "wall")[1]));
            save(&mut h, "after");
        }
    }
}

#[test]
fn pick_new_host_preview_and_click_agree_with_a_moved_object_origin() {
    let (mut h, id) = selected(true);
    h.state_mut()
        .exec(
            "object",
            &json!({"name": "Origin window", "category": "window", "types": {"A": {}},
        "parameters": [{"name": "Width", "value": 1200}, {"name": "Height", "value": 1500}],
        "forms": [{"profile": [[-600,-30],[600,-30],[600,30],[-600,30]], "from": 0, "to": 1500}]}),
        )
        .unwrap();
    h.state_mut().exec("modify", &json!({"id": id, "object": "Origin window", "variant": "A"})).unwrap();
    h.state_mut()
        .exec(
            "object",
            &json!({"name": "Origin window", "ref_planes": [
        {"name": "Origin X", "start": [125,0,0], "end": [125,1000,0], "up": [0,0,1000], "defines_origin": true},
        {"name": "Origin Z", "start": [0,0,-100], "end": [1000,0,-100], "up": [0,1000,0], "defines_origin": true}]}),
        )
        .unwrap();
    h.run();
    press(&mut h, "Pick New Host");
    let before = Arc::clone(&h.state().session.model);
    key(&mut h, Key::Space);
    assert!(Arc::ptr_eq(&before, &h.state().session.model), "Space must not change the live opening during rehosting");
    let target = ids(&h, "wall")[1];
    let params = h.state().rehost_params(Some(target), P2(3500.0, 3000.0), 0.0).unwrap();
    assert_eq!(params["offset"], json!(2500.0));
    let preview = h.state().rehost_preview(&params).unwrap();
    let Element::Window(o) = preview.elements.get(id).unwrap() else { panic!("window") };
    assert_eq!(preview.opening_middle(o), (2375.0, 900.0));
    assert_eq!(o.sill, 800.0);
    assert!(o.flip_facing);
    hover(&mut h, P2(3500.0, 3000.0));
    assert!(Arc::ptr_eq(&before, &h.state().session.model));
    click(&mut h, P2(3500.0, 3000.0));
    let Element::Window(committed) = h.state().session.model.elements.get(id).unwrap() else { panic!("window") };
    // Pointer coordinates round through screen f32 pixels; all other fields must match exactly.
    assert!((committed.offset - o.offset).abs() < 0.001);
    let mut expected = o.clone();
    expected.offset = committed.offset;
    assert_eq!(committed, &expected);
    h.state_mut().exec("undo", &json!({})).unwrap();
    assert_eq!(h.state().session.model.elements.get(id), before.elements.get(id));
}
