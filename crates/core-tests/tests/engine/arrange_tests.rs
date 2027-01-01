//! Align and Distribute: `arrange`, over the boxes of elements in the axes of a view.
use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::model::Element;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn err(s: &mut Session, p: Value) -> String {
    s.execute("arrange", &p).err().unwrap_or_else(|| panic!("arrange {p} was accepted"))
}

fn made(s: &mut Session, id: &str, p: Value) -> u64 {
    let r = run(s, id, p);
    r["id"].as_u64().or_else(|| r["ids"][0].as_u64()).unwrap_or_else(|| panic!("{id}: {r}"))
}

fn column(s: &mut Session, x: f64, y: f64) -> u64 {
    made(s, "column", json!({"at": [x, y]}))
}

fn at(s: &Session, id: u64) -> P2 {
    match s.model.elements.get(id) {
        Some(Element::Text(n)) => n.at,
        Some(e) => e.column().unwrap_or_else(|| panic!("{id} is no column")).at,
        None => panic!("no {id}"),
    }
}

fn near(a: P2, b: P2) -> bool {
    a.dist(b) < 0.01
}

/// Columns of one type, so their boxes are as large and their points line up as their edges do.
fn scattered() -> (Session, [u64; 4]) {
    let mut s = Session::new();
    let ids = [(0.0, 5000.0), (1000.0, 4000.0), (7000.0, 500.0), (9000.0, 0.0)].map(|(x, y)| column(&mut s, x, y));
    (s, ids)
}

#[test]
fn each_side_is_the_outermost_elements() {
    for (align, want) in [
        ("left", [(0.0, 5000.0), (0.0, 4000.0), (0.0, 500.0), (0.0, 0.0)]),
        ("right", [(9000.0, 5000.0), (9000.0, 4000.0), (9000.0, 500.0), (9000.0, 0.0)]),
        ("top", [(0.0, 5000.0), (1000.0, 5000.0), (7000.0, 5000.0), (9000.0, 5000.0)]),
        ("bottom", [(0.0, 0.0), (1000.0, 0.0), (7000.0, 0.0), (9000.0, 0.0)]),
        ("center_horizontally", [(0.0, 2500.0), (1000.0, 2500.0), (7000.0, 2500.0), (9000.0, 2500.0)]),
        ("center_vertically", [(4500.0, 5000.0), (4500.0, 4000.0), (4500.0, 500.0), (4500.0, 0.0)]),
    ] {
        let (mut s, ids) = scattered();
        run(&mut s, "arrange", json!({"ids": ids, "align": align}));
        for (id, (x, y)) in ids.into_iter().zip(want) {
            assert!(near(at(&s, id), P2(x, y)), "{align}: {:?}, not {x}, {y}", at(&s, id));
        }
    }
}

#[test]
fn edges_line_up_whatever_the_sizes_and_one_undo_takes_it_back() {
    let mut s = Session::new();
    let base = s.model.default_type("column").unwrap().to_string();
    run(&mut s, "type", json!({"category": "column", "name": "Wide", "from": base, "width": 800, "depth": 800}));
    run(&mut s, "type", json!({"category": "column", "name": "Thin", "from": base, "width": 200, "depth": 200}));
    let a = made(&mut s, "column", json!({"at": [0, 0], "type": "Wide"}));
    let b = made(&mut s, "column", json!({"at": [3000, 3000], "type": "Thin"}));
    let r = run(&mut s, "arrange", json!({"ids": [a, b], "align": "left"}));
    assert_eq!(r["moved"], json!([b]), "the outermost stays");
    assert!(near(at(&s, b), P2(-300.0, 3000.0)), "{:?}", at(&s, b));
    run(&mut s, "undo", json!({}));
    assert!(near(at(&s, b), P2(3000.0, 3000.0)));
}

#[test]
fn distributing_keeps_the_ends_and_spaces_the_centres() {
    let (mut s, ids) = scattered();
    // In no order of theirs.
    run(&mut s, "arrange", json!({"ids": [ids[2], ids[0], ids[3], ids[1]], "distribute": "x"}));
    let xs = ids.map(|id| at(&s, id));
    for (p, want) in xs.into_iter().zip([P2(0.0, 5000.0), P2(3000.0, 4000.0), P2(6000.0, 500.0), P2(9000.0, 0.0)]) {
        assert!(near(p, want), "{p:?}, not {want:?}");
    }
    let (mut s, ids) = scattered();
    run(&mut s, "arrange", json!({"ids": ids, "distribute": "xy"}));
    for (i, id) in ids.into_iter().enumerate() {
        let want = P2(3000.0 * i as f64, 5000.0 - 5000.0 / 3.0 * i as f64);
        assert!(near(at(&s, id), want), "{:?}, not {want:?}", at(&s, id));
    }
    let (mut s, ids) = scattered();
    let r = run(&mut s, "arrange", json!({"ids": ids[..2], "distribute": "y"}));
    assert_eq!(r["moved"], json!([]), "two ends and nothing between");
}

#[test]
fn distributing_on_a_rising_diagonal_keeps_both_pinned_ends() {
    let mut s = Session::new();
    let [middle, last, first] = [1200.0, 6000.0, 0.0].map(|x| column(&mut s, x, x));
    run(&mut s, "pin", json!({"ids": [first, last]}));
    for ids in [[middle, first, last], [last, first, middle]] {
        let r = run(&mut s, "arrange", json!({"ids": ids, "distribute": "xy"}));
        assert_eq!(r["moved"], json!([middle]));
        assert!(near(at(&s, middle), P2(3000.0, 3000.0)));
        run(&mut s, "undo", json!({}));
        assert!(near(at(&s, middle), P2(1200.0, 1200.0)));
    }
}

#[test]
fn a_selection_group_goes_as_one() {
    let (mut s, [a, b, c, d]) = scattered();
    run(&mut s, "selection_groups", json!({"ids": [b, c], "action": "group"}));
    // One member names the whole group: its box runs from b to c.
    run(&mut s, "arrange", json!({"ids": [a, b, d], "align": "left"}));
    assert!(near(at(&s, b), P2(0.0, 4000.0)) && near(at(&s, c), P2(6000.0, 500.0)), "{:?} {:?}", at(&s, b), at(&s, c));
    let e = err(&mut s, json!({"ids": [b, c], "align": "left"}));
    assert!(e.contains("at least two"), "{e}");
    run(&mut s, "arrange", json!({"ids": [b, c], "align": "left", "ungrouped": true}));
    assert!(near(at(&s, c), P2(0.0, 500.0)));
}

/// Two windows of one wall, seen from the south.
fn facade() -> (Session, u64, [u64; 3]) {
    let mut s = Session::new();
    made(&mut s, "wall", json!({"points": [[0, 0], [12000, 0]], "height": 3000}));
    let w = [(1500, 900), (4000, 1100), (10000, 700)].map(|(x, sill)| made(&mut s, "window", json!({"at": [x, 0], "sill": sill})));
    let view = made(&mut s, "elevation", json!({"facing": "south"}));
    (s, view, w)
}

fn opening(s: &Session, id: u64) -> (f64, f64) {
    match s.model.elements.get(id) {
        Some(Element::Window(o)) => (o.offset, o.sill),
        _ => panic!("{id} is no window"),
    }
}

#[test]
fn windows_line_up_and_spread_in_an_elevation() {
    let (mut s, view, w) = facade();
    run(&mut s, "arrange", json!({"ids": w, "view": view, "align": "top"}));
    for id in w {
        assert!((opening(&s, id).1 - 1100.0).abs() < 0.01, "{:?}", opening(&s, id));
    }
    run(&mut s, "arrange", json!({"ids": w, "view": view, "distribute": "x"}));
    let at = w.map(|id| opening(&s, id).0);
    assert!((at[1] - 5750.0).abs() < 0.01 && (at[0] - 1500.0).abs() < 0.01 && (at[2] - 10000.0).abs() < 0.01, "{at:?}");
    let e = err(&mut s, json!({"ids": w, "align": "top", "view": "nowhere"}));
    assert!(e.contains("nowhere"), "{e}");
}

#[test]
fn a_window_slides_in_its_wall_and_never_leaves_it() {
    let (mut s, _, w) = facade();
    run(&mut s, "arrange", json!({"ids": w, "distribute": "x"}));
    assert!((opening(&s, w[1]).0 - 5750.0).abs() < 0.01);
    made(&mut s, "wall", json!({"points": [[0, 5000], [12000, 5000]], "height": 3000}));
    let other = made(&mut s, "window", json!({"at": [6000, 5000]}));
    let before = s.model.clone();
    let e = err(&mut s, json!({"ids": [w[0], other], "align": "top"}));
    assert!(e.contains("host wall"), "{e}");
    assert_eq!(s.model, before);
}

/// A wall chosen with its own window carries it: the two are one thing to line up.
#[test]
fn a_wall_carries_its_openings() {
    let (mut s, _, w) = facade();
    let wall = made(&mut s, "wall", json!({"points": [[3000, 6000], [9000, 6000]], "height": 3000}));
    let inside = made(&mut s, "window", json!({"at": [5000, 6000]}));
    let c = column(&mut s, 0.0, 9000.0);
    run(&mut s, "arrange", json!({"ids": [wall, inside, c], "align": "right"}));
    assert!((opening(&s, inside).0 - 2000.0).abs() < 0.01, "where it was along its wall");
    assert!(at(&s, c).0 > 8000.0, "{:?}", at(&s, c));
    assert!((opening(&s, w[0]).0 - 1500.0).abs() < 0.01);
}

#[test]
fn left_is_the_left_of_a_turned_plan() {
    let (mut s, ids) = scattered();
    let level = s.model.levels()[0].0;
    run(&mut s, "graphics", json!({"view": level, "rotation": 90}));
    // Turned a quarter counter-clockwise, the model's north is the screen's left.
    run(&mut s, "arrange", json!({"ids": ids, "view": level, "align": "left"}));
    for (id, x) in ids.into_iter().zip([0.0, 1000.0, 7000.0, 9000.0]) {
        assert!(near(at(&s, id), P2(x, 5000.0)), "{:?}", at(&s, id));
    }
}

#[test]
fn texts_line_up_by_what_they_letter() {
    let mut s = Session::new();
    let level = s.model.levels()[0].0;
    let a = made(&mut s, "text", json!({"view": level, "at": [0, 0], "text": "A longer note"}));
    let b = made(&mut s, "text", json!({"view": level, "at": [5000, 3000], "text": "Note"}));
    run(&mut s, "arrange", json!({"ids": [a, b], "align": "right"}));
    let right = |s: &Session, id: u64| match s.model.elements.get(id) {
        Some(Element::Text(n)) => openarchistudio_core::render::note_box(&s.model, n)[1].0,
        _ => panic!("no note"),
    };
    assert!((right(&s, a) - right(&s, b)).abs() < 0.01);
}

#[test]
fn what_cannot_move_is_said_and_nothing_else_moves() {
    let (mut s, ids) = scattered();
    let level = s.model.levels()[0].0;
    let r = run(&mut s, "arrange", json!({"ids": [ids[0], ids[1], level], "align": "top"}));
    assert_eq!(r["skipped"], json!([level]));
    run(&mut s, "pin", json!({"ids": [ids[3]]}));
    let before = s.model.clone();
    let e = err(&mut s, json!({"ids": ids, "align": "left"}));
    assert!(e.contains("pinned"), "{e}");
    assert_eq!(s.model, before);
    // Pinned where the others come to, it needs no move.
    run(&mut s, "arrange", json!({"ids": ids, "align": "right"}));
    for p in [
        json!({"ids": ids}),
        json!({"ids": ids, "align": "left", "distribute": "x"}),
        json!({"ids": ids, "align": "middle"}),
        json!({"ids": ids, "distribute": "z"}),
        json!({"ids": [ids[0]], "align": "left"}),
        json!({"ids": ids, "align": "left", "to": 5}),
    ] {
        err(&mut s, p);
    }
}
