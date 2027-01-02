use super::*;
use egui_kittest::kittest::NodeT;

#[test]
fn plan_object_menu_keeps_clipboard_and_settings_in_reach_and_activates_the_variant() {
    let mut h = app(&format!("{BOX}\nobject_place {{\"object\":\"oas.table\",\"variant\":\"1200 x 800\",\"at\":[3000,3000]}}"));
    let id = ids(&h, "component")[0];
    h.state_mut().selection = vec![id];
    h.run();
    let at = h.state().screen(P2(3000., 3000.));
    let rows = [
        "Object Settings",
        "Create Similar",
        "Cut to Clipboard",
        "Copy to Clipboard",
        "Paste",
        "Delete",
        "Change position",
        "Clear selection",
    ];
    assert_eq!(offered(&mut h, at, &rows), rows);
    let mut last = 0.;
    for label in rows {
        let rect = h.get_all_by(|n| n.label().is_some_and(|x| x.starts_with(label))).last().unwrap().rect();
        assert!(rect.top() >= last && rect.bottom() <= h.ctx.content_rect().bottom(), "{label} at {rect:?}");
        last = rect.bottom();
    }
    choose_item(&mut h, "Create Similar");
    assert!(matches!(h.state().tool, Tool::Component));
    assert_eq!(h.state().component.as_ref().map(|(key, ty)| (key.as_str(), ty.as_str())), Some(("Table", "1200 x 800")));
    assert_eq!(ids(&h, "component"), [id]);
}

#[test]
fn plan_object_menu_offers_layers_for_the_whole_selection_without_choosing_an_exemplar() {
    let mut h = app(&format!(
        "{BOX}\nobject_place {{\"object\":\"oas.table\",\"at\":[3000,3000]}}\nobject_place {{\"object\":\"oas.table\",\"at\":[5000,3000]}}"
    ));
    let objects = ids(&h, "component");
    h.state_mut().selection = objects.clone();
    h.run();
    let at = h.state().screen(P2(3000., 3000.));
    assert_eq!(offered(&mut h, at, &["Create Similar", "Layers"]), ["Layers"]);
    choose_item(&mut h, "Layers");
    choose_item(&mut h, "Layer Settings");
    assert!(h.state().ac.layers.dialog.is_some());
    assert_eq!(h.state().selection, objects);
}

#[test]
fn object_settings_keep_a_local_size_and_let_the_architect_reset_it() {
    let mut h = wide(
        r#"object_place {"object":"oas.table","variant":"1200 x 800","at":[0,0]}
object_place {"object":"oas.table","variant":"1200 x 800","at":[3000,0]}"#,
    );
    let id = ids(&h, "component")[0];
    h.state_mut().selection = vec![id];
    h.state_mut().resize_in_box("Width", 1500., 0.);
    let width = |h: &Harness<BimApp>| openarchistudio_core::element_json(&h.state().session.model, id)["values"]["Width"].as_f64().unwrap();
    assert_eq!(width(&h), 1500.);
    assert_eq!(h.state().session.model.objects["Table"].types.len(), 3);
    h.state_mut().open_element_settings();
    h.run();
    assert!(h.query_by_label("This object").is_some());
    press(&mut h, "Linked variant");
    assert!(h.query_by_label_contains("Linked objects").is_some());
    press(&mut h, "This object");
    press(&mut h, "Reset parameters");
    press(&mut h, "OK");
    assert_eq!(width(&h), 1200.);
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert_eq!(width(&h), 1500.);

    // A group change updates the inherited size without flattening the
    // individual override. Preview does not commit, and one undo restores both.
    let both = ids(&h, "component");
    let other = both[1];
    h.state_mut().selection = both;
    h.state_mut().open_element_settings();
    h.run();
    choose(&mut h, "Variant", "1600 x 900");
    // The preview runs in the background. Drive its spinner until the result arrives
    // instead of asking press() to wait for all repaints to stop within 32 frames.
    highest(&h, "Preview").unwrap().click();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while h.query_by_label("Transferred parameters").is_none() && std::time::Instant::now() < deadline {
        h.step();
    }
    h.run();
    assert!(h.query_by_label("Transferred parameters").is_some());
    let inherited =
        |h: &Harness<BimApp>| openarchistudio_core::element_json(&h.state().session.model, other)["values"]["Width"].as_f64().unwrap();
    assert_eq!(inherited(&h), 1200.);
    press(&mut h, "Replace");
    assert_eq!((width(&h), inherited(&h)), (1500., 1600.));
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert_eq!((width(&h), inherited(&h)), (1500., 1200.));
}

#[test]
fn import_a_library_folder_from_object_settings_and_undo_the_batch() {
    let mut h = wide(r#"object_place {"object":"oas.table","at":[0,0]}"#);
    let id = ids(&h, "component")[0];
    h.state_mut().session.object_reader = Some(openarchistudio_objects::read_sources);
    h.state_mut().selection = vec![id];
    h.state_mut().open_element_settings();
    h.run();
    press(&mut h, "Folder");
    let tx = crate::dialog::BEGUN.with(|b| b.borrow_mut().pop()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let rail = dir.path().join("Short Rail.xml");
    std::fs::write(
        &rail,
        r#"<Symbol IsPlaceable="true">
        <Parameters><Length Name="A"><Value>1</Value></Length><Length Name="B"><Value>0.3</Value></Length>
            <Length Name="unused"><Value>0.1</Value></Length></Parameters>
        <Script_3D>block A,0.2,0.1</Script_3D>
        <Script_2D>rect2 0,0,A,B</Script_2D>
    </Symbol>"#,
    )
    .unwrap();
    let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/object-library/examples");
    for name in ["door.oas", "transom.oas"] {
        std::fs::copy(examples.join(name), dir.path().join(name)).unwrap();
    }
    tx.send(Some(vec![dir.path().to_owned()])).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    while h.query_by_label("Select All").is_none() && std::time::Instant::now() < deadline {
        h.step();
    }
    h.run();
    press(&mut h, "Short Rail");
    assert!(h.query_by_label("Plan · Editable · Depth, Width").is_some());
    assert!(h.query_by_label("3D · Editable · Width").is_some());
    assert!(h.query_by_label("Parameters · Excluded 1").is_some());
    press(&mut h, "Select All");
    assert!(!h.state().session.model.objects.contains_key("Transom"));
    press(&mut h, "Import · 2");
    assert!(h.state().session.model.objects.contains_key("Transom"));
    assert!(h.state().session.model.objects.contains_key("Flush Door"));
    assert!(!h.state().session.model.objects.contains_key("Short Rail"));
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert!(!h.state().session.model.objects.contains_key("Transom"));
    assert!(!h.state().session.model.objects.contains_key("Flush Door"));
}

#[test]
fn a_library_of_many_parts_is_listed_and_the_chosen_ones_read_and_brought_in() {
    // Keep the first preview in flight until the controls have been checked.
    static PREVIEW: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let hold = PREVIEW.lock().unwrap();
    let mut h = wide(r#"object_place {"object":"oas.table","at":[0,0]}"#);
    h.state_mut().session.object_reader = Some(|paths, settings, cancel| {
        if settings.get("guids").is_some() {
            drop(PREVIEW.lock().unwrap());
        }
        openarchistudio_objects::read_sources(paths, settings, cancel)
    });
    h.state_mut().selection = vec![ids(&h, "component")[0]];
    h.state_mut().open_element_settings();
    h.run();
    press(&mut h, "Folder");
    let tx = crate::dialog::BEGUN.with(|b| b.borrow_mut().pop()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    for i in 0..60 {
        // One of them has a script nothing reads.
        let script = if i == 7 { "nonsense" } else { "block A,0.2,0.1" };
        let part = format!(
            r#"<Symbol IsPlaceable="true" MainGUID="0D7F1A2B-0000-4000-8000-{i:012}"><Parameters><Length Name="A"><Value>1</Value></Length>
            </Parameters><Script_3D>{script}</Script_3D></Symbol>"#
        );
        std::fs::write(dir.path().join(format!("Rail {i:02}.xml")), part).unwrap();
    }
    tx.send(Some(vec![dir.path().to_owned()])).unwrap();
    let wait = |h: &mut Harness<BimApp>, stage: &str, done: &dyn Fn(&Harness<BimApp>) -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !done(h) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(2));
            h.step();
        }
        assert!(done(h), "timed out waiting for {stage}");
    };
    wait(&mut h, "the library list", &|h| h.query_by_label("Select All").is_some());
    let objects = h.state().session.model.objects.len();
    // The one looked at is read, the others are names still.
    // Clicked without waiting for the window to settle: it doesn't while a spinner turns.
    let click = |h: &mut Harness<BimApp>, label: &str| {
        h.get_by_label(label).click();
        h.run_steps(2);
    };
    // The modal changes size when the list replaces its initial spinner.
    h.run_steps(5);
    click(&mut h, "Select All");
    let disabled = h.get_by_label("Import · 60").accesskit_node().is_disabled();
    drop(hold);
    assert!(disabled, "the preview still owns the reader");
    // Let each read finish before the next click. Completing the first preview can move the controls,
    // and its badge alone does not mean the row we click next has been read.
    wait(&mut h, "the initial preview", &|h| h.query_by_label("Ready to import · 1").is_some());
    h.run_steps(5);
    click(&mut h, "Clear selection");
    click(&mut h, "Rail 03");
    wait(&mut h, "the Rail 03 preview", &|h| h.query_by_label("Ready to import · 2").is_some());
    h.run_steps(5);
    assert!(h.query_all_by_label("Ready to import").count() > 0);
    assert!(h.query_all_by_label("Not read yet").count() > 0);
    assert_eq!(h.state().session.model.objects.len(), objects);
    click(&mut h, "Select All");
    wait(&mut h, "the import button", &|h| h.query_by_label("Import · 60").is_some_and(|button| !button.accesskit_node().is_disabled()));
    click(&mut h, "Import · 60");
    wait(&mut h, "the 59 valid parts", &|h| h.state().session.model.objects.len() == objects + 59);
    assert!(h.state().session.model.objects.contains_key("Rail 59") && !h.state().session.model.objects.contains_key("Rail 07"));
    // The one that isn't ready stays on the list.
    h.run();
    let listed: Vec<String> = h
        .query_all_by(|n| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("Rail ")))
        .filter_map(|n| n.accesskit_node().label())
        .collect();
    assert_eq!(listed, ["Rail 07.xml"]);
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert_eq!(h.state().session.model.objects.len(), objects);
}

#[test]
fn plan_grips_edit_one_placement_in_one_undo_and_escape_cancels_the_preview() {
    let mut h = wide(
        r#"object_place {"object":"oas.studio-table","variant":"1400 × 700","at":[0,0]}
object_place {"object":"oas.studio-table","variant":"1400 × 700","at":[3000,0]}"#,
    );
    let tables = ids(&h, "component");
    let id = tables[0];
    h.state_mut().selection = vec![id];
    h.run();
    let before = h.state().session.model.to_json().unwrap();
    let a = h.state().screen(P2(700., 0.));
    let b = h.state().screen(P2(950., 0.));
    h.hover_at(a);
    h.run();
    h.event(button(a, true));
    h.run();
    h.hover_at(b);
    h.run();
    assert_eq!(h.state().session.model.to_json().unwrap(), before);
    key(&mut h, Key::Escape);
    h.event(button(b, false));
    h.run();
    assert_eq!(h.state().session.model.to_json().unwrap(), before);
    assert_eq!(h.state().selection, [id]);
    drag(&mut h, P2(700., 0.), P2(950., 0.));
    let model = &h.state().session.model;
    assert_eq!(openarchistudio_core::element_json(model, id)["values"]["Width"].as_f64(), Some(1900.));
    assert_eq!(openarchistudio_core::element_json(model, tables[1])["values"]["Width"].as_f64(), Some(1400.));
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert_eq!(h.state().session.model.to_json().unwrap(), before);
}

#[test]
fn plan_grips_resize_a_window_without_moving_the_opposite_jamb_or_its_neighbour() {
    let mut h = wide(
        r#"wall {"points":[[0,0],[6800,0]],"height":3500}
object_place {"object":"oas.transom-window","variant":"1500 × 1700","at":[2400,0],"flip_hand":true}
object_place {"object":"oas.transom-window","variant":"1500 × 1700","at":[4300,0]}"#,
    );
    let windows = ids(&h, "window");
    let id = windows[0];
    h.state_mut().selection = vec![id];
    h.run();
    let before = h.state().session.model.to_json().unwrap();
    let handles = h.state().session.model.object_plan_grips(id);
    assert_eq!(handles.len(), 2);
    assert_eq!(handles[1].max, 1900.);
    drag(&mut h, P2(3150., 0.), P2(3350., 0.));
    let m = &h.state().session.model;
    let handles = m.object_plan_grips(id);
    assert_eq!(handles[1].value, 1700.);
    assert!((handles[0].at - P2(1650., 0.)).length() < 1e-6);
    assert!((handles[1].at - P2(3350., 0.)).length() < 1e-6);
    assert_eq!(m.object_plan_grips(windows[1])[0].value, 1500.);
    // At contact the opposite jamb can still move away from the neighbour.
    drag(&mut h, P2(3350., 0.), P2(4000., 0.));
    let m = &h.state().session.model;
    assert_eq!(m.object_plan_grips(id)[1].value, 1900.);
    let fixed = m.object_plan_grips(id)[1].at;
    assert!((fixed - P2(3550., 0.)).length() < 1e-6);
    drag(&mut h, P2(1650., 0.), P2(1550., 0.));
    let m = &h.state().session.model;
    assert_eq!(m.object_plan_grips(id)[0].value, 2000.);
    assert!((m.object_plan_grips(id)[1].at - fixed).length() < 1e-6);
    assert_eq!(m.object_plan_grips(windows[1])[0].value, 1500.);
    assert!((m.object_plan_grips(windows[1])[0].at - fixed).length() < 1e-6);
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert_eq!(h.state().session.model.object_plan_grips(id)[1].value, 1900.);
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert_eq!(h.state().session.model.object_plan_grips(id)[1].value, 1700.);
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert_eq!(h.state().session.model.to_json().unwrap(), before);
}

#[test]
fn plan_grips_infer_only_a_live_centred_opening_width_and_restore_local_sizes_on_undo() {
    let mut h = wide(
        r#"object {"name":"Strip pane","library_id":"local.strip-pane","category":"window","types":{"Base":{}},"parameters":[{"name":"ClearSpan","value":960,"instance":true,"input":{"id":"span","min":500,"max":1800,"locked":"Fixed"}},{"name":"Fixed","kind":"yesno","instance":true,"value":false},{"name":"Width","formula":"ClearSpan"},{"name":"Height","value":1200}],"forms":[{"plane":"xz","profile":[["-(Width) / 2",0],["Width / 2",0],["Width / 2","Height"],["-(Width) / 2","Height"]],"from":-30,"to":30}]}
object {"name":"Store door","library_id":"local.store-door","category":"door","types":{"Base":{}},"parameters":[{"name":"Width","value":850},{"name":"Height","value":2100}],"forms":[{"plane":"xz","profile":[["-(Width) / 2",0],["Width / 2",0],["Width / 2","Height"],["-(Width) / 2","Height"]],"from":-35,"to":35}]}
object {"name":"Fixed pane","library_id":"local.fixed-pane","category":"window","types":{"Base":{}},"parameters":[{"name":"Width","formula":"900"},{"name":"Height","formula":"1200"},{"name":"Trim","value":45,"input":{"id":"trim","role":"width"}}],"forms":[{"plane":"xz","profile":[[-450,0],[450,0],[450,1200],[-450,1200]],"from":0,"to":"Trim"}]}
wall {"points":[[0,0],[12000,0]],"height":3500}
object_place {"object":"local.strip-pane","at":[1500,0],"values":{"ClearSpan":1200}}
object_place {"object":"local.strip-pane","at":[4500,0],"values":{"Fixed":true}}
object_place {"object":"local.fixed-pane","at":[7500,0]}
object_place {"object":"local.store-door","at":[10500,0],"flip_hand":true,"flip_facing":true,"values":{"Width":950}}"#,
    );
    let windows = ids(&h, "window");
    let door = ids(&h, "door")[0];
    let model = Arc::clone(&h.state().session.model);
    for &id in &windows[1..] {
        let (key, _) = model.elements.get(id).unwrap().object_ref().unwrap();
        assert!(model.object_plan_grips(id).is_empty());
        assert!(!h.state_mut().editable_dimension(&model, id, &model.objects[key], "Width"));
    }
    for (id, input, value) in [(windows[0], "span", 1200.), (door, "Width", 950.)] {
        h.state_mut().selection = vec![id];
        h.run();
        let before = h.state().session.model.to_json().unwrap();
        let handles = h.state().session.model.object_plan_grips(id);
        assert_eq!(handles.len(), 2);
        for side in [0, 1] {
            let handle = &handles[side];
            assert!(!handle.centered);
            assert_eq!(handle.input, input);
            assert_eq!(handle.value, value);
            if id == windows[0] {
                assert_eq!(handle.preview(handle.outward * 900.).0, 1800.);
            }
            let to = handle.at + handle.outward * 100.;
            let fixed = handles[1 - side].at;
            assert_eq!(handle.preview(to - handle.at), (value + 100., to, fixed));
            drag(&mut h, handle.at, to);
            let m = &h.state().session.model;
            let e = m.elements.get(id).unwrap();
            assert_eq!(m.opening_type(e).unwrap().width, value + 100.);
            let (back, skipped) = openarchistudio_core::model::Model::read(&m.to_archive_json().unwrap()).unwrap();
            assert!(skipped.is_empty());
            let new = back.object_plan_grips(id);
            assert_eq!(new[0].value, value + 100.);
            assert_eq!(new[side].at, to);
            assert_eq!(new[1 - side].at, fixed);
            h.state_mut().session.execute("undo", &json!({})).unwrap();
            assert_eq!(h.state().session.model.to_json().unwrap(), before);
            h.run();
        }
    }
}

#[test]
fn placement_size_exposes_the_lengths_that_drive_calculated_dimensions_once() {
    let mut h = wide(
        r#"object {"name":"Brace","library_id":"local.brace","category":"generic","types":{"Base":{}},"parameters":[{"name":"Reach","value":700},{"name":"Flange","value":50},{"name":"Width","formula":"Reach*0.8"},{"name":"Depth","formula":"2*Flange"},{"name":"Height","formula":"Reach*0.6"}],"forms":[{"profile":[[0,0],["Width",0],["Width","Depth"],[0,"Depth"]],"to":"Height"}]}
object_place {"object":"local.brace","at":[0,0]}
object_place {"object":"local.brace","at":[3000,0]}"#,
    );
    let placed = ids(&h, "component");
    h.state_mut().selection = vec![placed[0]];
    h.run();
    h.state_mut().placement_action(crate::objects::QuickAction::Size);
    h.run();
    assert!(h.query_by_role_and_label(Role::SpinButton, "Width").is_none());
    type_role(&mut h, Role::SpinButton, "Reach", "900");
    type_role(&mut h, Role::SpinButton, "Flange", "75");
    press(&mut h, "OK");
    for (id, dims) in [(placed[0], [720., 150., 540.]), (placed[1], [560., 100., 420.])] {
        let values = element_json(&h.state().session.model, id);
        assert_eq!(["Width", "Depth", "Height"].map(|k| values["values"][k].as_f64().unwrap()), dims);
    }
}

#[test]
fn placement_size_keeps_the_drivers_of_other_axes_beside_a_direct_length() {
    let mut h = wide(
        r#"object {"name":"Divider","library_id":"local.divider","category":"generic","types":{"Base":{}},"parameters":[{"name":"Core","value":620},{"name":"Side","value":30},{"name":"Run","value":220},{"name":"Border","formula":"2*Side"},{"name":"Width","formula":"Core+Border"},{"name":"Depth","formula":"Run"},{"name":"Height","formula":"Core+Side"}],"forms":[{"profile":[[0,0],["Width",0],["Width","Depth"],[0,"Depth"]],"to":"Height"}]}
object_place {"object":"local.divider","at":[0,0]}
object_place {"object":"local.divider","at":[3000,0]}"#,
    );
    let placed = ids(&h, "component");
    h.state_mut().selection = vec![placed[0]];
    h.run();
    h.state_mut().placement_action(crate::objects::QuickAction::Size);
    h.run();
    type_role(&mut h, Role::SpinButton, "Core", "700");
    type_role(&mut h, Role::SpinButton, "Side", "40");
    type_role(&mut h, Role::SpinButton, "Depth", "240");
    press(&mut h, "OK");
    for (id, dims) in [(placed[0], [780., 240., 740.]), (placed[1], [680., 220., 650.])] {
        let values = element_json(&h.state().session.model, id);
        assert_eq!(["Width", "Depth", "Height"].map(|k| values["values"][k].as_f64().unwrap()), dims);
    }
}

#[test]
fn placement_size_offers_the_working_lengths_alongside_a_locked_schedule_size() {
    let mut h = wide(
        r#"object {"name":"Post","library_id":"local.post","category":"generic","types":{"Base":{}},"parameters":[{"name":"Width","value":300,"input":{"id":"Width","locked":1}},{"name":"Foot","value":220},{"name":"Rise","value":850}],"forms":[{"profile":[[0,0],["Foot",0],["Foot","Foot"],[0,"Foot"]],"to":"Rise"}]}
object_place {"object":"local.post","at":[0,0]}
object_place {"object":"local.post","at":[3000,0]}"#,
    );
    let posts = ids(&h, "component");
    h.state_mut().selection = vec![posts[0]];
    h.run();
    h.state_mut().placement_action(crate::objects::QuickAction::Size);
    h.run();
    type_role(&mut h, Role::SpinButton, "Foot", "260");
    type_role(&mut h, Role::SpinButton, "Rise", "950");
    press(&mut h, "OK");
    for (id, dims) in [(posts[0], [300., 260., 950.]), (posts[1], [300., 220., 850.])] {
        let values = element_json(&h.state().session.model, id);
        assert_eq!(["Width", "Foot", "Rise"].map(|k| values["values"][k].as_f64().unwrap()), dims);
    }
}

#[test]
fn placement_size_in_3d_follows_furniture_roles_and_preserves_a_fixed_height() {
    let mut h = wide(
        r#"object {"name":"Hall bench","library_id":"local.bench","category":"generic","types":{"Base":{}},"parameters":[{"name":"Width","value":450,"instance":true,"input":{"id":"reach","role":"depth"}},{"name":"Depth","value":1100,"input":{"id":"span","role":"width"}},{"name":"Height","formula":"500"}],"forms":[{"profile":[[0,0],["Depth",0],["Depth","Width"],[0,"Width"]],"to":"Height"}]}
object_place {"object":"local.bench","at":[0,0],"values":{"Depth":1300,"Width":480}}
object_place {"object":"local.bench","at":[3000,0]}"#,
    );
    shortcut(&mut h, "3D");
    let benches = ids(&h, "component");
    let id = benches[0];
    h.state_mut().selection = vec![id];
    h.run();
    let before = h.state().session.model.to_json().unwrap();
    assert!(h.state().session.model.object_plan_grips(id).is_empty(), "the library gives no origin for a plan grip");
    h.state_mut().placement_action(crate::objects::QuickAction::Size);
    h.run();
    assert!(h.query_by_role_and_label(Role::SpinButton, "Height").is_none());
    type_role(&mut h, Role::SpinButton, "Width", "1450");
    type_role(&mut h, Role::SpinButton, "Depth", "520");
    press(&mut h, "OK");
    let m = &h.state().session.model;
    for (key, span, reach) in [(id, 1450., 520.), (benches[1], 1100., 450.)] {
        let v = element_json(m, key);
        assert_eq!(v["values"]["Depth"].as_f64(), Some(span));
        assert_eq!(v["values"]["Width"].as_f64(), Some(reach));
        assert_eq!(v["values"]["Height"].as_f64(), Some(500.));
    }
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert_eq!(h.state().session.model.to_json().unwrap(), before);
}

#[test]
fn placement_size_menu_keeps_the_wall_and_neighbour_on_plan_and_in_3d() {
    let mut h = wide(
        r#"wall {"points":[[0,0],[7200,0]],"height":3600}
object_place {"object":"oas.transom-window","variant":"1500 × 1700","at":[2400,0]}
object_place {"object":"oas.transom-window","variant":"1500 × 1700","at":[4800,0]}"#,
    );
    let windows = ids(&h, "window");
    let id = windows[0];
    for in_3d in [false, true] {
        if in_3d {
            shortcut(&mut h, "3D");
        }
        h.state_mut().selection = vec![id];
        h.run();
        let before = h.state().session.model.to_json().unwrap();
        let at = if in_3d { h.state().screen3([2400., 0., 1600.]) } else { h.state().screen(P2(2400., 0.)) };
        assert_eq!(offered(&mut h, at, &["Size"]), ["Size"]);
        choose_item(&mut h, "Size");
        let history = h.state().session.history().len();
        let value = |h: &Harness<BimApp>, name: &str| h.get_by_role_and_label(Role::SpinButton, name).accesskit_node().numeric_value();
        assert_eq!((value(&h, "Width"), value(&h, "Height")), (Some(1500.), Some(1700.)));
        type_role(&mut h, Role::SpinButton, "Width", "1600");
        type_role(&mut h, Role::SpinButton, "Height", "1800");
        assert_eq!((value(&h, "Width"), value(&h, "Height")), (Some(1600.), Some(1800.)), "pending sizes in 3D={in_3d}");
        assert_eq!(h.state().session.history().len(), history);
        press(&mut h, "OK");
        assert!(h.state().ac.objects.dialog.is_none(), "size dialog stayed open in 3D={in_3d}: {}", names(&h));
        assert_eq!(h.state().session.history().len(), history + 1, "size transaction in 3D={in_3d}");
        let m = &h.state().session.model;
        let a = m.elements.get(id).unwrap();
        let b = m.elements.get(windows[1]).unwrap();
        let (Some(size), Some(other)) = (m.opening_type(a), m.opening_type(b)) else { panic!() };
        assert_eq!((size.width, size.height, other.width, other.height), (1600., 1800., 1500., 1700.), "3D={in_3d}, {:?}", a.params());
        assert_eq!(a.object_ref(), b.object_ref());
        assert!(matches!((a, b), (Element::Window(a), Element::Window(b)) if a.host == b.host && a.offset == 2400.));
        h.state_mut().session.execute("undo", &json!({})).unwrap();
        assert_eq!(h.state().session.model.to_json().unwrap(), before);
    }
}

#[test]
fn placement_actions_in_3d_follow_the_opening_axes_and_start_a_hosted_move() {
    use crate::objects::QuickAction::*;
    let mut h = wide(
        r#"wall {"points":[[0,0],[7500,0]],"height":3700}
object_place {"object":"oas.single-door","at":[1400,0]}
object_place {"object":"oas.fixed-window","at":[4700,0]}"#,
    );
    shortcut(&mut h, "3D");
    for id in [ids(&h, "door")[0], ids(&h, "window")[0]] {
        h.state_mut().selection = vec![id];
        h.run();
        let opening = |h: &Harness<BimApp>| match h.state().session.model.elements.get(id).unwrap() {
            Element::Window(o) | Element::Door(o) => (o.host, o.offset, o.sill, o.flip_hand, o.flip_facing),
            _ => panic!(),
        };
        let (host, at, z, hand, facing) = opening(&h);
        assert_eq!(h.state().placement_actions(), [Move, Size, Resize, Mirror, Reverse, Turn(180)]);
        for (action, x, y) in [(Mirror, !hand, facing), (Reverse, hand, !facing), (Turn(180), !hand, !facing)] {
            h.state_mut().placement_action(action);
            assert_eq!(opening(&h), (host, at, z, x, y));
            h.state_mut().session.execute("undo", &json!({})).unwrap();
            assert_eq!(opening(&h), (host, at, z, hand, facing));
        }
        h.state_mut().placement_action(Move);
        assert!(h.state().orbit.placement_drag_active());
        h.state_mut().orbit.cancel_placement_drag();
    }
}

#[test]
fn dimensions_follow_input_roles_when_an_author_changes_the_names() {
    let mut h = wide(
        r#"object {"name":"Span worktop","library_id":"local.worktop","types":{"Base":{}},"parameters":[{"name":"Width","kind":"length","value":30,"input":{"id":"gauge","role":"thickness"}},{"name":"Span","kind":"length","value":900,"input":{"id":"span","role":"width"}},{"name":"Reach","kind":"length","value":500,"instance":true,"input":{"id":"reach","role":"depth"}}],"forms":[{"profile":[[0,0],["Span",0],["Span","Reach"],[0,"Reach"]],"to":"Width"}]}
object_place {"object":"local.worktop","at":[0,0]}"#,
    );
    let id = ids(&h, "component")[0];
    h.state_mut().selection = vec![id];
    h.state_mut().resize_in_box("Width", 1250., 0.);
    h.state_mut().resize_in_box("Depth", 700., 0.);
    let values = |h: &Harness<BimApp>| openarchistudio_core::element_json(&h.state().session.model, id)["values"].clone();
    assert_eq!(values(&h)["Width"].as_f64(), Some(30.));
    assert_eq!(values(&h)["Span"].as_f64(), Some(1250.));
    assert_eq!(values(&h)["Reach"].as_f64(), Some(700.));
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert_eq!(values(&h)["Span"].as_f64(), Some(1250.));
    assert_eq!(values(&h)["Reach"].as_f64(), Some(500.));
}

#[test]
fn create_a_shelf_from_the_visual_template_and_round_trip_its_source() {
    let mut h = wide(r#"object_place {"object":"oas.table","at":[0,0]}"#);
    h.state_mut().session.object_reader = Some(openarchistudio_objects::read_sources);
    let id = ids(&h, "component")[0];
    h.state_mut().selection = vec![id];
    h.state_mut().open_element_settings();
    h.run();
    press(&mut h, "Create object…");
    press(&mut h, "Source");
    press(&mut h, "Parameters");
    press(&mut h, "Create");
    let f = &h.state().session.model.objects["Wall Shelf 1"];
    assert!(f.library_id.starts_with("project."));
    assert_eq!(f.forms.len(), 1);
    assert_eq!(f.types.len(), 2);
    assert_eq!(f.parameters.iter().filter_map(|p| p.input.as_ref()?.grip).count(), 2);
    assert_eq!(h.state().session.model.elements.get(id).unwrap().object_ref().unwrap().0, "Table");
    // Export the new object selected by Create, not the table that opened the dialog.
    let shelf = f.clone();
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("Studio shelf.oaslib");
    press(&mut h, "Export");
    let tx = crate::dialog::BEGUN.with(|b| b.borrow_mut().pop()).expect("export destination");
    tx.send(Some(vec![package.clone()])).unwrap();
    h.run();
    assert!(package.is_file(), "{}", h.state().status.text);
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert!(!h.state().session.model.objects.contains_key("Wall Shelf 1"));

    let mut other = Session::new();
    other.object_reader = Some(openarchistudio_objects::read_sources);
    let installed = other.execute("library_import", &json!({"paths":[package]})).unwrap();
    assert_eq!(installed["loaded"], json!(["Wall Shelf 1"]));
    dir.close().unwrap();
    let placed = other.execute("object_place", &json!({"object":shelf.library_id,"at":[0,0],"values":{"width":1450}})).unwrap();
    let id = placed["id"].as_u64().unwrap();
    let (back, skipped) = openarchistudio_core::model::Model::read(&other.model.to_archive_json().unwrap()).unwrap();
    assert!(skipped.is_empty());
    assert_eq!(back.objects["Wall Shelf 1"], shelf);
    assert_eq!(back.guid(id), other.model.guid(id));
    assert_eq!(openarchistudio_core::element_json(&back, id)["values"]["Width"], 1450.);
}
