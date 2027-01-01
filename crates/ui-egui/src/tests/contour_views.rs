//! The action panel in every view a contour shows in: a wall's faces in a plan, regions and lines in a section, on a sheet and in a
//! 3D document, and walls and slabs in the 3D view.
use super::*;
use openarchistudio_core::geom;

const REGION: &str = "[[[1000,1000],[3000,1000]],[[3000,1000],[3000,3000]],[[3000,3000],[1000,3000]],[[1000,3000],[1000,1000]]]";

/// The pointer stays where a point of the view shows, until the panel would be up.
fn rest_at(h: &mut Harness<BimApp>, at: Pos2) {
    h.hover_at(at);
    h.run_steps(16);
}

/// Where a point of the view on the screen shows, as the panel's board has it.
fn on_board(h: &Harness<BimApp>, q: [f64; 3]) -> Pos2 {
    h.state().contour_board().expect("a view with contours").above(q)
}

/// Whether the panel has an icon of this name: the menus and the toolbox may have one too.
fn on_panel(h: &Harness<BimApp>, name: &str) -> bool {
    let Some(panel) = h.state().contour_bounds() else { return false };
    h.query_all_by_label(name).any(|n| panel.expand(2.0).contains(n.rect().center()))
}

fn named(h: &Harness<BimApp>, names: &[&str]) {
    for name in names {
        assert!(on_panel(h, name), "{name}: the panel is at {:?}. {}", h.state().contour_bounds(), h.state().status.text);
    }
}

fn region_area(h: &Harness<BimApp>, id: Id) -> f64 {
    let contour = openarchistudio_core::contour::Contour::of(&h.state().session.model, id).expect("a region");
    // Its lines run round it, in whatever order they are kept.
    let cross = |p: &[P2]| p.windows(2).map(|w| w[0].0 * w[1].1 - w[1].0 * w[0].1).sum::<f64>();
    contour.lines.iter().map(|l| cross(&l.points())).sum::<f64>().abs() / 2.0
}

fn wall_ends(h: &Harness<BimApp>, id: Id) -> [P2; 2] {
    let w = h.state().session.model.wall(id).expect("a wall");
    [w.start, w.end]
}

fn near(a: P2, b: P2, by: f64) {
    assert!(a.dist(b) <= by, "{a:?} is not {b:?}");
}

#[test]
fn a_walls_face_has_the_panel_and_an_edit_there_keeps_its_distance_from_the_line() {
    let mut h = app(r#"wall {"points": [[0,0],[6000,0]], "location": "centre"}"#);
    let id = ids(&h, "wall")[0];
    h.state_mut().selection = vec![id];
    h.run();
    let m = &h.state().session.model;
    let half = m.thickness(m.wall(id).unwrap()) / 2.0;
    // Away from the middle, where its length is written.
    let face = h.state().screen(P2(1500.0, half));
    rest_at(&mut h, face);
    named(&h, &["Curve edge", "Insert node", "Offset edge"]);
    h.get_by_label("Offset edge").click();
    h.run_steps(3);
    assert!(h.state().editing_contour());
    let to = h.state().screen(P2(1500.0, half + 1000.0));
    click_at(&mut h, to);
    assert!(!h.state().editing_contour(), "{}", h.state().status.text);
    let [a, b] = wall_ends(&h, id);
    near(a, P2(0.0, 1000.0), 1.0);
    near(b, P2(6000.0, 1000.0), 1.0);
}

#[test]
fn a_region_in_a_plan_is_rounded_and_a_line_is_bent() {
    let mut h = app(&format!("filled_region {{\"sketch\": {REGION}}}\ndetail_line {{\"start\": [5000,1000], \"end\": [8000,1000]}}"));
    let (region, line) = (ids(&h, "region")[0], ids(&h, "line")[0]);
    h.state_mut().selection = vec![region];
    h.run();
    let corner = h.state().screen(P2(3000.0, 3000.0));
    rest_at(&mut h, corner);
    h.get_by_label("Round the corner").click();
    h.run_steps(3);
    for c in "500".chars() {
        deliver(&mut h, vec![Event::Text(c.to_string())]);
    }
    key(&mut h, Key::Enter);
    let round = 4e6 - 0.25e6 * (1.0 - std::f64::consts::PI / 4.0);
    assert!((region_area(&h, region) - round).abs() < 5e3, "{} {}", region_area(&h, region), h.state().status.text);
    h.state_mut().selection = vec![line];
    h.run();
    let middle = h.state().screen(P2(6500.0, 1000.0));
    rest_at(&mut h, middle);
    h.get_by_label("Curve edge").click();
    h.run_steps(3);
    let to = h.state().screen(P2(6500.0, 1800.0));
    click_at(&mut h, to);
    let Some(Element::DetailLine(l)) = h.state().session.model.elements.get(line) else { panic!("a line") };
    assert!(l.curve.points().len() > 3 && l.curve.length() > 3100.0, "{:?}", l.curve);
}

#[test]
fn a_grouped_line_has_the_panel_only_while_grouping_is_suspended() {
    let mut h =
        app("detail_line {\"start\": [1000,1000], \"end\": [5000,1000]}\ndetail_line {\"start\": [1000,3000], \"end\": [5000,3000]}");
    let lines = ids(&h, "line");
    h.state_mut().run("selection_groups", json!({"action": "group", "ids": lines}));
    h.state_mut().selection = vec![lines[0]];
    h.run();
    let middle = h.state().screen(P2(3000.0, 1000.0));
    rest_at(&mut h, middle);
    assert!(!on_panel(&h, "Insert node"), "a group stays whole");
    h.state_mut().suspend_groups();
    h.state_mut().selection = vec![lines[0]];
    h.run();
    h.hover_at(middle + vec2(200.0, 100.0));
    h.run_steps(4);
    rest_at(&mut h, middle);
    named(&h, &["Insert node", "Curve edge"]);
}

#[test]
fn a_region_in_a_section_is_edited_there_and_has_no_edit_boundary_of_a_sheet() {
    let mut h = app("wall {\"points\": [[0,0],[6000,0]]}\nsection {\"start\": [-1000, 3000], \"end\": [9000, 3000]}");
    let section = ids(&h, "section")[0];
    let sketch: Value = serde_json::from_str(REGION).unwrap();
    h.state_mut().session.execute("filled_region", &json!({"view": section, "sketch": sketch})).unwrap();
    let id = ids(&h, "region")[0];
    h.state_mut().open_sheet(Sheet::Section(section));
    h.run();
    h.state_mut().selection = vec![id];
    h.run();
    let (corner, to) = (on_board(&h, [3000.0, 3000.0, 0.0]), on_board(&h, [3000.0, 2000.0, 0.0]));
    rest_at(&mut h, corner);
    named(&h, &["Move node", "Round the corner", "Move"]);
    assert!(!on_panel(&h, "Multiply selection"), "a section's plane has no such tool");
    click_at(&mut h, corner);
    assert!(h.state().editing_contour(), "{}", h.state().status.text);
    click_at(&mut h, to);
    assert!(!h.state().editing_contour() && h.state().selection == [id], "{}", h.state().status.text);
    assert!((region_area(&h, id) - 3e6).abs() < 3e4, "{}", region_area(&h, id));
}

#[test]
fn a_line_on_a_sheet_and_one_in_a_3d_document_are_edited_in_place() {
    let mut h = app("wall {\"points\": [[0,0],[6000,0]]}\nsheet {\"name\": \"Details\", \"title_block\": \"none\"}");
    let sheet = ids(&h, "sheet")[0];
    let document = h.state_mut().run("document_3d", json!({"name": "Look"})).expect("a document")["id"].as_u64().unwrap();
    for (view, reach) in [(sheet, 40.0), (document, 1500.0)] {
        let ends = json!({"view": view, "start": [reach, reach], "end": [3.0 * reach, reach]});
        h.state_mut().session.execute("detail_line", &ends).unwrap();
        let id = *ids(&h, "line").last().unwrap();
        if view == sheet {
            h.state_mut().open_sheet(Sheet::Paper(sheet));
        } else {
            h.state_mut().open_3d(Some(document));
        }
        h.run();
        h.state_mut().selection = vec![id];
        h.run();
        let (end, to) = (on_board(&h, [3.0 * reach, reach, 0.0]), on_board(&h, [3.0 * reach, 2.0 * reach, 0.0]));
        rest_at(&mut h, end);
        named(&h, &["Move node"]);
        assert!(!on_panel(&h, "Rotate"), "paper has no tools for the whole of it");
        click_at(&mut h, end);
        assert!(h.state().editing_contour(), "{}", h.state().status.text);
        click_at(&mut h, to);
        assert!(!h.state().editing_contour(), "{}", h.state().status.text);
        let Some(Element::DetailLine(l)) = h.state().session.model.elements.get(id) else { panic!("a line") };
        near(l.curve.end(), P2(3.0 * reach, 2.0 * reach), reach / 20.0);
        near(l.curve.start(), P2(reach, reach), 1e-6);
    }
}

fn in_space(script: &str, kind: &str) -> (Harness<'static, BimApp>, Id) {
    let mut h = app(script);
    press(&mut h, "Default 3D View");
    let id = ids(&h, kind)[0];
    h.state_mut().selection = vec![id];
    h.run();
    (h, id)
}

#[test]
fn in_3d_a_slabs_corner_is_rounded_and_its_edge_moved() {
    let (mut h, id) = in_space(r#"floor {"boundary": [[0,0],[6000,0],[6000,4000],[0,4000]]}"#, "floor");
    let slab = |h: &Harness<BimApp>| {
        let Some(Element::Floor(f)) = h.state().session.model.elements.get(id) else { panic!("a floor") };
        geom::area(&f.boundary).abs()
    };
    // The corner nearest the default camera, its south-west top.
    let corner = h.state().screen3([0.0, 0.0, 0.0]);
    rest_at(&mut h, corner);
    named(&h, &["Move node", "Round the corner", "Cut the corner", "Edit Boundary"]);
    h.get_by_label("Round the corner").click();
    h.run_steps(3);
    assert!(h.state().editing_contour() && (slab(&h) - 24e6).abs() < 1.0);
    for c in "1000".chars() {
        deliver(&mut h, vec![Event::Text(c.to_string())]);
    }
    key(&mut h, Key::Enter);
    let round = 24e6 - 1e6 * (1.0 - std::f64::consts::PI / 4.0);
    assert!((slab(&h) - round).abs() < 2e4, "{} {}", slab(&h), h.state().status.text);
    h.state_mut().run("undo", json!({}));
    h.run();
    let (edge, to) = (h.state().screen3([3000.0, 0.0, 0.0]), h.state().screen3([3000.0, -1000.0, 0.0]));
    click_at(&mut h, edge);
    assert!(
        h.state().editing_contour(),
        "edge {edge:?}, panel {:?}, selection {:?} {}",
        h.state().contour_bounds(),
        h.state().selection,
        h.state().status.text
    );
    click_at(&mut h, to);
    assert!((slab(&h) - 30e6).abs() < 3e5, "{} {}", slab(&h), h.state().status.text);
}

#[test]
fn a_column_anchor_opens_the_height_tools_and_keeps_its_foot() {
    let (mut h, id) = in_space(r#"column {"at":[0,0],"height":3000}"#, "column");
    let base = h.state().session.model.clone();
    let (lo, hi) = base.column_span(base.elements.get(id).unwrap());
    let top = h.state().screen3([0., 0., hi]);
    click_at(&mut h, top);
    named(&h, &["Stretch top", "Stretch base", "Move", "Rotate", "Mirror", "Multiply selection"]);
    h.get_by_label("Stretch top").click();
    h.run_steps(3);
    let to = h.state().screen3([0., 0., hi - 500.]);
    click_at(&mut h, to);
    let m = &h.state().session.model;
    let (a, b) = m.column_span(m.elements.get(id).unwrap());
    assert_eq!(a, lo);
    assert!((b - hi + 500.).abs() < 3., "{b} {}", h.state().status.text);
}

#[test]
fn a_table_corner_in_3d_changes_the_local_width_and_keeps_the_variant() {
    let (mut h, id) = in_space(r#"object_place {"object":"oas.table","variant":"1200 x 800","at":[0,0]}"#, "component");
    let corner = h.state().screen3([0., 0., 0.]);
    click_at(&mut h, corner);
    named(&h, &["Width", "Depth", "Move", "Multiply selection"]);
    let bounds = h.state().contour_bounds().unwrap();
    h.query_all_by_label("Width").find(|n| bounds.contains(n.rect().center())).unwrap().click();
    h.run_steps(3);
    let q = h.state().screen3([120., 0., 0.]);
    rest_at(&mut h, q);
    if let Ok(dir) = std::env::var("OPENARCHISTUDIO_CANVAS_OVERLAPS_DUMP") {
        h.render().unwrap().save(std::path::Path::new(&dir).join("table-width.png")).unwrap();
    }
    click_at(&mut h, q);
    let m = &h.state().session.model;
    let item = openarchistudio_core::element_json(m, id);
    assert!(item["values"]["Width"].as_f64().is_some_and(|v| v != 1200.), "{}", h.state().status.text);
    assert_eq!(item["variant"], "1200 x 800");
}

#[test]
fn in_3d_the_palette_stretches_a_wall_from_above_and_below() {
    let (mut h, id) = in_space(r#"wall {"points":[[0,0],[6000,0]],"height":3000,"location":"centre"}"#, "wall");
    for (label, rise) in [("Stretch base", 400.), ("Stretch top", -500.)] {
        let m = &h.state().session.model;
        let w = m.wall(id).unwrap();
        let (lo, hi) = (m.base_z(w), m.top_z(w));
        let y = -m.thickness(w) / 2.;
        let at = h.state().screen3([3000., y, hi]);
        let to = h.state().screen3([3000., y, hi + rise]);
        click_at(&mut h, at);
        named(&h, &[label, "Curve edge by tangent"]);
        h.get_by_label(label).click();
        h.run_steps(3);
        rest_at(&mut h, to);
        let m = &h.state().session.model;
        assert_eq!(m.top_z(m.wall(id).unwrap()), hi);
        click_at(&mut h, to);
        h.run_steps(5);
        let m = &h.state().session.model;
        let w = m.wall(id).unwrap();
        let expected = if rise > 0. { (lo + rise, hi) } else { (lo, hi + rise) };
        assert!(
            (m.base_z(w) - expected.0).abs() < 3. && (m.top_z(w) - expected.1).abs() < 3.,
            "{label}: {:?} {}",
            (m.base_z(w), m.top_z(w)),
            h.state().status.text
        );
    }
}

#[test]
fn in_3d_a_walls_upright_edge_moves_its_end_and_its_face_bends_it() {
    let (mut h, id) = in_space(r#"wall {"points": [[0,0],[6000,0]], "height": 3000, "location": "centre"}"#, "wall");
    let half = {
        let m = &h.state().session.model;
        m.thickness(m.wall(id).unwrap()) / 2.0
    };
    // The corner of its near face, half way up.
    let edge = h.state().screen3([0.0, -half, 1500.0]);
    rest_at(&mut h, edge);
    named(&h, &["Move node"]);
    let to = h.state().screen3([-1000.0, -half, 1500.0]);
    click_at(&mut h, edge);
    assert!(h.state().editing_contour(), "{}", h.state().status.text);
    click_at(&mut h, to);
    let [a, b] = wall_ends(&h, id);
    near(a, P2(-1000.0, 0.0), 60.0);
    near(b, P2(6000.0, 0.0), 1e-6);
    // The top edge of the near face.
    let top = h.state().screen3([3000.0, -half, 3000.0]);
    rest_at(&mut h, top);
    named(&h, &["Insert node", "Curve edge"]);
    h.get_by_label("Curve edge").click();
    h.run_steps(3);
    let to = h.state().screen3([3000.0, -1000.0 - half, 3000.0]);
    click_at(&mut h, to);
    assert!(!h.state().editing_contour(), "{}", h.state().status.text);
    assert!(h.state().session.model.wall(id).unwrap().arc.abs() > 1.0, "{}", h.state().status.text);
}

#[test]
fn in_3d_a_corner_behind_another_element_has_no_panel() {
    let (mut h, id) = in_space(
        "floor {\"boundary\": [[0,0],[6000,0],[6000,4000],[0,4000]]}\nwall {\"points\": [[-1000,-600],[7000,-600]], \"thickness\": 300, \"height\": 6000}",
        "floor",
    );
    assert_eq!(h.state().selection, [id]);
    let corner = h.state().screen3([6000.0, 0.0, 0.0]);
    rest_at(&mut h, corner);
    assert!(h.query_by_label("Round the corner").is_none(), "the wall is before it");
}

#[test]
fn in_3d_a_selected_slab_keeps_its_drag_handles_over_a_wall() {
    for (x, expected) in [(6000., 27e6), (3000., 30e6)] {
        let (mut h, id) = in_space(
            r#"floor {"boundary": [[0,0],[6000,0],[6000,4000],[0,4000]]}
wall {"points": [[-1000,-600],[7000,-600]], "thickness": 300, "height": 6000}"#,
            "floor",
        );
        let before = h.state().session.history().len();
        let a = h.state().screen3([x, 0., 0.]);
        let b = h.state().screen3([x, -1000., 0.]);
        drag_screen(&mut h, a, b, PointerButton::Primary);
        assert_eq!(h.state().selection, [id]);
        assert_eq!(h.state().session.history().len(), before + 1);
        let Some(Element::Floor(f)) = h.state().session.model.elements.get(id) else { panic!("a floor") };
        let area = geom::area(&f.boundary).abs();
        assert!((area - expected).abs() < 3e5, "{area} at {x}");
        h.state_mut().run("undo", json!({}));
        let Some(Element::Floor(f)) = h.state().session.model.elements.get(id) else { panic!("a floor") };
        assert!((geom::area(&f.boundary).abs() - 24e6).abs() < 1.);
    }
}

#[test]
fn a_sheets_view_is_taken_by_a_click_on_its_corner_and_put_down_by_the_next() {
    let mut h = app(
        "wall {\"points\": [[0,0],[4200,0]]}\nsheet {\"name\": \"Plans\", \"title_block\": \"none\"}\nplace {\"sheet\": \"A101\", \"view\": \"Level 1\", \"at\": [150,140], \"scale\": 100}",
    );
    let (sheet, id) = (ids(&h, "sheet")[0], ids(&h, "viewport")[0]);
    h.state_mut().open_sheet(Sheet::Paper(sheet));
    h.run();
    h.state_mut().selection = vec![id];
    h.run();
    let place = |h: &Harness<BimApp>| match h.state().session.model.elements.get(id) {
        Some(Element::Viewport(v)) => v.at,
        _ => panic!("a viewport"),
    };
    let was = place(&h);
    let corner = openarchistudio_core::sheet::corners(&h.state().session.model, id).unwrap()[0];
    let (from, to) = (on_board(&h, [corner.0, corner.1, 0.0]), on_board(&h, [corner.0 + 30.0, corner.1 - 20.0, 0.0]));
    window_click(&mut h, from);
    h.hover_at(to);
    h.run_steps(3);
    assert_eq!(place(&h), was, "nothing moves until the second click");
    window_click(&mut h, to);
    near(place(&h), was + P2(30.0, -20.0), 1.0);
}

#[test]
fn a_texts_side_is_taken_by_a_click_in_a_plan_and_on_a_sheet_and_its_lines_break_anew() {
    let text = "Walls of the ground floor are of brick on a lime mortar";
    let mut h = app(&format!(
        "wall {{\"points\": [[0,0],[12000,0],[12000,8000]]}}\ntext {{\"text\": \"{text}\", \"at\": [1000,5000]}}\nsheet {{\"name\": \"Notes\", \"title_block\": \"none\"}}"
    ));
    let sheet = ids(&h, "sheet")[0];
    h.state_mut().session.execute("text", &json!({"text": text, "at": [40, 100], "view": sheet})).unwrap();
    for (k, id) in ids(&h, "text").into_iter().enumerate() {
        if k == 1 {
            h.state_mut().open_sheet(Sheet::Paper(sheet));
            h.run();
        }
        h.state_mut().selection = vec![id];
        h.run();
        let note = |h: &Harness<BimApp>| match h.state().session.model.elements.get(id) {
            Some(Element::Text(n)) => (n.clone(), openarchistudio_core::render::note_box(&h.state().session.model, n)),
            _ => panic!("a text"),
        };
        let (was, [a, b, c, d]) = note(&h);
        assert!(!was.wrap);
        let (right, left) = ((b + c) * 0.5, (a + d) * 0.5);
        let half = left + (right - left) * 0.5;
        let (from, to) = (on_board(&h, [right.0, right.1, 0.0]), on_board(&h, [half.0, half.1, 0.0]));
        window_click(&mut h, from);
        h.hover_at(to);
        h.run_steps(3);
        assert!(h.state().canvas.holding() && note(&h).0 == was, "nothing changes until the second click");
        window_click(&mut h, to);
        let (now, [a2, b2, _, d2]) = note(&h);
        assert!(now.wrap && !h.state().canvas.holding(), "{k}: {}", h.state().status.text);
        near(a2, a, b.dist(a) / 50.0);
        assert!((b2.dist(a2) / b.dist(a) - 0.5).abs() < 0.05, "{k}: {} of {}", b2.dist(a2), b.dist(a));
        assert!(d2.dist(a2) > d.dist(a) * 1.5, "{k}: on more lines");
        assert_eq!(h.state().selection, [id]);
    }
}

#[test]
fn a_line_drawn_in_a_3d_document_is_where_it_was_clicked() {
    let mut h = app("wall {\"points\": [[0,0],[6000,0]]}");
    let document = h.state_mut().run("document_3d", json!({"name": "Look"})).expect("a document")["id"].as_u64().unwrap();
    h.state_mut().open_3d(Some(document));
    h.run();
    h.state_mut().set_tool(Tool::DetailLine(Vec::new()));
    h.run();
    for q in [P2(1500.0, 1500.0), P2(4500.0, 1000.0)] {
        let at = on_board(&h, [q.0, q.1, 0.0]);
        click_at(&mut h, at);
    }
    let id = ids(&h, "line")[0];
    let Some(Element::DetailLine(l)) = h.state().session.model.elements.get(id) else { panic!("a line") };
    near(l.curve.start(), P2(1500.0, 1500.0), 20.0);
    near(l.curve.end(), P2(4500.0, 1000.0), 20.0);
}

#[test]
fn in_3d_a_walls_top_cut_by_its_profile_has_no_edge_where_nothing_is() {
    let (mut h, id) = in_space(r#"wall {"points": [[0,0],[6000,0]], "height": 3000, "location": "centre"}"#, "wall");
    let half = {
        let m = &h.state().session.model;
        m.thickness(m.wall(id).unwrap()) / 2.0
    };
    let top = [4500.0, -half, 3000.0];
    let at = h.state().screen3(top);
    rest_at(&mut h, at);
    named(&h, &["Insert node"]);
    let profile = json!({"id": id, "profile": [[[0, 0], [6000, 0], [6000, 1500], [0, 3000]]]});
    h.state_mut().run("modify", profile).unwrap();
    h.hover_at(at + vec2(150.0, 150.0));
    h.run_steps(16);
    let at = h.state().screen3(top);
    rest_at(&mut h, at);
    assert!(h.state().contour_bounds().is_none(), "the wall is lower there");
}

#[test]
fn a_note_in_the_corner_lies_under_the_action_panel() {
    let mut h = app(r#"wall {"points": [[0,0],[6000,0]], "height": 3000}"#);
    let id = ids(&h, "wall")[0];
    h.state_mut().selection = vec![id];
    h.state_mut().status.text = "Grouping is temporarily suspended".into();
    h.run_steps(4);
    let at = h.state().screen(P2(6000.0, 0.0));
    rest_at(&mut h, at);
    assert!(h.state().contour_bounds().is_some());
    let order: Vec<_> = h.ctx.memory(|m| m.layer_ids().map(|l| l.id).collect());
    let place = |name: &str| order.iter().position(|id| *id == egui::Id::new(name)).unwrap();
    assert!(place("contour-panel") > place("warning"), "a click on the panel would go to the note");
}

#[test]
fn in_3d_the_corner_of_two_walls_is_rounded() {
    let (mut h, id) = in_space(r#"wall {"points": [[0,0],[6000,0],[6000,5000]], "height": 3000, "location": "centre"}"#, "wall");
    let half = {
        let m = &h.state().session.model;
        m.thickness(m.wall(id).unwrap()) / 2.0
    };
    // The outer corner, halfway up the edge the two walls share.
    let corner = h.state().screen3([6000.0 + half, -half, 1500.0]);
    rest_at(&mut h, corner);
    named(&h, &["Move node", "Round the corner"]);
    let panel = h.state().contour_bounds().unwrap();
    let button = h.query_all_by_label("Round the corner").map(|n| n.rect().center()).find(|q| panel.contains(*q)).unwrap();
    click_at(&mut h, button);
    let to = h.state().screen3([5000.0, 1000.0, 1500.0]);
    h.hover_at(to);
    h.run_steps(3);
    assert_eq!(ids(&h, "wall").len(), 2, "nothing changes until the second click");
    click_at(&mut h, to);
    let m = &h.state().session.model;
    let walls: Vec<_> = ids(&h, "wall").into_iter().filter_map(|id| m.wall(id)).collect();
    assert_eq!(walls.len(), 3, "{}", h.state().status.text);
    assert_eq!(walls.iter().filter(|w| w.arc != 0.0).count(), 1, "a curved wall between the two");
}
