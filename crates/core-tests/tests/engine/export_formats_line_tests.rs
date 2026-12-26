use openarchistudio_core::dxf::Color;
use openarchistudio_core::dxf::Shape;
use openarchistudio_core::dxf::read_text;
use openarchistudio_core::engine::Session;
use openarchistudio_core::export::Ctx;
use openarchistudio_core::export::Format as _;
use openarchistudio_core::export::Options;
use openarchistudio_core::export::Takes;
use openarchistudio_core::export::formats::line::*;
use openarchistudio_core::export::prepare;
use openarchistudio_core::geom::P2;

/// A box of walls with a door, and a sheet with the Level 1 plan on it.
fn project() -> Session {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
               door {"at": [2000, 0]}
               sheet {"name": "Plans"}
               place {"sheet": "A101", "view": "Level 1"}"#,
    )
    .unwrap();
    s
}

fn write(s: &Session, view: &str) -> openarchistudio_core::dxf::Dxf {
    let m = openarchistudio_core::link::seen(&s.model);
    let id = m.view_named(view).or_else(|| m.sheet_numbered(view)).unwrap();
    let p = prepare(&s.model, &m, Some(id), Takes::Drawing).unwrap();
    let out = Dxf.write(&[p], &Options::default(), &Ctx::quiet()).unwrap();
    let text = String::from_utf8(out[0].bytes.clone()).unwrap();
    // Every handle once, under the seed the header gives (after the header, whose seed is a 5 too).
    let mut lines = text.split_once("0\nENDSEC\n").map_or("", |(_, rest)| rest).lines();
    let mut handles = Vec::new();
    while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
        if matches!(code.trim(), "5" | "105") {
            handles.push(u32::from_str_radix(value, 16).unwrap());
        }
    }
    let seed = text.split("$HANDSEED\n5\n").nth(1).and_then(|r| r.lines().next()).unwrap();
    let seed = u32::from_str_radix(seed, 16).unwrap();
    assert!(handles.iter().all(|h| *h < seed), "handles under the seed {seed}");
    let mut unique = handles.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), handles.len(), "no handle twice");
    read_text(&text).unwrap()
}

#[test]
fn a_plan_is_written_in_model_millimetres_where_the_model_has_it() {
    let f = write(&project(), "Level 1");
    assert_eq!((f.version.as_str(), f.unit.as_str()), ("AC1018", "mm"));
    // The walls' lines, on their layer, where the walls are: their outside faces at x 0 and 8000.
    let walls: Vec<&openarchistudio_core::dxf::Entity> = f.entities.iter().filter(|e| e.layer == "wall").collect();
    assert!(!walls.is_empty(), "{:?}", f.layers);
    let [lo, hi] = openarchistudio_core::dxf::union(walls.iter().map(|e| e.shape.bounds())).unwrap();
    assert!(lo.0 < 0.0 && lo.0 > -400.0 && hi.0 > 8000.0 && hi.0 < 8400.0, "{lo:?} {hi:?}");
    assert!(lo.1 < 0.0 && hi.1 > 6000.0 && hi.1 < 6400.0, "{lo:?} {hi:?}");
    // Cut walls are filled solid, a door has a layer of its own, and the lines carry their weights.
    assert!(walls.iter().any(|e| matches!(e.shape, Shape::Fill { solid: true, .. })));
    assert!(f.layer("door").is_some());
    assert!(f.entities.iter().any(|e| e.weight.is_some_and(|w| w > 0.0)));
    assert!(f.entities.iter().all(|e| matches!(e.color, Color::True(..))));
}

#[test]
fn a_sheet_is_written_on_its_paper() {
    let f = write(&project(), "A101");
    let [lo, hi] = f.bounds().unwrap();
    // A3 landscape, 420 by 297 mm, the border inside it.
    assert!(lo.0 >= -0.5 && lo.1 >= -0.5 && hi.0 <= 420.5 && hi.1 <= 297.5, "{lo:?} {hi:?}");
    assert!(hi.0 > 380.0, "{hi:?}");
    // Its title block on the sheet's layer, the plan's walls on theirs.
    assert!(f.entities.iter().any(|e| e.layer == "titleblock"), "the title block's lines, on a layer of their own");
    assert!(f.entities.iter().any(|e| e.layer == "wall"));
    let _ = P2(0.0, 0.0);
}

#[test]
fn an_imported_drawing_goes_out_on_its_own_layers_with_its_text_as_text() {
    // A drawing in mm with a line on a layer named with an accent, written as a 2004 file writes it, and a turned text.
    let source = "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1018\n9\n$DWGCODEPAGE\n3\nANSI_1252\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
            0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n0\nLAYER\n2\nMOBILI\\U+00C1RIO\n70\n0\n62\n1\n0\nLAYER\n2\nTEXTO\n70\n0\n62\n3\n0\nENDTAB\n0\nENDSEC\n\
            0\nSECTION\n2\nENTITIES\n0\nLINE\n8\nMOBILI\\U+00C1RIO\n10\n0\n20\n0\n11\n1000\n21\n0\n\
            0\nTEXT\n8\nTEXTO\n10\n100\n20\n200\n40\n250\n50\n30\n1\nSala \\U+00E9\n0\nENDSEC\n0\nEOF\n";
    let dir = std::env::temp_dir().join(format!("openarchistudio-test-{}-cad-own-layers", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("planta.dxf");
    std::fs::write(&path, source).unwrap();
    let mut s = Session::new();
    s.execute("import_cad", &serde_json::json!({"path": path, "position": "origin", "at": [5000, 3000]})).unwrap();
    let f = write(&s, "Level 1");
    let _ = std::fs::remove_dir_all(&dir);
    // Its own layers, the accent whole, and nothing of it on one `cadimport` layer.
    assert!(f.layer("MOBILIÁRIO").is_some() && f.layer("TEXTO").is_some(), "{:?}", f.layers);
    assert!(f.entities.iter().all(|e| e.layer != "cadimport"), "{:?}", f.entities);
    // The line where the drawing is placed.
    let lines: Vec<&openarchistudio_core::dxf::Entity> = f.entities.iter().filter(|e| e.layer == "MOBILIÁRIO").collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let [lo, hi] = lines[0].shape.bounds();
    assert!(lo.dist(P2(5000.0, 3000.0)) < 0.01 && hi.dist(P2(6000.0, 3000.0)) < 0.01, "{lo:?} {hi:?}");
    // Its text as TEXT: its words, height and angle, where it was.
    let texts: Vec<&openarchistudio_core::dxf::Entity> = f.entities.iter().filter(|e| e.layer == "TEXTO").collect();
    let [Shape::Text { at, height, angle, text, .. }] = texts.iter().map(|e| &e.shape).collect::<Vec<_>>()[..] else {
        panic!("one text: {texts:?}")
    };
    assert_eq!((text.as_str(), *height, *angle), ("Sala é", 250.0, 30.0));
    assert!(at.dist(P2(5100.0, 3200.0)) < 0.01, "{at:?}");
}
