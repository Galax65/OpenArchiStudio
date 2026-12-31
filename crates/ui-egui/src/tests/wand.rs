//! The Magic Wand: a click takes the outline of what is drawn, or of the area it closes, for the tool in hand.

use super::*;

/// Two rooms side by side, with a free-standing block of walls in the second. Walls are 200 mm thick.
const ROOMS: &str = r#"type {"category": "wall", "name": "Plain", "thickness": 200}
wall {"points": [[0,0],[10000,0],[10000,5000],[0,5000],[0,0]], "type": "Plain"}
wall {"points": [[4000,0],[4000,5000]], "type": "Plain"}
wall {"points": [[6500,2000],[7500,2000],[7500,3000],[6500,3000],[6500,2000]], "type": "Plain"}"#;

/// The Magic Wand taken from the Info Box, and a click at `p`.
fn wand(h: &mut Harness<BimApp>, p: P2) {
    press(h, "Magic Wand");
    assert_eq!(h.state().shape(), openarchistudio_core::draw::Shape::Wand);
    click(h, p);
}

fn area(ring: &[P2]) -> f64 {
    openarchistudio_core::geom::area(ring).abs() / 1e6
}

#[test]
fn a_click_makes_a_floor_a_ceiling_and_a_shaft_of_the_area_round_the_pointer() {
    let mut h = app(ROOMS);
    // The first room, 3.8 by 4.8 m inside the walls.
    h.state_mut().set_tool(Tool::Floor);
    h.run();
    wand(&mut h, P2(2000.0, 2500.0));
    let m = &h.state().session.model;
    let floors = ids(&h, "floor");
    let Some(Element::Floor(f)) = m.elements.get(floors[0]) else { panic!("no floor: {}", h.state().status.text) };
    assert!((area(&f.boundary) - 18.24).abs() < 0.001 && f.openings.is_empty(), "{:?}", f.boundary);
    assert_eq!((floors.len(), h.state().selection.clone(), h.state().sketch.is_none()), (1, floors, true));
    // The second, 5.8 by 4.8 m, round the block standing in it.
    h.state_mut().set_tool(Tool::Ceiling);
    h.run();
    wand(&mut h, P2(5000.0, 2500.0));
    let Some(Element::Ceiling(c)) = h.state().session.model.elements.get(ids(&h, "ceiling")[0]) else { panic!("no ceiling") };
    assert!((area(&c.boundary) - 27.84).abs() < 0.001, "{:?}", c.boundary);
    assert_eq!(c.openings.len(), 1);
    assert!((area(&c.openings[0]) - 1.44).abs() < 0.001, "{:?}", c.openings);
    h.state_mut().set_tool(Tool::Shaft(None));
    h.run();
    wand(&mut h, P2(2000.0, 2500.0));
    assert_eq!(ids(&h, "shaft").len(), 1, "{}", h.state().status.text);
    h.state_mut().run("undo", json!({}));
    // One Undo takes it back.
    h.state_mut().run("undo", json!({}));
    h.run();
    assert_eq!((ids(&h, "ceiling").len(), ids(&h, "floor").len()), (0, 1));
}

#[test]
fn a_roof_made_with_the_wand_takes_the_options_bar_s_overhang() {
    let mut h = app(ROOMS);
    h.state_mut().set_tool(Tool::Roof);
    h.state_mut().roof_overhang = "300".into();
    h.run();
    wand(&mut h, P2(2000.0, 2500.0));
    let Some(Element::Roof(r)) = h.state().session.model.elements.get(ids(&h, "roof")[0]) else { panic!("no roof") };
    assert!((area(&r.boundary) - 4.4 * 5.4).abs() < 0.001, "{:?}", r.boundary);
}

#[test]
fn where_no_walls_close_round_the_pointer_nothing_is_made_and_the_status_says_so() {
    // Three walls: the south side is open.
    let mut h = app(r#"wall {"points": [[0,0],[0,5000],[10000,5000],[10000,0]]}"#);
    h.state_mut().set_tool(Tool::Floor);
    h.run();
    wand(&mut h, P2(5000.0, 2500.0));
    assert!(ids(&h, "floor").is_empty());
    assert!(h.state().status.error && h.state().status.text.contains("closes an area"), "{}", h.state().status.text);
    let sk = h.state().sketch.as_ref().unwrap();
    assert!(sk.lines.is_empty() && h.state().wand_in_hand(), "the wand stays in hand for another try");
}

#[test]
fn with_multiple_contours_the_wand_s_outlines_wait_for_finish() {
    let mut h = app(ROOMS);
    h.state_mut().set_tool(Tool::Floor);
    h.run();
    several_contours(&mut h);
    wand(&mut h, P2(2000.0, 2500.0));
    wand(&mut h, P2(2000.0, 2500.0));
    assert_eq!(h.state().sketch.as_ref().unwrap().lines.len(), 4, "the same outline goes in once");
    wand(&mut h, P2(5000.0, 2500.0));
    assert_eq!(h.state().sketch.as_ref().unwrap().lines.len(), 12);
    assert!(ids(&h, "floor").is_empty());
    h.state_mut().finish_sketch();
    h.run();
    assert_eq!(ids(&h, "floor").len(), 2);
}

#[test]
fn walls_and_a_detail_line_are_made_round_an_area() {
    let mut h = app(ROOMS);
    let before = ids(&h, "wall").len();
    h.state_mut().set_tool(Tool::Wall(Vec::new()));
    h.run();
    wand(&mut h, P2(2000.0, 2500.0));
    assert_eq!(ids(&h, "wall").len(), before + 4, "{}", h.state().status.text);
    h.state_mut().run("undo", json!({}));
    h.state_mut().set_tool(Tool::DetailLine(Vec::new()));
    h.run();
    wand(&mut h, P2(2000.0, 2500.0));
    let Some(Element::DetailLine(l)) = h.state().session.model.elements.get(ids(&h, "line")[0]) else { panic!("no line") };
    assert!(l.curve.is_closed() && (l.curve.length() - 17200.0).abs() < 0.01, "{:?}", l.curve);
}

#[test]
fn an_edge_of_any_element_gives_its_whole_outline() {
    // A fill with a round side, and lines that close a triangle: no walls at all.
    let mut h = app(
        r#"filled_region {"view": 100000, "sketch": [{"start": [0,0], "end": [4000,0]}, {"start": [4000,0], "end": [4000,3000]}, {"start": [4000,3000], "end": [0,3000]}, {"start": [0,3000], "end": [0,0], "arc": 90}]}
detail_line {"view": 100000, "start": [6000,0], "end": [9000,0]}
detail_line {"view": 100000, "start": [9000,3000], "end": [9000,0]}
detail_line {"view": 100000, "start": [9000,3000], "end": [6000,0]}"#,
    );
    assert_eq!((ids(&h, "region").len(), ids(&h, "line").len()), (1, 3));
    h.state_mut().set_tool(Tool::Floor);
    h.run();
    wand(&mut h, P2(2000.0, 0.0));
    let floor = |h: &Harness<BimApp>, i: usize| match h.state().session.model.elements.get(ids(h, "floor")[i]) {
        Some(Element::Floor(f)) => f.clone(),
        _ => panic!("no floor: {}", h.state().status.text),
    };
    let f = floor(&h, 0);
    assert_eq!(f.sketch.len(), 4);
    assert!(f.sketch.iter().any(|l| l.curve.kind() == "arc"), "the arc stays one: {:?}", f.sketch);
    // Inside the lines, and by one of them.
    h.state_mut().set_tool(Tool::Floor);
    h.run();
    wand(&mut h, P2(8000.0, 1000.0));
    assert!((area(&floor(&h, 1).boundary) - 4.5).abs() < 0.001);
    h.state_mut().set_tool(Tool::Wall(Vec::new()));
    h.run();
    wand(&mut h, P2(9000.0, 1500.0));
    assert_eq!(ids(&h, "wall").len(), 3, "{}", h.state().status.text);
}

#[test]
fn a_filled_region_is_sketched_from_the_walls_and_an_open_run_stays_open() {
    let mut h = app(r#"wall {"points": [[0,0],[5000,0],[5000,4000]]}"#);
    h.state_mut().start_sketch(crate::sketch::Of::Region { view: 100000, masking: false }, Vec::new());
    h.run();
    wand(&mut h, P2(2500.0, 0.0));
    assert_eq!(h.state().sketch.as_ref().unwrap().lines.len(), 2, "both walls, along their lines");
    assert!(h.state().status.text.contains("open"), "{}", h.state().status.text);
}

#[test]
fn an_area_already_covered_by_a_floor_is_found_the_same() {
    let mut h = app(ROOMS);
    for tool in [Tool::Floor, Tool::Ceiling] {
        h.state_mut().set_tool(tool);
        h.run();
        wand(&mut h, P2(5000.0, 2500.0));
    }
    let m = &h.state().session.model;
    let (Some(Element::Floor(f)), Some(Element::Ceiling(c))) = (m.elements.get(ids(&h, "floor")[0]), m.elements.get(ids(&h, "ceiling")[0]))
    else {
        panic!("{}", h.state().status.text)
    };
    assert!((area(&f.boundary) - area(&c.boundary)).abs() < 0.001 && c.openings.len() == 1, "{:?}", c.boundary);
}

#[test]
fn a_shape_puts_the_wand_down_and_space_keeps_its_use() {
    let mut h = app(ROOMS);
    assert!(h.query_by_label("Magic Wand").is_none());
    h.state_mut().set_tool(Tool::Floor);
    h.run();
    press(&mut h, "Magic Wand");
    let plan = h.state().sheet;
    h.state_mut().sheet = Sheet::View3D;
    assert_eq!(h.state().shape(), openarchistudio_core::draw::Shape::Line);
    h.state_mut().sheet = plan;
    assert!(h.state().wand_in_hand());
    press(&mut h, "Rectangle");
    assert!(!h.state().wand_in_hand());
    // Space keeps turning the Offset's side.
    key(&mut h, Key::Space);
    assert!(h.state().drawing.offset_flip);
}
