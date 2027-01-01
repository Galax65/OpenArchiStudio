use super::*;
use openarchistudio_core::model::Opening;

const WALL: &str = include_str!("window_drag.script");

fn opening(m: &openarchistudio_core::model::Model, id: Id) -> Opening {
    let Some(Element::Window(w)) = m.elements.get(id) else { panic!("window {id} missing") };
    w.clone()
}

fn capture(h: &mut Harness<BimApp>, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.run();
    h.event(button(from, true));
    h.run();
    h.hover_at(to);
    h.run();
    assert!(h.state().orbit.placement_drag_active(), "window body took the primary drag");
}

#[test]
fn hosted_window_drag_moves_the_cut_and_commits_once() {
    let mut h = app(WALL);
    press(&mut h, "3D View");
    let id = ids(&h, "window")[0];
    let wall = ids(&h, "wall")[0];
    let from = h.state().screen3([2000.0, 0.0, 1500.0]);
    let to = h.state().screen3([3600.0, 0.0, 1850.0]);
    click_at(&mut h, from);
    assert_eq!(h.state().selection, [id]);
    let base = Arc::clone(&h.state().session.model);
    let original = opening(&base, id);
    let guid = base.elements.guid(id);
    let history: Vec<String> = h.state().session.history().into_iter().map(str::to_owned).collect();
    let camera = h.state().orbit.camera.unwrap();
    capture(&mut h, from, to);
    assert!(h.state().orbit.shows(&base), "the preview of this project is on screen");
    let (trial, scene) = h.state().orbit.scene.as_ref().unwrap();
    let moved = opening(trial, id);
    assert!((moved.offset - 3600.0).abs() <= 1.0 && (moved.sill - 1250.0).abs() <= 1.0, "{moved:?}");
    assert_eq!(moved, Opening { offset: moved.offset, sill: moved.sill, ..original.clone() });
    let image = scene.render(&camera, &[]);
    for (q, expected) in [([2000.0, 0.0, 1500.0], wall), ([3600.0, 0.0, 1850.0], id)] {
        let (x, y, _) = camera.project(q);
        assert_eq!(image.pick(x, y), Some(expected));
    }
    assert!(Arc::ptr_eq(&base, &h.state().session.model));
    assert_eq!(h.state().session.history(), history);
    h.event(button(to, false));
    h.run();
    assert_eq!(opening(&h.state().session.model, id), moved);
    assert_eq!(h.state().orbit.camera, Some(camera));
    assert_eq!(h.state().session.history().len(), history.len() + 1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(opening(&h.state().session.model, id), original);
    press(&mut h, "Redo");
    assert_eq!(opening(&h.state().session.model, id), moved);
    let path = std::env::temp_dir().join(format!("window-drag-{}.arch", std::process::id()));
    assert!(h.state_mut().save_to(&path));
    assert!(h.state_mut().open_path(&path));
    assert_eq!(h.state().session.model.elements.guid(id), guid);
    assert_eq!(opening(&h.state().session.model, id), moved);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn hosted_window_drag_shift_escape_and_invalid_release() {
    let mut h = app(WALL);
    press(&mut h, "3D View");
    let id = ids(&h, "window")[0];
    let at = |h: &Harness<BimApp>, x, z| h.state().screen3([x, 0.0, z]);
    let from = at(&h, 2000.0, 1500.0);
    let to = at(&h, 3300.0, 1900.0);
    click_at(&mut h, from);
    let base = Arc::clone(&h.state().session.model);
    let n = h.state().session.history().len();
    capture(&mut h, from, to);
    h.event(Event::ModifiersChanged(Modifiers::SHIFT));
    h.run();
    let w = opening(&h.state().orbit.scene.as_ref().unwrap().0, id);
    assert_eq!(w.sill, 900.0);
    assert!((w.offset - 3300.0).abs() <= 1.0);
    h.key_press_modifiers(Modifiers::SHIFT, Key::Escape);
    h.run();
    h.event(button(to, false));
    h.run();
    assert!(!h.state().orbit.placement_drag_active());
    assert!(Arc::ptr_eq(&base, &h.state().session.model));
    assert_eq!(h.state().selection, [id]);
    h.event(Event::ModifiersChanged(Modifiers::SHIFT));
    capture(&mut h, from, to);
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::SHIFT });
    h.run();
    assert_eq!(opening(&h.state().session.model, id), w);
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run();
    let now = Arc::clone(&h.state().session.model);
    let from = at(&h, w.offset, 1500.0);
    // The existing door still blocks an overlapping cut.
    {
        let to = at(&h, 6200., 1500.);
        capture(&mut h, from, to);
        assert!(h.state().status.error, "{}", h.state().status.text);
        h.event(button(to, false));
        h.run();
        assert!(Arc::ptr_eq(&now, &h.state().session.model));
        assert_eq!(h.state().session.history().len(), n + 1);
    }
    // Crossing the end or the base leaves the insert at its new position.
    let to = at(&h, 90., 400.);
    capture(&mut h, from, to);
    h.event(button(to, false));
    h.run();
    let moved = opening(&h.state().session.model, id);
    assert!((moved.offset - 90.).abs() < 2. && moved.sill < 0., "{moved:?}");
    assert_eq!(h.state().session.history().len(), n + 2);
}

#[test]
fn a_quick_shift_drag_places_the_window_at_its_original_sill() {
    let mut h = app_at(WALL, 0.016);
    press(&mut h, "3D View");
    let id = ids(&h, "window")[0];
    let from = h.state().screen3([2000.0, 0.0, 1500.0]);
    let to = h.state().screen3([3200.0, 0.0, 1800.0]);
    click_at(&mut h, from);
    let held = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::SHIFT };
    deliver(&mut h, vec![Event::ModifiersChanged(Modifiers::SHIFT), held(from, true)]);
    deliver(&mut h, vec![Event::PointerMoved(to)]);
    assert!(h.state().orbit.placement_drag_active());
    deliver(&mut h, vec![held(to, false), Event::ModifiersChanged(Modifiers::NONE)]);
    let placed = opening(&h.state().session.model, id);
    assert!((placed.offset - 3200.0).abs() < 2.0, "{placed:?}");
    assert_eq!(placed.sill, 900.0);
}

fn with_library_window() -> Harness<'static, BimApp> {
    let mut h = app(&WALL.replace("window {", r#"window {"object":"Fixed Window","variant":"1200 x 1500","#));
    press(&mut h, "3D View");
    let from = h.state().screen3([2000., 0., 1500.]);
    click_at(&mut h, from);
    assert_eq!(h.state().selection, ids(&h, "window"));
    h
}

#[test]
fn nominal_size_controls_drive_the_size_menu_and_handles_with_hidden_rows() {
    use openarchistudio_core::object::InputRole;
    let mut h = wide(
        r#"object {"name":"Light pane","library_id":"local.light-pane","category":"window","types":{"Base":{}},"parameters":[{"name":"Width","value":1200,"input":{"id":"a","min":600,"hidden":"1","controls":[{"page":0}],"locked":"Fixed"}},{"name":"Height","value":1500,"input":{"id":"b","min":500,"hidden":"1","controls":[{"page":0}],"locked":"Fixed"}},{"name":"Fixed","kind":"yesno","value":false,"instance":true},{"name":"Trim","value":35,"input":{"id":"trim","hidden":"1"}}],"forms":[{"plane":"xz","profile":[["-Width / 2",0],["Width / 2",0],["Width / 2","Height"],["-Width / 2","Height"]],"from":"-Trim","to":"Trim"}]}
wall {"points":[[0,0],[7200,0]],"height":3600}
object_place {"object":"local.light-pane","at":[2400,0]}
object_place {"object":"local.light-pane","at":[4800,0],"values":{"Fixed":true}}"#,
    );
    let windows = ids(&h, "window");
    let (id, locked) = (windows[0], windows[1]);
    h.state_mut().selection = vec![id];
    h.run();
    let model = &h.state().session.model;
    assert!(model.input_rows(&[id]).hidden.contains("Trim"));
    assert!(model.object_plan_grips(locked).is_empty());
    assert!(model.opening_grip(locked, InputRole::Height).is_none());
    let at = h.state().screen(P2(2400., 0.));
    assert_eq!(offered(&mut h, at, &["Size"]), ["Size"]);
    choose_item(&mut h, "Size");
    type_role(&mut h, Role::SpinButton, "Width", "1400");
    type_role(&mut h, Role::SpinButton, "Height", "1600");
    press(&mut h, "OK");
    let model = &h.state().session.model;
    let size = model.opening_type(model.elements.get(id).unwrap()).unwrap();
    assert_eq!((size.width, size.height), (1400., 1600.));
    let handles = model.object_plan_grips(id);
    assert_eq!(handles.len(), 2);
    assert_eq!((handles[1].input.as_str(), handles[1].min), ("a", 600.));
    let at = handles[1].at;
    drag(&mut h, at, at + handles[1].outward * 100.);
    assert_eq!(h.state().session.model.object_plan_grips(id)[1].value, 1500.);

    shortcut(&mut h, "3D");
    h.state_mut().selection = vec![id];
    h.run();
    let base = Arc::clone(&h.state().session.model);
    let frame = base.opening_placement(&opening(&base, id)).unwrap();
    let point = |height: f64| std::array::from_fn(|i| frame.origin[i] + height * frame.axes[2][i]);
    let from = h.state().screen3(point(1600.));
    let to = h.state().screen3(point(1700.));
    let grip = base.opening_grip(id, InputRole::Height).unwrap();
    assert_eq!((grip.input.as_str(), grip.min), ("b", 500.));
    h.state_mut().placement_action(crate::objects::QuickAction::Resize);
    h.run();
    deliver(&mut h, vec![button(from, true)]);
    deliver(&mut h, vec![Event::PointerMoved(to)]);
    assert!(h.state().orbit.placement_drag_active());
    deliver(&mut h, vec![button(to, false)]);
    let model = &h.state().session.model;
    let size = model.opening_type(model.elements.get(id).unwrap()).unwrap();
    assert_eq!(size.width, 1500.);
    assert!((size.height - 1700.).abs() < 2.);
    let other = model.opening_type(model.elements.get(locked).unwrap()).unwrap();
    assert_eq!((other.width, other.height), (1200., 1500.));
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert_eq!(opening(&h.state().session.model, id), opening(&base, id));
}

#[test]
fn opening_panel_switches_from_a_corner_move_to_width_or_height_without_moving_the_sill() {
    let mut h = with_library_window();
    let id = ids(&h, "window")[0];
    let base = Arc::clone(&h.state().session.model);
    let original = opening(&base, id);
    let size = base.opening_type(base.elements.get(id).unwrap()).unwrap();
    let frame = base.opening_placement(&original).unwrap();
    let corner = |dx: f64, dz: f64| {
        std::array::from_fn(|i| frame.origin[i] - (size.width / 2. + dx) * frame.axes[0][i] + (size.height + dz) * frame.axes[2][i])
    };
    for (label, dx, dz) in [("Width", 160., 0.), ("Height", 0., 120.)] {
        h.state_mut().selection = vec![id];
        h.run();
        let at = h.state().screen3(corner(0., 0.));
        let to = h.state().screen3(corner(dx, dz));
        window_click(&mut h, at);
        assert!(h.state().orbit.placement_drag_active());
        if let Ok(folder) = std::env::var("OPENARCHISTUDIO_DRAG_DUMP") {
            std::fs::create_dir_all(&folder).unwrap();
            h.render().unwrap().save(std::path::Path::new(&folder).join("opening-panel.png")).unwrap();
        }
        h.get_by_role_and_label(Role::Button, label).click();
        h.run();
        assert!(Arc::ptr_eq(&base, &h.state().session.model));
        deliver(&mut h, vec![Event::PointerMoved(to), button(to, true)]);
        deliver(&mut h, vec![button(to, false)]);
        let m = &h.state().session.model;
        let changed = m.opening_type(m.elements.get(id).unwrap()).unwrap();
        let o = opening(m, id);
        assert!((changed.width - size.width - dx).abs() < 2.);
        assert!((changed.height - size.height - dz).abs() < 2.);
        assert!((o.offset - original.offset + dx / 2.).abs() < 1.);
        assert_eq!(o.sill, original.sill);
        h.state_mut().session.execute("undo", &json!({})).unwrap();
        assert_eq!(opening(&h.state().session.model, id), original);
    }
}

#[test]
fn opening_lower_points_change_only_the_sill_and_keep_the_head_in_place() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0]],"height":3500}
object_place {"object":"oas.single-door","variant":"900 x 2100","at":[2400,0],"flip_hand":true,"flip_facing":true}
object_place {"object":"oas.transom-window","variant":"1500 × 1700","at":[5400,0],"sill_anchor":{"level":"Level 1","offset":900}}"#);
    press(&mut h, "3D View");
    for (category, side, rise) in [("door", -1., 210.), ("window", 0., -240.), ("window", 1., 190.)] {
        let id = ids(&h, category)[0];
        h.state_mut().selection = vec![id];
        h.run();
        let base = Arc::clone(&h.state().session.model);
        let Some(e @ (Element::Door(o) | Element::Window(o))) = base.elements.get(id) else { panic!() };
        let frame = base.opening_placement(o).unwrap();
        let size = base.opening_type(e).unwrap();
        let hole = base.opening_hole(e, 1400.).unwrap();
        let at = |z: f64| std::array::from_fn(|i| frame.origin[i] + side * size.width / 2. * frame.axes[0][i] + z * frame.axes[2][i]);
        let from = h.state().screen3(at(0.));
        let to = h.state().screen3(at(rise));
        let before = h.state().session.history().len();
        if side == 0. {
            deliver(&mut h, vec![Event::PointerMoved(from), button(from, true)]);
            deliver(&mut h, vec![Event::PointerMoved(to)]);
        } else {
            window_click(&mut h, from);
            if side > 0. {
                for label in ["Width", "Height"] {
                    h.get_by_role_and_label(Role::Button, label).click();
                    h.run();
                }
            }
            deliver(&mut h, vec![Event::PointerMoved(to), button(to, true)]);
        }
        assert!(h.state().orbit.placement_drag_active());
        assert!(Arc::ptr_eq(&base, &h.state().session.model));
        deliver(&mut h, vec![button(to, false)]);
        let model = &h.state().session.model;
        let Some(changed @ (Element::Door(new) | Element::Window(new))) = model.elements.get(id) else { panic!() };
        let cut = model.opening_hole(changed, 1400.).unwrap();
        assert_eq!((cut.s0, cut.s1, cut.top), (hole.s0, hole.s1, hole.top));
        assert!((cut.bottom - hole.bottom - rise).abs() < 2.);
        assert!((new.sill - o.sill - rise).abs() < 2.);
        if let Some(anchor) = o.sill_anchor {
            let moved = new.sill_anchor.unwrap();
            assert_eq!(moved.level, anchor.level);
            assert!((moved.offset - anchor.offset - rise).abs() < 2.);
        }
        assert_eq!(h.state().session.history().len(), before + 1);
        h.state_mut().session.execute("undo", &json!({})).unwrap();
        assert_eq!(h.state().session.model.elements.get(id), Some(e));
    }
}

#[test]
fn opening_size_handles_move_only_the_dragged_jamb_in_one_undo() {
    let mut h = with_library_window();
    let id = ids(&h, "window")[0];
    for sign in [-1., 1.] {
        h.state_mut().selection = vec![id];
        h.run();
        let base = Arc::clone(&h.state().session.model);
        let original = opening(&base, id);
        let size = base.opening_type(base.elements.get(id).unwrap()).unwrap();
        let frame = base.opening_placement(&original).unwrap();
        let point = |distance: f64| {
            std::array::from_fn(|i| {
                frame.origin[i] + sign * (size.width / 2. + distance) * frame.axes[0][i] + size.height / 2. * frame.axes[2][i]
            })
        };
        let at = h.state().screen3(point(0.));
        if sign < 0. {
            assert_eq!(offered(&mut h, at, &["Resize with handles"]), ["Resize with handles"]);
            choose_item(&mut h, "Resize with handles");
        }
        h.hover_at(at);
        h.run();
        let scene = Arc::clone(&h.state().orbit.scene.as_ref().unwrap().1);
        let before = h.state().session.history().len();
        deliver(&mut h, vec![button(at, true)]);
        // Cross the screen-space click threshold even on the foreshortened side.
        for distance in [150., 165., 180.] {
            let next = h.state().screen3(point(distance));
            deliver(&mut h, vec![Event::PointerMoved(next)]);
            assert!(h.state().orbit.placement_drag_active(), "jamb {sign}, travel {} px", next.distance(at));
            assert!(Arc::ptr_eq(&scene, &h.state().orbit.scene.as_ref().unwrap().1));
            assert!(Arc::ptr_eq(&base, &h.state().session.model));
        }
        let to = h.state().screen3(point(200.));
        deliver(&mut h, vec![button(to, false), Event::PointerMoved(at)]);
        let model = &h.state().session.model;
        let resized = opening(model, id);
        let changed = model.opening_type(model.elements.get(id).unwrap()).unwrap();
        assert_eq!((resized.host, resized.sill), (original.host, original.sill));
        let fixed = |offset: f64, width: f64| offset - sign * width / 2.;
        assert!((fixed(resized.offset, changed.width) - fixed(original.offset, size.width)).abs() < 1e-6);
        assert!((changed.width - size.width - 200.).abs() < 2.);
        assert_eq!(changed.height, size.height);
        assert_eq!(h.state().session.history().len(), before + 1);
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run();
        assert_eq!(opening(&h.state().session.model, id), original);
    }
}

#[test]
fn opening_size_handles_on_a_mirrored_door_stop_only_at_the_neighbour_on_that_side() {
    let mut h = app(r#"wall {"points":[[0,0],[8000,0]],"height":3000}
object_place {"object":"oas.single-door","variant":"900 x 2100","at":[3400,0],"flip_hand":true,"flip_facing":true}
object_place {"object":"oas.single-door","variant":"900 x 2100","at":[4400,0]}"#);
    press(&mut h, "3D View");
    let doors = ids(&h, "door");
    let (id, neighbour) = (doors[0], doors[1]);
    let base = Arc::clone(&h.state().session.model);
    let Some(Element::Door(original)) = base.elements.get(id) else { panic!() };
    assert!(original.flip_hand && original.flip_facing);
    let hole = |m: &openarchistudio_core::model::Model, id| m.opening_hole(m.elements.get(id).unwrap(), 1200.).unwrap();
    let (cut, other) = (hole(&base, id), hole(&base, neighbour));
    let frame = base.opening_placement(original).unwrap();
    assert_eq!(other.s0 - cut.s1, 100.);
    for (side, travel) in [(-1., 200.), (1., 200.), (1., -150.)] {
        h.state_mut().selection = vec![id];
        h.run();
        h.state_mut().placement_action(crate::objects::QuickAction::Resize);
        h.run();
        let point = |distance: f64| {
            std::array::from_fn(|i| {
                frame.origin[i]
                    + side * ((cut.s1 - cut.s0) / 2. + distance) * frame.axes[0][i]
                    + (cut.top - cut.bottom) / 2. * frame.axes[2][i]
            })
        };
        let from = h.state().screen3(point(0.));
        let to = h.state().screen3(point(travel));
        let before = h.state().session.history().len();
        click_at(&mut h, from);
        assert!(h.state().orbit.placement_drag_active());
        deliver(&mut h, vec![Event::PointerMoved(to), button(to, true)]);
        deliver(&mut h, vec![button(to, false)]);
        let model = &h.state().session.model;
        let Some(Element::Door(resized)) = model.elements.get(id) else { panic!() };
        assert!(resized.flip_hand && resized.flip_facing);
        assert_eq!((resized.host, resized.sill), (original.host, original.sill));
        assert_eq!(hole(model, neighbour), other);
        let changed = hole(model, id);
        if side < 0. {
            assert!((changed.s0 - (cut.s0 - travel)).abs() < 2.);
            assert!((changed.s1 - cut.s1).abs() < 1e-6);
        } else {
            assert!((changed.s0 - cut.s0).abs() < 1e-6);
            assert!((changed.s1 - (cut.s1 + travel).min(other.s0)).abs() < 2.);
        }
        assert_eq!(h.state().session.history().len(), before + 1);
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run();
        assert_eq!(hole(&h.state().session.model, id), cut);
        assert_eq!(hole(&h.state().session.model, neighbour), other);
    }
}

#[test]
fn opening_size_handles_keep_the_sill_in_isolation_and_escape_discards_the_draft() {
    let mut h = with_library_window();
    let id = ids(&h, "window")[0];
    let base = Arc::clone(&h.state().session.model);
    let original = opening(&base, id);
    let size = base.opening_type(base.elements.get(id).unwrap()).unwrap();
    h.state_mut().temp_isolate(false);
    h.state_mut().selection = vec![id];
    h.run();
    let frame = base.opening_placement(&original).unwrap();
    let point = |distance: f64| std::array::from_fn(|i| frame.origin[i] + (size.height + distance) * frame.axes[2][i]);
    let from = h.state().screen3(point(0.));
    let to = h.state().screen3(point(200.));
    let before = h.state().session.history().len();
    h.state_mut().placement_action(crate::objects::QuickAction::Resize);
    h.run();
    // Cancel while the pointer is moving, before the deferred preview.
    deliver(&mut h, vec![button(from, true)]);
    deliver(&mut h, vec![Event::PointerMoved(to)]);
    assert!(h.state().orbit.placement_drag_active());
    key(&mut h, Key::Escape);
    deliver(&mut h, vec![button(to, false)]);
    assert!(!h.state().orbit.placement_drag_active());
    assert_eq!(h.state().selection, [id]);
    assert!(Arc::ptr_eq(&base, &h.state().session.model));
    assert_eq!(h.state().session.history().len(), before);
    h.state_mut().placement_action(crate::objects::QuickAction::Resize);
    h.run();
    click_at(&mut h, from);
    assert!(h.state().orbit.placement_drag_active());
    deliver(&mut h, vec![Event::PointerMoved(to), button(to, true)]);
    deliver(&mut h, vec![button(to, false)]);
    assert!(!h.state().orbit.placement_drag_active());
    let model = &h.state().session.model;
    let resized = opening(model, id);
    let changed = model.opening_type(model.elements.get(id).unwrap()).unwrap();
    assert_eq!((resized.host, resized.sill, resized.offset), (original.host, original.sill, original.offset));
    assert!((changed.height - size.height - 200.).abs() < 2.);
    assert_eq!(changed.width, size.width);
    assert!(h.state().temporary().is_some());
    assert_eq!(h.state().session.history().len(), before + 1);
}

#[test]
fn library_window_motion_keeps_the_scene_and_commits_the_release_position() {
    let mut h = with_library_window();
    let id = ids(&h, "window")[0];
    let base = Arc::clone(&h.state().session.model);
    let scene = Arc::clone(&h.state().orbit.scene.as_ref().unwrap().1);
    let before = h.state().session.history().len();
    let from = h.state().screen3([2000., 0., 1500.]);
    let to = h.state().screen3([3400., 0., 1800.]);
    deliver(&mut h, vec![button(from, true)]);
    for x in [2400., 2600., 3000.] {
        let at = h.state().screen3([x, 0., 1500.]);
        deliver(&mut h, vec![Event::PointerMoved(at)]);
        assert!(h.state().orbit.placement_drag_active());
        assert!(Arc::ptr_eq(&scene, &h.state().orbit.scene.as_ref().unwrap().1));
        assert!(Arc::ptr_eq(&base, &h.state().session.model));
    }
    deliver(&mut h, vec![button(to, false), Event::PointerMoved(from)]);
    let moved = opening(&h.state().session.model, id);
    assert!((moved.offset - 3400.).abs() < 2. && (moved.sill - 1200.).abs() < 2., "{moved:?}");
    assert_eq!(h.state().session.history().len(), before + 1);
}

#[test]
fn library_window_anchor_keeps_the_first_click_if_the_new_position_is_blocked() {
    let mut h = with_library_window();
    let id = ids(&h, "window")[0];
    let base = Arc::clone(&h.state().session.model);
    let grab = base.opening_placement(&opening(&base, id)).unwrap().origin;
    let from = h.state().screen3(grab);
    let blocked = h.state().screen3([grab[0] + 4200., grab[1], grab[2]]);
    let to = h.state().screen3([grab[0] + 1300., grab[1], grab[2] + 250.]);
    click_at(&mut h, from);
    // At the sill the default operation is now a resize. The palette
    // can still move the entire opening from the very same point.
    h.query_all_by_role_and_label(Role::Button, "Move")
        .min_by(|a, b| a.rect().center().distance(from).total_cmp(&b.rect().center().distance(from)))
        .unwrap()
        .click();
    h.run();
    assert!(h.state().orbit.placement_drag_active());
    // A second click may arrive before the idle preview is built.
    // Deliver the actual events without waiting for background repaints.
    deliver(&mut h, vec![Event::PointerMoved(blocked), button(blocked, true), button(blocked, false)]);
    assert!(h.state().orbit.placement_drag_active() && h.state().status.error);
    assert!(Arc::ptr_eq(&base, &h.state().session.model));
    deliver(&mut h, vec![Event::PointerMoved(to), button(to, true), button(to, false)]);
    assert!(!h.state().orbit.placement_drag_active());
    let moved = opening(&h.state().session.model, id);
    assert!((moved.offset - 3300.).abs() < 2. && (moved.sill - 1150.).abs() < 2., "{moved:?}");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(opening(&h.state().session.model, id), opening(&base, id));
}

#[test]
fn menu_move_uses_the_isolated_view_for_preview_and_the_project_for_commit() {
    let mut h = with_library_window();
    let id = ids(&h, "window")[0];
    let base = Arc::clone(&h.state().session.model);
    h.state_mut().temp_isolate(false);
    h.state_mut().selection = vec![id];
    h.run();
    let visible = h.state_mut().view_model();
    assert!(!Arc::ptr_eq(&base, &visible));
    let grab = visible.opening_placement(&opening(&visible, id)).unwrap().origin;
    let to = h.state().screen3([grab[0] + 800., grab[1], grab[2] + 150.]);
    h.state_mut().placement_action(crate::objects::QuickAction::Move);
    deliver(&mut h, vec![Event::PointerMoved(to)]);
    assert!(h.state().orbit.placement_drag_active());
    assert!(Arc::ptr_eq(&base, &h.state().session.model));
    deliver(&mut h, vec![button(to, true), button(to, false)]);
    assert!(!h.state().orbit.placement_drag_active());
    let moved = opening(&h.state().session.model, id);
    assert!((moved.offset - 2800.).abs() < 2. && (moved.sill - 1050.).abs() < 2., "{moved:?}");
    assert!(h.state().temporary().is_some());
}

#[test]
fn shift_stamped_on_mouse_up_locks_the_sill_at_commit() {
    let mut h = app(WALL);
    press(&mut h, "3D View");
    let id = ids(&h, "window")[0];
    let from = h.state().screen3([2000.0, 0.0, 1500.0]);
    let to = h.state().screen3([3400.0, 0.0, 1830.0]);
    click_at(&mut h, from);
    capture(&mut h, from, to);
    deliver(&mut h, vec![Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::SHIFT }]);
    let placed = opening(&h.state().session.model, id);
    assert!((placed.offset - 3400.0).abs() < 2.0);
    assert_eq!(placed.sill, 900.0);
}

#[test]
fn selected_wall_location_line_moves_the_whole_host_with_its_openings() {
    let mut h = app(WALL);
    press(&mut h, "3D View");
    let id = ids(&h, "wall")[0];
    let win = ids(&h, "window")[0];
    let door = ids(&h, "door")[0];
    let face = h.state().screen3([4800.0, -100.0, 1500.0]);
    click_at(&mut h, face);
    assert_eq!(h.state().selection, [id]);
    let base = Arc::clone(&h.state().session.model);
    let cam = h.state().orbit.camera;
    let history = h.state().session.history().len();
    let from = h.state().screen3([2700.0, 0.0, 0.0]);
    let to = h.state().screen3([3200.0, 750.0, 0.0]);
    capture(&mut h, from, to);
    let trial = &h.state().orbit.scene.as_ref().unwrap().0;
    let w = trial.wall(id).unwrap().clone();
    assert!(w.start.dist(P2(500.0, 750.0)) < 2.0 && w.end.dist(P2(8500.0, 750.0)) < 2.0, "{w:?}");
    for open in [win, door] {
        let element = trial.elements.get(open).unwrap();
        let reference = base.elements.get(open).unwrap();
        assert_eq!(element, reference, "same instance, host, size and relative position");
        let (Element::Door(o) | Element::Window(o)) = element else { panic!("opening") };
        let new = trial.opening_frame(o).unwrap().0;
        let old = base.opening_frame(o).unwrap().0;
        assert!((new - old).dist(w.start) < 2.0);
    }
    assert!(Arc::ptr_eq(&base, &h.state().session.model));
    key(&mut h, Key::Escape);
    h.event(button(to, false));
    h.run();
    assert!(Arc::ptr_eq(&base, &h.state().session.model));
    assert_eq!(h.state().selection, [id]);
    capture(&mut h, from, to);
    h.event(button(to, false));
    h.run();
    assert_eq!(h.state().session.history().len(), history + 1);
    assert_eq!(h.state().session.model.wall(id), Some(&w));
    assert_eq!(h.state().orbit.camera, cam);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session.model.wall(id), base.wall(id));
    press(&mut h, "Redo");
    assert_eq!(h.state().session.model.wall(id), Some(&w));
    let saved = Arc::clone(&h.state().session.model);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("moved-wall.arch");
    assert!(h.state_mut().save_to(&path));
    assert!(h.state_mut().open_path(&path));
    for element in [id, win, door] {
        assert_eq!(h.state().session.model.elements.get(element), saved.elements.get(element));
        assert_eq!(h.state().session.model.elements.guid(element), saved.elements.guid(element));
    }
}

#[test]
fn moving_the_joined_wall_line_keeps_its_return_connected() {
    let mut h = app(&format!("{WALL}\nwall {{\"points\":[[0,0],[0,4000]]}}"));
    press(&mut h, "3D View");
    let id = find(&h, |e| matches!(e, Element::Wall(w) if w.end == P2(8000.0,0.0)));
    let neighbor = find(&h, |e| matches!(e, Element::Wall(w) if w.end == P2(0.0,4000.0)));
    let face = h.state().screen3([4800.0, -100.0, 1500.0]);
    click_at(&mut h, face);
    assert_eq!(h.state().selection, [id]);
    let from = h.state().screen3([2700.0, 0.0, 0.0]);
    let to = h.state().screen3([3200.0, 750.0, 0.0]);
    drag_screen(&mut h, from, to, PointerButton::Primary);
    let m = &h.state().session.model;
    let wall = m.wall(id).unwrap();
    assert!(wall.start.dist(P2(0.0, 750.0)) < 2.0 && wall.end.dist(P2(8000.0, 750.0)) < 2.0);
    let other = m.wall(neighbor).unwrap();
    assert_eq!(other.start, wall.start);
    assert_eq!(other.end, P2(0.0, 4000.0));
}

#[test]
fn window_selection_is_visible_after_the_pointer_leaves_and_clears_on_wall_selection() {
    let mut h = app(WALL);
    press(&mut h, "3D View");
    let window = h.state().screen3([2000.0, 0.0, 1500.0]);
    let wall = h.state().screen3([4800.0, -100.0, 1500.0]);
    let labeled = |h: &Harness<BimApp>| {
        h.output().shapes.iter().any(|s| {
        matches!(&s.shape, egui::Shape::Text(text) if text.galley.text() == "Window W-01" && h.state().view_rect.contains(text.pos))
    })
    };
    h.hover_at(window);
    h.run();
    assert!(!labeled(&h));
    click_at(&mut h, window);
    assert!(labeled(&h));
    h.hover_at(wall);
    h.run();
    assert!(labeled(&h));
    click_at(&mut h, wall);
    assert_eq!(h.state().selection, [ids(&h, "wall")[0]]);
    assert!(!labeled(&h));
    click_at(&mut h, window);
    assert!(labeled(&h));
    key(&mut h, Key::Escape);
    assert!(!labeled(&h));
}

#[test]
fn a_model_edit_during_a_drag_cancels_its_stale_preview() {
    let mut h = app(WALL);
    press(&mut h, "3D View");
    let id = ids(&h, "window")[0];
    let from = h.state().screen3([2000.0, 0.0, 1500.0]);
    let to = h.state().screen3([3400.0, 0.0, 1830.0]);
    click_at(&mut h, from);
    capture(&mut h, from, to);
    h.state_mut().exec("modify", &json!({"id": id, "sill": 1000})).unwrap();
    let edited = Arc::clone(&h.state().session.model);
    let history = h.state().session.history().len();
    h.event(button(to, false));
    h.run();
    assert!(!h.state().orbit.placement_drag_active());
    assert!(Arc::ptr_eq(&edited, &h.state().session.model));
    assert_eq!(h.state().session.history().len(), history);
}

#[test]
fn releasing_shift_during_a_drag_restores_vertical_movement() {
    let mut h = app(WALL);
    press(&mut h, "3D View");
    let id = ids(&h, "window")[0];
    let from = h.state().screen3([2000.0, 0.0, 1500.0]);
    let to = h.state().screen3([3300.0, 0.0, 1900.0]);
    click_at(&mut h, from);
    capture(&mut h, from, to);
    h.event(Event::ModifiersChanged(Modifiers::SHIFT));
    h.run();
    assert_eq!(opening(&h.state().orbit.scene.as_ref().unwrap().0, id).sill, 900.0);
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run();
    h.event(button(to, false));
    h.run();
    let moved = opening(&h.state().session.model, id);
    assert!((moved.sill - 1300.0).abs() <= 1.0 && (moved.offset - 3300.0).abs() <= 1.0, "{moved:?}");
}

/// Optional rendered evidence in both profiles and all three canvas looks.
#[test]
fn selected_window_pictures() {
    let Ok(folder) = std::env::var("OPENARCHISTUDIO_DRAG_DUMP") else { return };
    let folder = std::path::Path::new(&folder);
    std::fs::create_dir_all(folder).unwrap();
    for (profile_name, profile) in [("compact", true), ("floating", false)] {
        for (look, theme, light_canvas) in [
            ("light", egui::ThemePreference::Light, false),
            ("dark", egui::ThemePreference::Dark, false),
            ("dark-light-canvas", egui::ThemePreference::Dark, true),
        ] {
            let mut h = harness(WALL, 0.25, profile);
            h.ctx.set_theme(theme);
            h.state_mut().light_canvas = light_canvas;
            h.run();
            press(&mut h, "3D View");
            let window = h.state().screen3([2000.0, 0.0, 1500.0]);
            click_at(&mut h, window);
            let wall = h.state().screen3([4800.0, -100.0, 1500.0]);
            h.hover_at(wall);
            h.run();
            h.render().unwrap().save(folder.join(format!("selected-window-{profile_name}-{look}.png"))).unwrap();
        }
    }
}

#[test]
fn the_card_picks_and_drags_the_selected_window_and_wall_location_line() {
    let Some(gpu) = crate::gpu::headless() else {
        eprintln!("no graphics adapter here: the card's placement drag is not driven");
        return;
    };
    let mut h = openarchistudio(WALL);
    h.state_mut().card = crate::gpu::Card::with(gpu);
    press(&mut h, "3D View");
    assert!(h.state().orbit.on_card, "{:?}", h.state().card.note);
    let id = ids(&h, "window")[0];
    let from = h.state().screen3([2000.0, 0.0, 1500.0]);
    let to = h.state().screen3([3200.0, 0.0, 1800.0]);
    click_at(&mut h, from);
    assert_eq!(h.state().selection, [id]);
    capture(&mut h, from, to);
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::SHIFT });
    h.run();
    let moved = opening(&h.state().session.model, id);
    assert_eq!(moved.sill, 900.0);
    assert!((moved.offset - 3200.0).abs() <= 1.0);
    let wall = ids(&h, "wall")[0];
    let face = h.state().screen3([4800.0, -100.0, 1500.0]);
    click_at(&mut h, face);
    assert_eq!(h.state().selection, [wall]);
    let from = h.state().screen3([2700.0, 0.0, 0.0]);
    let to = h.state().screen3([3200.0, 750.0, 0.0]);
    drag_screen(&mut h, from, to, PointerButton::Primary);
    assert!(h.state().session.model.wall(wall).unwrap().start.dist(P2(500.0, 750.0)) < 2.0);
    assert_eq!(opening(&h.state().session.model, id), moved);
    assert!(h.state().orbit.on_card);
}

#[test]
fn a_disallowed_wall_join_leaves_location_line_drag_free() {
    for detach_selected in [true, false] {
        let mut h = app(&format!("{WALL}\nwall {{\"points\":[[0,0],[0,4000]]}}"));
        press(&mut h, "3D View");
        let wall = find(&h, |e| matches!(e, Element::Wall(w) if w.end == P2(8000.0, 0.0)));
        let neighbor = find(&h, |e| matches!(e, Element::Wall(w) if w.end == P2(0.0, 4000.0)));
        let detached = if detach_selected { wall } else { neighbor };
        h.state_mut().exec("modify", &json!({"id": detached, "join": false})).unwrap();
        h.run();
        let face = h.state().screen3([4800.0, -100.0, 1500.0]);
        click_at(&mut h, face);
        let from = h.state().screen3([2700.0, 0.0, 0.0]);
        let to = h.state().screen3([3200.0, 750.0, 0.0]);
        drag_screen(&mut h, from, to, PointerButton::Primary);
        let m = &h.state().session.model;
        assert!(m.wall(wall).unwrap().start.dist(P2(500.0, 750.0)) < 2.0, "{:?}", m.wall(wall));
        assert_eq!(m.wall(neighbor).unwrap().start, P2(0.0, 0.0));
    }
}
