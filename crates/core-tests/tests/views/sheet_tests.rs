use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::ids::Id;
use openarchistudio_core::model::Element;
use openarchistudio_core::model::Viewport;
use openarchistudio_core::render::POCHE;
use openarchistudio_core::render::png;
use openarchistudio_core::sheet::*;

fn pixel(png: &[u8], (x, y): (f32, f32)) -> (u8, u8, u8) {
    let pm = tiny_skia::Pixmap::decode_png(png).unwrap();
    let c = pm.pixel(x as u32, y as u32).unwrap();
    (c.red(), c.green(), c.blue())
}

#[test]
fn sheets_draw_a_title_block_and_their_views_at_scale() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
               sheet {"name": "Plans"}
               place {"sheet": "A101", "view": 100000}"#,
    )
    .unwrap();
    // Walls 3 to 6, the sheet 7, its title block 8, its viewport 9.
    let d = draw(&s.model, 100006).unwrap();
    let png = png(&d).unwrap();
    let dark = |at: (f32, f32)| {
        let (r, g, b) = pixel(&png, at);
        r < 120 && g < 120 && b < 120
    };
    assert!(dark(d.view.px(P2(20.0, 150.0))), "the border, 20 mm in from the left");
    assert!(dark(d.view.px(P2(415.0 - 5.0, 10.0))) || dark(d.view.px(P2(410.0, 10.0))), "the border's bottom right");
    // The plan at 1 : 100, where the viewport puts it: a wall in poché.
    let (v, (ox, oy)) = frame(&s.model, 100008).unwrap();
    let at = |p: P2| {
        let (x, y) = v.px(p);
        (x + ox, y + oy)
    };
    assert_eq!(pixel(&png, at(P2(4000.0, 0.0))), (POCHE.0, POCHE.1, POCHE.2));
    assert!((v.scale - DENSITY / 100.0).abs() < 1e-12, "1 : 100");
    // What a viewport draws is the viewport's to pick; the title block's lines are the title block's, as Revit's.
    assert_eq!(d.pick(at(P2(4000.0, 0.0)), 2.0), Some(100008));
    assert_eq!(d.pick(d.view.px(P2(20.0, 150.0)), 2.0), Some(100007));
}

#[test]
fn a_viewport_turns_about_its_middle() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
               sheet {"name": "Plans"}
               place {"sheet": "A101", "view": 100000}"#,
    )
    .unwrap();
    let viewport = s.model.elements.iter().find_map(|(id, e)| matches!(e, Element::Viewport(_)).then_some(*id)).expect("a viewport");
    let (view, (ox, oy)) = frame(&s.model, viewport).unwrap();
    let (x, y) = view.px(P2(4000.0, 0.0));
    let d = draw(&s.model, 100006).unwrap();
    let paper = d.view.mm((x + ox, y + oy));
    let centre = s.model.elements.get(viewport).and_then(|e| match e {
        Element::Viewport(v) => Some(v.at),
        _ => None,
    });
    let centre = centre.unwrap();
    // A quarter turn counter-clockwise on the paper: (dx, dy) -> (-dy, dx).
    let (dx, dy) = (paper.0 - centre.0, paper.1 - centre.1);
    let turned = P2(centre.0 - dy, centre.1 + dx);
    s.execute("rotate", &serde_json::json!({"ids": [viewport], "angle": 90})).unwrap();
    let (_, angle) = s
        .model
        .elements
        .get(viewport)
        .and_then(|e| match e {
            Element::Viewport(v) => Some((v.at, v.angle)),
            _ => None,
        })
        .unwrap();
    assert!((angle - 90.0).abs() < 1e-3, "{angle}");
    let d = draw(&s.model, 100006).unwrap();
    let png = png(&d).unwrap();
    assert_eq!(pixel(&png, d.view.px(turned)), (POCHE.0, POCHE.1, POCHE.2), "the turned wall is there");
    assert_ne!(pixel(&png, d.view.px(paper)), (POCHE.0, POCHE.1, POCHE.2), "and no longer where it was");
}

#[test]
fn a_viewport_angle_is_normalized() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
               sheet {"name": "Plans"}
               place {"sheet": "A101", "view": 100000}"#,
    )
    .unwrap();
    let viewport = s.model.elements.iter().find_map(|(id, e)| matches!(e, Element::Viewport(_)).then_some(*id)).expect("a viewport");
    s.execute("modify", &serde_json::json!({"ids": [viewport], "angle": -90})).unwrap();
    let angle = |s: &Session| match s.model.elements.get(viewport) {
        Some(Element::Viewport(v)) => v.angle,
        _ => f64::NAN,
    };
    assert_eq!(angle(&s), 270.0);
    s.execute("modify", &serde_json::json!({"ids": [viewport], "angle": 450})).unwrap();
    assert_eq!(angle(&s), 90.0);
    s.execute("rotate", &serde_json::json!({"ids": [viewport], "angle": 45})).unwrap();
    assert!((angle(&s) - 135.0).abs() < 1e-3, "{}", angle(&s));
}

#[test]
fn two_frames_share_the_plan_and_keep_their_own_paper_anchors() {
    let mut s = Session::new();
    s.script(r#"wall {"points":[[0,0],[8000,0],[8000,6000]]}
        sheet {"name":"Plan","title_block":"none"}
        place {"sheet":"A101","view":"Level 1","crop":[[-1000,-1000],[3000,2000]],"at":[100,100],"hide_title":true,"anchor":0,"transparent":true}
        place {"sheet":"A101","view":"Level 1","crop":[[6000,-1000],[9000,2000]],"at":[220,110],"scale":50,"border":true}"#).unwrap();
    let sheet = s.model.sheet_numbered("A101").unwrap();
    let placements = |s: &Session| {
        s.model
            .on_sheet(sheet)
            .into_iter()
            .filter_map(|id| match s.model.elements.get(id) {
                Some(Element::Viewport(v)) => Some((id, v.clone())),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let before = placements(&s);
    assert_eq!(before.len(), 2);
    let at = corners(&s.model, before[0].0).unwrap()[0];
    s.execute("scale", &serde_json::json!({"view":"Level 1","scale":50})).unwrap();
    let after = placements(&s);
    assert_eq!(after[1], before[1]);
    assert_eq!(after[0].1.scale, 50.);
    assert_eq!(corners(&s.model, after[0].0).unwrap()[0], at);
    assert_eq!(placed_size(&s.model, &after[0].1, 50.), Some(P2(80., 60.)));
    assert!(draw(&s.model, sheet).is_some());
    assert!(s.execute("modify", &serde_json::json!({"id":after[0].0,"crop":[[0,0],[0,20]]})).is_err());
    assert_eq!(placements(&s), after);
}

#[test]
fn a_viewport_follows_its_views_scale_unless_it_was_given_one() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
               section {"start": [-1000, 3000], "end": [9000, 3000]}
               sheet {"name": "Plans"}
               sheet {"name": "Sections"}
               place {"sheet": "A101", "view": "Level 1"}
               place {"sheet": "A102", "view": "Section 1", "scale": 50}"#,
    )
    .unwrap();
    let vp = |s: &Session, name: &str| -> (Id, Viewport) {
        s.model
            .elements
            .iter()
            .find_map(|(id, e)| match e {
                Element::Viewport(v) if s.model.view_name(v.view) == Some(name) => Some((*id, v.clone())),
                _ => None,
            })
            .expect("a viewport of that view")
    };
    let paper = |s: &Session, id: Id| {
        let (v, _) = frame(&s.model, id).unwrap();
        P2(f64::from(v.width) / DENSITY, f64::from(v.height) / DENSITY)
    };
    let (plan, placed) = vp(&s, "Level 1");
    assert_eq!((placed.scale, placed.follow_scale), (100.0, true), "placed at the view's own scale");
    let before = paper(&s, plan);
    // The view's scale changes: its viewport takes it, and the sheet's title gives it.
    s.execute("scale", &serde_json::json!({"view": "Level 1", "scale": 50})).unwrap();
    let (plan, now) = vp(&s, "Level 1");
    assert_eq!(now.scale, 50.0, "the viewport takes the view's new scale");
    assert_eq!(paper(&s, plan), size(&s.model, s.model.elements.id(now.view).unwrap(), 50.0).unwrap(), "and is drawn at it");
    assert!(paper(&s, plan).0 > before.0 * 1.5, "{:?} against {before:?}", paper(&s, plan));
    let sheet = s.model.sheet_numbered("A101").unwrap();
    assert_eq!(scale_text(&s.model, sheet), "1 : 50");
    // One placed at a scale of its own keeps it: its view's scale no longer moves it.
    let (section, pinned) = vp(&s, "Section 1");
    assert_eq!((pinned.scale, pinned.follow_scale), (50.0, false), "told a scale of its own");
    s.execute("scale", &serde_json::json!({"view": "Section 1", "scale": 20})).unwrap();
    let (_, kept) = vp(&s, "Section 1");
    assert_eq!(kept.scale, 50.0, "it keeps the scale it was placed at");
    assert_eq!(paper(&s, section), size(&s.model, s.model.elements.id(kept.view).unwrap(), 50.0).unwrap());
    let sheet = s.model.sheet_numbered("A102").unwrap();
    assert_eq!(scale_text(&s.model, sheet), "1 : 50");
    // Given a scale and told to follow in the same step, it follows: it takes its view's scale, not the one given.
    s.execute("modify", &serde_json::json!({"id": section, "scale": 10, "follow_scale": true})).unwrap();
    let (_, now) = vp(&s, "Section 1");
    assert_eq!((now.scale, now.follow_scale), (20.0, true));
    s.execute("scale", &serde_json::json!({"view": "Section 1", "scale": 25})).unwrap();
    assert_eq!(vp(&s, "Section 1").1.scale, 25.0, "and follows it from then on");
    // Given a scale alone, it keeps it.
    s.execute("modify", &serde_json::json!({"id": section, "scale": 10})).unwrap();
    assert_eq!((vp(&s, "Section 1").1.scale, vp(&s, "Section 1").1.follow_scale), (10.0, false));
}

#[test]
fn a_schedule_on_a_sheet_shows_its_own_fields_and_its_totals_in_the_projects_language() {
    let mut s = Session::new();
    s.script(
            r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
               room {"point": [4000, 3000], "name": "Living"}
               sheet {"name": "Areas"}
               schedule {"name": "Room Areas", "category": "rooms", "fields": ["Name", {"name": "Area", "total": true}, {"name": "Big", "formula": "Area > 40", "kind": "yesno"}]}
               place {"sheet": "A101", "view": "Room Areas", "at": [100, 220]}"#,
        )
        .unwrap();
    let (id, sc) =
        s.model.elements.iter().find_map(|(id, e)| if let Element::Schedule(sc) = e { Some((*id, sc.clone())) } else { None }).unwrap();
    let t = table_of(&s.model, Some(id), &sc);
    assert_eq!(t.headings, ["Name", "Area", "Big"]);
    assert_eq!(t.rows, [vec!["Living", "48.00 m²", "Yes"], vec!["Total", "48.00 m²", ""]]);
    assert!(t.totals);
    // A row more than its rows and headings: its totals.
    let vp = s.model.elements.iter().find_map(|(id, e)| matches!(e, Element::Viewport(_)).then_some(*id)).unwrap();
    let (frame, _) = frame(&s.model, vp).unwrap();
    assert_eq!(frame.height as f32, TITLE_ROW + 3.0 * ROW);
    s.execute("language", &serde_json::json!({"code": "pt"})).unwrap();
    let t = table_of(&s.model, Some(id), &sc);
    assert_eq!((t.headings[1].as_str(), t.rows[0][2].as_str(), t.rows[1][0].as_str()), ("Área", "Sim", "Total"));
}

#[test]
fn schedules_3d_views_and_notes_go_on_sheets() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
               room {"point": [4000, 3000], "name": "Living"}
               sheet {"name": "Schedules"}
               place {"sheet": "A101", "view": "Room Schedule", "at": [100, 220]}
               place {"sheet": "A101", "view": "{3D}", "at": [300, 150], "scale": 200}
               text {"view": "A101", "text": "Not for construction", "at": [30, 40]}"#,
    )
    .unwrap();
    // Walls 3 to 6, the room 7, the sheet 8 and its title block 9; the schedule 10 and its viewport 11; the 3D
    // view 12 and its viewport 13; the note 14.
    let d = draw(&s.model, 100007).unwrap();
    let png = png(&d).unwrap();
    let dark = |at: (f32, f32)| {
        let (r, g, b) = pixel(&png, at);
        r < 120 && g < 120 && b < 120
    };
    // The schedule's rules: its outline's top left corner, and the line under its headings.
    let (table, (ox, oy)) = frame(&s.model, 100010).unwrap();
    assert!(table.width > 200 && table.height > 100, "{table:?}");
    assert!(dark((ox + 0.5, oy + 0.5)), "its outline");
    assert_eq!(d.pick((ox + 4.0, oy + 4.0), 2.0), Some(100010));
    // The 3D view's picture: shaded faces, not paper, somewhere in its frame.
    let (picture, (x3, y3)) = frame(&s.model, 100012).unwrap();
    let pm = tiny_skia::Pixmap::decode_png(&png).unwrap();
    let shaded = (0..picture.width)
        .flat_map(|x| (0..picture.height).map(move |y| (x, y)))
        .filter_map(|(x, y)| pm.pixel(x3 as u32 + x, y3 as u32 + y))
        .filter(|c| (c.red(), c.green(), c.blue()) != (255, 255, 255))
        .count();
    assert!(shaded > 100, "{shaded}");
    // The note, on the paper.
    let at = d.view.px(P2(30.0, 40.0));
    assert_eq!(d.pick((at.0 + 1.0, at.1 + 6.0), 2.0), Some(100013));
}

#[test]
fn a_3d_view_on_a_sheet_is_drawn_in_its_visual_style() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
               sheet {"name": "Views"}
               place {"sheet": "A101", "view": "{3D}", "at": [300, 150], "scale": 200}"#,
    )
    .unwrap();
    // Walls 3 to 6, the sheet 7, its title block 8, the 3D view 9 and its viewport 10.
    let inked = |s: &Session| {
        let d = draw(&s.model, 100006).unwrap();
        let (picture, (x, y)) = frame(&s.model, 100009).unwrap();
        let pm = tiny_skia::Pixmap::decode_png(&png(&d).unwrap()).unwrap();
        (0..picture.width)
            .flat_map(|px| (0..picture.height).map(move |py| (px, py)))
            .filter_map(|(px, py)| pm.pixel(x as u32 + px, y as u32 + py))
            .filter(|c| (c.red(), c.green(), c.blue()) != (255, 255, 255))
            .count()
    };
    let shaded = inked(&s);
    s.execute("visual_style", &serde_json::json!({"view": 100008, "style": "wireframe"})).unwrap();
    let wire = inked(&s);
    assert!(wire > 50 && wire < shaded / 4, "{wire} of {shaded}");
}
