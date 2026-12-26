//! A component object's `fill` symbol, a filled area its plan draws under its lines, and a symbol's own `color`: read and written,
//! worked out for a type, drawn (on screen, in SVG and in DXF) and overridden by a view.

use serde_json::{Value, json};

use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::model::Id;
use openarchistudio_core::object::{Expr, Fill, Mark, Symbol};
use openarchistudio_core::render::{self, Drawing, PAPER, Prim, Rgb, View};

const YELLOW: [u8; 3] = [255, 210, 0];
const INK: Rgb = Rgb(25, 25, 25);

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A plan of Level 1 round (1000, 1000): a px a mm, 800 px square.
fn view() -> View {
    View { angle: 0.0, scale: 1.0, cx: 1000.0, cy: 1000.0, width: 800, height: 800 }
}

fn plan(s: &Session) -> Drawing {
    render::draw(&s.model, 100000, view())
}

fn pixel(d: &Drawing, p: P2) -> Rgb {
    let pm = tiny_skia::Pixmap::decode_png(&render::png(d).unwrap()).unwrap();
    let (x, y) = d.view.px(p);
    let c = pm.pixel(x as u32, y as u32).unwrap();
    Rgb(c.red(), c.green(), c.blue())
}

/// What `id` draws: each primitive, in the order drawn.
fn owned(d: &Drawing, id: Id) -> Vec<&Prim> {
    d.prims.iter().zip(&d.owners).filter(|(_, o)| **o == Some(id)).map(|(p, _)| p).collect()
}

fn is_yellow(c: Rgb) -> bool {
    c.0 > 230 && (190..=225).contains(&c.1) && c.2 < 40
}

/// A quarter of a circle of radius `r` from `from` degrees, as points round from the centre: a pie slice, as a loop.
fn slice(r: f64, from: f64) -> Vec<[f64; 2]> {
    let mut pts = vec![[0.0, 0.0]];
    for k in 0..=8 {
        let a = (from + 90.0 * k as f64 / 8.0).to_radians();
        pts.push([(r * a.cos() * 1000.0).round() / 1000.0, (r * a.sin() * 1000.0).round() / 1000.0]);
    }
    pts
}

/// The luminaire of issue #472, as German electrical plans draw it: a circle with an X, the two opposite quarters between
/// its arms above and below filled solid yellow, the outline and the X black.
fn luminaire() -> Value {
    let d = 200.0 * std::f64::consts::FRAC_1_SQRT_2;
    json!({"name": "Luminaire", "category": "lighting", "types": {"Standard": {}},
    "symbols": [
        {"fill": {"rings": [slice(200.0, 45.0)]}, "color": YELLOW},
        {"fill": {"rings": [slice(200.0, 225.0)]}, "color": YELLOW},
        {"arc": {"centre": [0, 0], "radius": 200, "from": 0, "to": 360}},
        {"line": [[-d, -d], [d, d]]},
        {"line": [[-d, d], [d, -d]]}
    ]})
}

fn place(s: &mut Session, object: &str) -> Id {
    run(s, "component", json!({"object": object, "at": [1000, 1000]}))["id"].as_u64().unwrap()
}

#[test]
fn the_luminaire_fills_two_quadrants_yellow_under_black_lines() {
    let mut s = Session::new();
    run(&mut s, "object", luminaire());
    let id = place(&mut s, "Luminaire");
    let d = plan(&s);
    let prims = owned(&d, id);
    let fills: Vec<usize> = (0..prims.len()).filter(|i| matches!(prims[*i], Prim::Fill { .. })).collect();
    let lines: Vec<usize> = (0..prims.len()).filter(|i| matches!(prims[*i], Prim::Line { .. })).collect();
    assert_eq!(fills.len(), 2, "a fill for each quadrant");
    assert!(lines.len() >= 3, "the circle and the X: {}", lines.len());
    // The fills first, under every line.
    assert!(fills.iter().all(|f| lines.iter().all(|l| f < l)), "fills {fills:?} under lines {lines:?}");
    for p in &prims {
        match p {
            Prim::Fill { color, .. } => assert!(is_yellow(*color), "{color:?}"),
            Prim::Line { color, .. } => assert_eq!(*color, INK, "the outline and the X stay black"),
            _ => {}
        }
    }
    // On paper: the quarters above and below yellow, those left and right white, the X black along the yellow's edges.
    let at = |x: f64, y: f64| pixel(&d, P2(1000.0 + x, 1000.0 + y));
    assert!(is_yellow(at(0.0, 110.0)), "{:?}", at(0.0, 110.0));
    assert!(is_yellow(at(0.0, -110.0)), "{:?}", at(0.0, -110.0));
    assert_eq!(at(110.0, 0.0), PAPER);
    assert_eq!(at(-110.0, 0.0), PAPER);
    let on_x = at(100.0, 100.0);
    assert!(on_x.0 < 100 && on_x.1 < 100 && on_x.2 < 100, "the X is drawn over the fill: {on_x:?}");
    let on_circle = at(0.0, -200.0);
    assert!(on_circle.0 < 100, "the outline: {on_circle:?}");
}

#[test]
fn a_region_and_a_colour_are_read_and_written_and_left_out_when_unset() {
    let y = Symbol {
        fill: Some(Fill {
            rings: vec![vec![
                [Expr::Number(0.0), Expr::Number(0.0)],
                [Expr::Formula("W".into()), Expr::Number(0.0)],
                [Expr::Formula("W".into()), Expr::Formula("W / 2".into())],
            ]],
            type_name: None,
            pattern: Some("Diagonal Up".into()),
            ..Fill::default()
        }),
        color: Some([1, 2, 3]),
        ..Symbol::default()
    };
    let v = serde_json::to_value(&y).unwrap();
    assert_eq!(v, json!({"fill": {"rings": [[[0.0, 0.0], ["W", 0.0], ["W", "W / 2"]]], "pattern": "Diagonal Up"}, "color": [1, 2, 3]}));
    assert_eq!(serde_json::from_value::<Symbol>(v).unwrap(), y);
    // Solid (no pattern) and no colour: neither key written, so a symbol without them is as it always was.
    let plain = Symbol { fill: Some(Fill { pattern: None, ..y.fill.clone().unwrap() }), color: None, ..Symbol::default() };
    let v = serde_json::to_value(&plain).unwrap();
    assert!(v.get("color").is_none() && v["fill"].get("pattern").is_none(), "{v}");
    let line = serde_json::to_value(Symbol { line: vec![[Expr::Number(0.0), Expr::Number(0.0)]], ..Symbol::default() }).unwrap();
    assert_eq!(line, json!({"line": [[0.0, 0.0]]}));
    // An object with them goes through a project file and back.
    let mut s = Session::new();
    run(&mut s, "object", luminaire());
    let text = serde_json::to_string(&s.model).unwrap();
    let (back, left_out) = openarchistudio_core::model::Model::read(&text).unwrap();
    assert!(left_out.is_empty(), "{left_out:?}");
    assert_eq!(back.objects["Luminaire"].symbols, s.model.objects["Luminaire"].symbols);
    assert_eq!(back.objects["Luminaire"].symbols[0].color, Some(YELLOW));
}

#[test]
fn a_region_is_worked_out_from_its_formulas_for_each_type() {
    let mut s = Session::new();
    run(
        &mut s,
        "object",
        json!({"name": "Plate", "category": "generic", "parameters": [{"name": "W", "value": 300}],
        "types": {"Small": {}, "Large": {"W": 500}},
        "symbols": [{"fill": {"rings": [[[0, 0], ["W", 0], ["W", "W / 2"], [0, "W / 2"]]]}, "color": [0, 128, 255], "subcategory": null}]}),
    );
    let f = &s.model.objects["Plate"];
    let marks = |t: &str| f.values(t, &Default::default()).and_then(|v| f.marks_tagged(&v)).unwrap();
    let small = marks("Small");
    assert_eq!(small.len(), 1);
    let (Mark::Fill { rings, pattern, .. }, sub, color) = &small[0] else { panic!("a fill: {small:?}") };
    assert_eq!(rings, &vec![vec![P2(0.0, 0.0), P2(300.0, 0.0), P2(300.0, 150.0), P2(0.0, 150.0)]]);
    assert_eq!(
        (pattern, sub, color),
        (&None, &None, &openarchistudio_core::object::Ink { color: Some([0, 128, 255]), ..Default::default() })
    );
    let (Mark::Fill { rings, .. }, ..) = &marks("Large")[0] else { panic!() };
    assert_eq!(rings[0][2], P2(500.0, 250.0));
}

#[test]
fn a_symbol_draws_in_a_pen_of_the_views_set_that_its_object_chooses() {
    let mut s = Session::new();
    let object = |pen: Value| {
        json!({"name": "Marked", "category": "generic", "types": {"A": {}},
            "parameters": [{"name": "Outline Pen", "kind": "integer", "value": 3, "instance": true}],
            "symbols": [
                {"fill": {"rings": [[[-200, -200], [200, -200], [200, 200], [-200, 200]]]}, "mask": true, "pen": 4},
                {"line": [[-200, 0], [200, 0]], "pen": pen},
                {"line": [[0, -200], [0, 200]], "pen": 0},
                {"dot": {"centre": [0, 0], "radius": 20}}]})
    };
    run(&mut s, "object", object(json!("if(Outline Pen > 9, 0, Outline Pen)")));
    place(&mut s, "Marked");
    let id = *s.model.elements.iter().find(|(_, e)| matches!(e, openarchistudio_core::model::Element::Component(_))).unwrap().0;
    let drawn = |s: &Session| -> Vec<Rgb> {
        owned(&plan(s), id)
            .iter()
            .map(|p| match p {
                Prim::Line { color, .. } | Prim::Fill { color, .. } => *color,
                _ => PAPER,
            })
            .collect()
    };
    // The project's own set to begin with; what names no pen is as it always was.
    let numbered = |n: u8| {
        let [r, g, b] = s.model.pen_sets.sets[&s.model.pen_set(100000)].entry(n).unwrap().rgb;
        Rgb(r, g, b)
    };
    assert_eq!(drawn(&s), [numbered(4), numbered(3), INK, INK]);
    let entry = |number: u8, rgb: [u8; 3]| json!({"number": number, "entry": {"rgb": rgb, "mm": 0.5, "description": ""}});
    let mut first = entry(3, [200, 0, 0]);
    (first["view"], first["save_as"]) = (json!(100000), json!("Plan"));
    let set = run(&mut s, "pen_sets", first)["set"].clone();
    for (number, rgb) in [(4, [240, 230, 200]), (7, [0, 0, 200])] {
        let mut next = entry(number, rgb);
        next["set"] = if set.is_null() { json!(s.model.pen_set(100000)) } else { set.clone() };
        run(&mut s, "pen_sets", next);
    }
    run(&mut s, "pen_sets", json!({"ids": [id], "number": 7}));
    let (beige, red, blue) = (Rgb(240, 230, 200), Rgb(200, 0, 0), Rgb(0, 0, 200));
    let own = drawn(&s);
    assert_eq!(own[..3], [beige, red, blue], "a mask in its pen, a line in its own and one in the element's");
    run(&mut s, "modify", json!({"id": id, "params": {"Outline Pen": 12}}));
    assert_eq!(drawn(&s)[1], blue, "a number under 1 leaves the element's pen");
    // Renamed with its parameter, and kept in the file.
    run(&mut s, "object", json!({"name": "Marked", "parameter": {"name": "Outline Pen", "rename": "Pen"}}));
    let pen = serde_json::to_value(&s.model.objects["Marked"].symbols[1]).unwrap()["pen"].clone();
    assert_eq!(pen, "if(Pen > 9, 0, Pen)");
    let bad = s.execute("object", &object(json!("Nothing"))).unwrap_err();
    assert!(bad.contains("symbol 2") && bad.contains("Nothing"), "{bad}");
    let mut paper = object(json!(1));
    paper["category"] = json!("annotation");
    let bad = s.execute("object", &paper).unwrap_err();
    assert!(bad.contains("symbol"), "{bad}");
}

#[test]
fn a_region_nests_its_loops_as_a_filled_regions_sketch_does() {
    let mut s = Session::new();
    // A 400 square with a 200 square hole, and a 100 island in the hole.
    let sq = |h: f64| json!([[-h, -h], [h, -h], [h, h], [-h, h]]);
    run(
        &mut s,
        "object",
        json!({"name": "Ring", "category": "generic", "types": {"A": {}},
        "symbols": [{"fill": {"rings": [sq(200.0), sq(100.0), sq(50.0)]}, "color": YELLOW}]}),
    );
    place(&mut s, "Ring");
    let d = plan(&s);
    let at = |x: f64, y: f64| pixel(&d, P2(1000.0 + x, 1000.0 + y));
    assert!(is_yellow(at(150.0, 0.0)), "the outline less its hole: {:?}", at(150.0, 0.0));
    assert_eq!(at(75.0, 0.0), PAPER, "the hole");
    assert!(is_yellow(at(0.0, 0.0)), "the island in it: {:?}", at(0.0, 0.0));
    assert_eq!(at(300.0, 0.0), PAPER, "outside");
}

#[test]
fn a_region_that_crosses_itself_or_has_too_few_points_is_refused() {
    let mut s = Session::new();
    let object = |rings: Value| json!({"name": "Bad", "category": "generic", "types": {"A": {}}, "symbols": [{"fill": {"rings": rings}}]});
    let e = s.execute("object", &object(json!([[[0, 0], [100, 100], [100, 0], [0, 100]]]))).unwrap_err();
    assert!(e.contains("symbol 1") && e.contains("fill"), "{e}");
    let e = s.execute("object", &object(json!([[[0, 0], [100, 0]]]))).unwrap_err();
    assert!(e.contains("3 to"), "{e}");
    let e = s.execute("object", &object(json!([]))).unwrap_err();
    assert!(e.contains("1 to"), "{e}");
    // A region and a line together are two parts of one symbol.
    let both = json!({"name": "Bad", "category": "generic", "types": {"A": {}},
        "symbols": [{"line": [[0, 0], [1, 1]], "fill": {"rings": [[[0, 0], [100, 0], [0, 100]]]}}]});
    let e = s.execute("object", &both).unwrap_err();
    assert!(e.contains("one of them"), "{e}");
    let named = json!({"name": "Bad", "category": "generic", "types": {"A": {}},
        "symbols": [{"fill": {"rings": [[[0, 0], [100, 0], [0, 100]]], "pattern": " "}}]});
    let e = s.execute("object", &named).unwrap_err();
    assert!(e.contains("pattern"), "{e}");
    assert!(!s.model.objects.contains_key("Bad"));
}

#[test]
fn a_hidden_region_or_one_left_out_at_the_views_detail_level_is_not_drawn() {
    let mut s = Session::new();
    run(
        &mut s,
        "object",
        json!({"name": "Lamp", "category": "lighting", "parameters": [{"name": "Lit", "kind": "yesno", "value": 1, "instance": true}],
        "types": {"A": {}},
        "symbols": [
            {"fill": {"rings": [[[0, 0], [200, 0], [200, 200], [0, 200]]]}, "color": YELLOW, "visible": "Lit"},
            {"fill": {"rings": [[[-200, -200], [0, -200], [0, 0], [-200, 0]]]}, "color": YELLOW, "visibility": {"coarse": true, "medium": false, "fine": false}}
        ]}),
    );
    let id = place(&mut s, "Lamp");
    let fills = |s: &Session| owned(&plan(s), id).iter().filter(|p| matches!(p, Prim::Fill { .. })).count();
    assert_eq!(fills(&s), 1, "the first at Medium; the second only at Coarse");
    run(&mut s, "modify", json!({"id": id, "params": {"Lit": 0}}));
    assert_eq!(fills(&s), 0, "Visible off");
    run(&mut s, "detail", json!({"view": "Level 1", "detail": "coarse"}));
    assert_eq!(fills(&s), 1, "the Coarse one");
}

#[test]
fn a_views_override_that_sets_a_colour_wins_over_a_symbols_colour() {
    let mut s = Session::new();
    run(&mut s, "object", luminaire());
    let id = place(&mut s, "Luminaire");
    let colours = |s: &Session| {
        let d = plan(s);
        let (mut lines, mut fills) = (Vec::new(), Vec::new());
        for p in owned(&d, id) {
            match p {
                Prim::Line { color, .. } => lines.push(*color),
                Prim::Fill { color, .. } => fills.push(*color),
                _ => {}
            }
        }
        (lines, fills)
    };
    // Lines red: the outline and the X turn red, the fills keep the symbol's yellow.
    run(&mut s, "graphics", json!({"view": "Level 1", "elements": {id.to_string(): {"projection": {"color": [200, 0, 0]}}}}));
    let (lines, fills) = colours(&s);
    assert!(lines.iter().all(|c| *c == Rgb(200, 0, 0)), "{lines:?}");
    assert!(fills.iter().all(|c| is_yellow(*c)), "{fills:?}");
    // A fill colour too: the regions take it.
    run(
        &mut s,
        "graphics",
        json!({"view": "Level 1", "elements": {id.to_string(): {"projection": {"color": [200, 0, 0], "fill": [0, 0, 200]}}}}),
    );
    let (_, fills) = colours(&s);
    assert!(fills.iter().all(|c| *c == Rgb(0, 0, 200)), "{fills:?}");
    // Its category's halftone fades the symbol's yellow as it fades the rest.
    run(&mut s, "graphics", json!({"view": "Level 1", "elements": {id.to_string(): null}, "categories": {"lighting": {"halftone": true}}}));
    let (_, fills) = colours(&s);
    assert!(fills.iter().all(|c| !is_yellow(*c) && c.2 > 40), "faded toward the paper: {fills:?}");
}

#[test]
fn a_symbols_colour_draws_its_lines_dots_and_text_too() {
    let mut s = Session::new();
    run(
        &mut s,
        "object",
        json!({"name": "Socket", "category": "outlet", "types": {"A": {}},
        "symbols": [
            {"line": [[0, 0], [100, 0]], "color": [220, 0, 0]},
            {"dot": {"centre": [0, 100], "radius": 20}, "color": [220, 0, 0]},
            {"text": {"at": [0, -100], "height": 60, "value": "S"}, "color": [220, 0, 0]},
            {"line": [[0, 0], [0, 100]]}
        ]}),
    );
    let id = place(&mut s, "Socket");
    let d = plan(&s);
    let red: Vec<Rgb> = owned(&d, id)
        .into_iter()
        .filter_map(|p| match p {
            Prim::Line { color, .. } | Prim::Fill { color, .. } => Some(*color),
            _ => None,
        })
        .collect();
    assert_eq!(red.iter().filter(|c| **c == Rgb(220, 0, 0)).count(), red.len() - 1, "all but the last line: {red:?}");
    assert!(red.contains(&INK));
}

#[test]
fn a_patterned_region_is_hatched_in_its_colour_and_an_unknown_pattern_fills_solid() {
    let mut s = Session::new();
    let fam = |pattern: &str| {
        json!({"name": "Hatch", "category": "generic", "types": {"A": {}},
        "symbols": [{"fill": {"rings": [[[0, 0], [300, 0], [300, 300], [0, 300]]], "pattern": pattern}, "color": [0, 150, 0]}]})
    };
    run(&mut s, "object", fam("Diagonal Up"));
    let id = place(&mut s, "Hatch");
    let d = plan(&s);
    let prims = owned(&d, id);
    assert!(!prims.iter().any(|p| matches!(p, Prim::Fill { .. })), "hatched, not filled");
    assert!(prims.iter().filter(|p| matches!(p, Prim::Line { color: Rgb(0, 150, 0), .. })).count() >= 2, "its lines in green");
    run(&mut s, "object", fam("No Such Pattern"));
    let d = plan(&s);
    assert!(owned(&d, id).iter().any(|p| matches!(p, Prim::Fill { color: Rgb(0, 150, 0), .. })), "filled solid");
    assert!(d.notes.iter().any(|n| n.contains("No Such Pattern")), "{:?}", d.notes);
}

#[test]
fn a_doors_region_in_opening_goes_with_doors_opening() {
    let mut s = Session::new();
    run(
        &mut s,
        "object",
        json!({"name": "Marked Door", "category": "door", "types": {"A": {}},
        "parameters": [{"name": "Width", "value": 900}, {"name": "Height", "value": 2100}],
        "forms": [{"profile": [["-Width / 2", -40], ["Width / 2", -40], ["Width / 2", 40], ["-Width / 2", 40]], "from": 0, "to": "Height"}],
        "symbols": [{"fill": {"rings": [[[-300, 200], [300, 200], [300, 600], [-300, 600]]]}, "color": YELLOW, "subcategory": "Opening"}]}),
    );
    run(&mut s, "wall", json!({"points": [[0, 1000], [2000, 1000]]}));
    let id = run(&mut s, "door", json!({"at": [1000, 1000], "object": "Marked Door"}))["id"].as_u64().unwrap();
    let marks = s.model.opening_marks(&s.model.elements[&id]);
    assert!(marks.iter().any(|(m, sub, c)| matches!(m, Mark::Fill { .. }) && *sub == Some("dooropening") && c.color == Some(YELLOW)));
    let fills = |s: &Session| owned(&plan(s), id).iter().filter(|p| matches!(p, Prim::Fill { color, .. } if is_yellow(*color))).count();
    assert_eq!(fills(&s), 1);
    run(&mut s, "graphics", json!({"view": "Level 1", "hide": ["dooropening"]}));
    assert_eq!(fills(&s), 0, "hidden with Doors > Opening");
}

/// One `fill` for both kinds of object: an annotation's takes a filled region `type`, a component's a fill `pattern`, and a
/// symbol's `color` draws either.
#[test]
fn an_annotations_fill_draws_in_its_colour_and_each_object_takes_its_own_key() {
    let mut s = Session::new();
    // A sub-millimetre paper mark. The hole precedes its outline and contains an island.
    let square = |r: f64| json!([[-r, -r], [r, -r], [r, r], [-r, r]]);
    let ring = json!([square(0.2), square(0.4), square(0.1)]);
    let object = |category: &str, fill: Value| json!({"name": category, "category": category, "types": {"A": {}}, "symbols": [{"fill": fill, "color": YELLOW}]});
    run(&mut s, "object", object("annotation", json!({"rings": ring})));
    let placed = run(&mut s, "annotation", json!({"object": "annotation", "view": "Level 1", "at": [1000, 1000]}));
    let id = placed["id"].as_u64().unwrap();
    assert!(owned(&plan(&s), id).iter().any(|p| matches!(p, Prim::Fill { color, .. } if is_yellow(*color))));
    let mut d = Drawing::new(View { scale: 800.0, cx: 0.0, cy: 0.0, ..view() });
    let symbol = &s.model.objects["annotation"];
    render::annotation_marks(&mut d, &s.model, "annotation", symbol, &Default::default(), P2(0., 0.), 0., true, 1.);
    assert!(is_yellow(pixel(&d, P2(0.3, 0.))), "outer band");
    assert_eq!(pixel(&d, P2(0.15, 0.)), PAPER, "open hole");
    assert!(is_yellow(pixel(&d, P2(0., 0.))), "island");
    let e = s.execute("object", &object("annotation", json!({"rings": ring, "pattern": "Diagonal Up"}))).unwrap_err();
    assert!(e.contains("pattern"), "{e}");
    let e = s.execute("object", &object("generic", json!({"rings": ring, "type": "Masking"}))).unwrap_err();
    assert!(e.contains("`type`"), "{e}");
}

/// A folder of its own for a test's files.
fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("openarchistudio-region-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn the_luminaires_fill_is_exported_to_svg_and_dxf() {
    let mut s = Session::new();
    run(&mut s, "object", luminaire());
    place(&mut s, "Luminaire");
    let dir = folder("export");
    let svg = dir.join("plan.svg");
    run(&mut s, "export", json!({"format": "svg", "view": "Level 1", "path": svg}));
    let text = std::fs::read_to_string(&svg).unwrap();
    assert!(text.to_lowercase().contains("fill=\"#ffd200\""), "the yellow fill in the SVG");
    let dxf = dir.join("plan.dxf");
    run(&mut s, "export", json!({"format": "dxf", "view": "Level 1", "path": dxf}));
    let text = std::fs::read_to_string(&dxf).unwrap();
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let yellow = (255u32 << 16 | 210 << 8).to_string();
    let hatches_in_yellow = lines.windows(2).filter(|w| w[0] == "420" && w[1] == yellow).count();
    assert!(lines.contains(&"HATCH") && hatches_in_yellow >= 2, "two yellow hatches: {hatches_in_yellow}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_mask_hides_the_symbols_before_it_and_what_is_under_the_object() {
    let mut s = Session::new();
    let square = |h: f64| json!([[[-h, -h], [h, -h], [h, h], [-h, h]]]);
    let across = |y: f64| json!({"line": [[-390, y], [390, y]]});
    let object = |name: &str, symbols: Value| json!({"name": name, "category": "generic", "types": {"A": {}}, "symbols": symbols});
    run(&mut s, "object", object("Under", json!([{"fill": {"rings": square(350.0)}, "color": YELLOW}])));
    // Its last edge is shorter than any a line is drawn with.
    let ring = json!([[[-200, -200], [200, -200], [200, 200], [-200, 200], [-200, -199.5]]]);
    let seat = json!([
        across(0.0),
        {"fill": {"rings": ring}, "mask": true},
        across(100.0),
        {"dot": {"centre": [0, 100], "radius": 50}, "mask": true}
    ]);
    run(&mut s, "object", object("Seat", seat));
    place(&mut s, "Under");
    place(&mut s, "Seat");
    let d = plan(&s);
    let at = |x: f64, y: f64| pixel(&d, P2(1000.0 + x, 1000.0 + y));
    assert!(is_yellow(at(300.0, -300.0)), "beside it: {:?}", at(300.0, -300.0));
    assert_eq!(at(150.0, 0.0), PAPER, "the line before it, and the object under it");
    assert_ne!(at(150.0, 100.0), PAPER, "the line after it");
    assert_eq!(at(0.0, 100.0), PAPER, "the disc over that line");
    for wrong in [
        json!({"line": [[0, 0], [1, 1]], "mask": true}),
        json!({"fill": {"rings": square(9.0)}, "color": [1, 2, 3], "mask": true}),
        json!({"fill": {"rings": square(9.0), "pattern": "Diagonal Up"}, "mask": true}),
    ] {
        let e = s.execute("object", &object("Bad", json!([wrong]))).unwrap_err();
        assert!(e.contains("`mask`"), "{e}");
    }
    // One that encloses nothing hides nothing, and is no reason to refuse the object.
    let folded = json!({"fill": {"rings": [[[0, 0], [100, 100], [100, 0], [0, 100]]]}, "mask": true});
    run(&mut s, "object", object("Folded", json!([folded, across(0.0)])));
}

/// Its lines' dashes, each `None` where the line is whole.
fn dashes(d: &Drawing, id: Id) -> Vec<Option<Vec<f32>>> {
    let dash = |p: &&Prim| if let Prim::Line { dash, .. } = p { Some(dash.clone()) } else { None };
    owned(d, id).iter().filter_map(dash).collect()
}

#[test]
fn a_line_is_drawn_in_the_line_style_its_object_chooses() {
    let mut s = Session::new();
    let object = |style: Value| {
        json!({"name": "Edged", "category": "generic", "types": {"A": {}, "B": {"Frame": "Centre Lines"}},
            "parameters": [
                {"name": "Edge", "kind": "linestyle", "value": "Hidden Lines", "instance": true},
                {"name": "Plain", "kind": "yesno", "value": false, "instance": true},
                {"name": "Frame", "kind": "linestyle"}],
            "locals": [{"name": "Chosen", "kind": "linestyle", "formula": "if(Plain, 0, Edge)"}],
            "symbols": [{"line": [[-3000, 0], [3000, 0]], "style": style, "pen": 3}, {"line": [[-3000, 50], [3000, 50]]}]})
    };
    run(&mut s, "object", object(json!("Chosen")));
    let id = place(&mut s, "Edged");
    let whole = |s: &Session| dashes(&plan(s), id).iter().filter(|dash| dash.is_none()).count();
    let broken = |s: &Session| dashes(&plan(s), id).into_iter().flatten().next();
    let hidden = broken(&s).expect("in the breaks of the style its input names");
    // Its pen and its colour are its own: the style gives the breaks alone.
    run(&mut s, "line_style", json!({"name": "Hidden Lines", "color": [255, 0, 0]}));
    let d = plan(&s);
    assert!(!owned(&d, id).iter().any(|p| matches!(p, Prim::Line { color: Rgb(255, 0, 0), .. })));
    run(&mut s, "modify", json!({"id": id, "params": {"Edge": "Centre Lines"}}));
    assert_ne!(broken(&s).unwrap(), hidden);
    run(&mut s, "modify", json!({"id": id, "params": {"Plain": true}}));
    assert_eq!(whole(&s), 2, "none chosen, whole");
    run(&mut s, "modify", json!({"id": id, "params": {"Plain": false, "Edge": ""}}));
    assert_eq!(whole(&s), 2, "none named, whole");
    // What the project hasn't, or still needs.
    let e = s.execute("modify", &json!({"id": id, "params": {"Edge": "Nowhere"}})).unwrap_err();
    assert!(e.contains("line style `Nowhere`"), "{e}");
    run(&mut s, "modify", json!({"id": id, "params": {"Edge": "Overhead Lines"}}));
    let e = s.execute("line_style", &json!({"name": "Overhead Lines", "delete": true})).unwrap_err();
    assert!(e.contains("Overhead Lines"), "{e}");
    // A new name goes with what names it: the component, the type and the default.
    for (old, new) in [("Overhead Lines", "Over"), ("Centre Lines", "Axes"), ("Hidden Lines", "Behind")] {
        run(&mut s, "line_style", json!({"name": old, "rename": new}));
    }
    let definition = serde_json::to_value(&s.model.objects["Edged"]).unwrap();
    assert_eq!((&definition["parameters"][0]["value"], &definition["types"]["B"]["Frame"]), (&json!("Behind"), &json!("Axes")));
    assert_eq!(s.model.elements[&id].params().unwrap()["Edge"], "Over");
    // Kept in the file, where it holds the entry rather than its name.
    let text = s.model.to_json().unwrap();
    assert!(!text.contains("\"Edge\":\"Over\"") && !text.contains("\"Edge\": \"Over\""));
    let read = openarchistudio_core::model::Model::read(&text).unwrap().0;
    assert_eq!(read.elements[&id].params().unwrap()["Edge"], "Over");
    // The parameter's own new name goes to the symbol.
    run(&mut s, "object", renamed(object(json!("Edge"))));
    run(&mut s, "object", json!({"name": "Edged", "parameter": {"name": "Edge", "rename": "Border"}}));
    assert_eq!(s.model.objects["Edged"].symbols[0].style.as_deref(), Some("Border"));
    let wrong = |locals: Value| {
        let mut object = renamed(object(json!("Chosen")));
        object["locals"] = locals;
        object
    };
    let e = s.execute("object", &wrong(json!([{"name": "Chosen", "kind": "linestyle", "formula": "if(Plain, 0, Plain)"}]))).unwrap_err();
    assert!(e.contains("Plain") && e.contains("line style"), "{e}");
}

/// Object "Edged" with the names its styles have after they were renamed.
fn renamed(mut object: Value) -> Value {
    object["parameters"][0]["value"] = json!("Behind");
    object["types"]["B"]["Frame"] = json!("Axes");
    object
}

#[test]
fn a_fill_lies_over_a_ground_in_the_pattern_its_object_chooses() {
    let mut s = Session::new();
    let square = |h: f64| json!([[[-h, -h], [h, -h], [h, h], [-h, h]]]);
    let object = |ground: Value| {
        json!({"name": "Hatched", "category": "generic", "types": {"A": {}},
            "parameters": [
                {"name": "Hatch", "kind": "fillpattern", "value": "Diagonal Up", "instance": true},
                {"name": "Ground", "kind": "integer", "value": 4, "instance": true}],
            "symbols": [
                {"line": [[-390, 0], [390, 0]]},
                {"fill": {"rings": square(200.0), "pattern": "Hatch", "ground": ground}, "pen": 3},
                {"line": [[-390, 100], [390, 100]]}]})
    };
    run(
        &mut s,
        "object",
        json!({"name": "Under", "category": "generic", "types": {"A": {}},
        "symbols": [{"fill": {"rings": square(350.0)}, "color": YELLOW}]}),
    );
    run(&mut s, "object", object(json!("Ground")));
    place(&mut s, "Under");
    let id = place(&mut s, "Hatched");
    let numbered = |s: &Session, n: u8| {
        let [r, g, b] = s.model.pen_sets.sets[&s.model.pen_set(100000)].entry(n).unwrap().rgb;
        Rgb(r, g, b)
    };
    let kinds = |s: &Session| -> Vec<(bool, Rgb)> {
        let kind = |p: &&Prim| match p {
            Prim::Fill { color, .. } => (true, *color),
            Prim::Line { color, .. } => (false, *color),
            _ => (false, PAPER),
        };
        let mut all: Vec<_> = owned(&plan(s), id).iter().map(kind).collect();
        all.dedup();
        all
    };
    // The line before it, its ground, its pattern in its pen, and the line after it: a ground hides what is before it.
    let (ground, ink) = (numbered(&s, 4), numbered(&s, 3));
    assert_eq!(kinds(&s), [(false, INK), (true, ground), (false, ink), (false, INK)]);
    // The paper hides what is under it. With none the fill lies under all the lines round it, as any does.
    run(&mut s, "modify", json!({"id": id, "params": {"Ground": -1}}));
    assert_eq!(kinds(&s)[1], (true, PAPER));
    run(&mut s, "modify", json!({"id": id, "params": {"Ground": 0}}));
    assert_eq!(kinds(&s), [(false, ink), (false, INK)]);
    // No pattern named is a solid one.
    run(&mut s, "modify", json!({"id": id, "params": {"Hatch": ""}}));
    assert_eq!(kinds(&s), [(true, ink), (false, INK)]);
    let e = s.execute("modify", &json!({"id": id, "params": {"Hatch": "Nowhere"}})).unwrap_err();
    assert!(e.contains("fill pattern `Nowhere`"), "{e}");
    // The pattern's new name goes to who has it.
    run(&mut s, "modify", json!({"id": id, "params": {"Hatch": "Diagonal Up"}}));
    run(&mut s, "fill_pattern", json!({"name": "Diagonal Up", "rename": "Rising"}));
    assert_eq!(s.model.elements[&id].params().unwrap()["Hatch"], "Rising");
    assert_eq!(serde_json::to_value(&s.model.objects["Hatched"]).unwrap()["parameters"][0]["value"], "Rising");
    // One that encloses nothing draws nothing, and is no reason to refuse the object.
    let folded = |fill: Value| {
        let mut fill = fill;
        fill["rings"] = json!([[[0, 0], [100, 100], [100, 0], [0, 100]]]);
        json!({"name": "Folded", "category": "generic", "types": {"A": {}}, "symbols": [{"fill": fill}]})
    };
    run(&mut s, "object", folded(json!({"ground": 0})));
    assert!(s.execute("object", &folded(json!({}))).is_err());
    // A ground is for a component's fill that is seen.
    let mut mask = folded(json!({"ground": 4}));
    mask["symbols"][0]["mask"] = json!(true);
    assert!(s.execute("object", &mask).unwrap_err().contains("`mask`"));
    let mut paper = folded(json!({"ground": 4}));
    paper["category"] = json!("annotation");
    assert!(s.execute("object", &paper).unwrap_err().contains("`ground`"));
}

#[test]
fn a_fixed_pattern_lies_by_the_model_and_another_turns_with_the_component() {
    let mut s = Session::new();
    let object = |name: &str, fixed: bool| {
        json!({"name": name, "category": "generic", "types": {"A": {}},
            "symbols": [{"fill": {"rings": [[[-200, -200], [200, -200], [200, 200], [-200, 200]]], "pattern": "Diagonal Up", "fixed": fixed}}]})
    };
    // The way the lines of its pattern run, 0 to 180 degrees.
    let mut turned = |name: &str, fixed: bool| {
        run(&mut s, "object", object(name, fixed));
        let id = run(&mut s, "component", json!({"object": name, "at": [1000, 1000], "angle": 30}))["id"].as_u64().unwrap();
        let d = plan(&s);
        let line =
            owned(&d, id).into_iter().find_map(|p| if let Prim::Line { pts, .. } = p { Some((pts[0], pts[pts.len() - 1])) } else { None });
        let (a, b) = line.unwrap();
        f64::from(-(b.1 - a.1)).atan2(f64::from(b.0 - a.0)).to_degrees().rem_euclid(180.0)
    };
    assert!((turned("Turning", false) - 75.0).abs() < 0.5);
    assert!((turned("Lying", true) - 45.0).abs() < 0.5);
}
