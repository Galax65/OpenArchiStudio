use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::ids::Guid;
use openarchistudio_core::ids::Id;
use openarchistudio_core::model::Element;
use openarchistudio_core::object::ObjectDefinition;
use openarchistudio_core::object::views::*;
use openarchistudio_core::render;
use openarchistudio_core::render::Drawing;
use openarchistudio_core::view3d;
use openarchistudio_core::view3d::P3;
use serde_json::json;
use std::collections::BTreeMap;

/// A box 500 wide, 300 deep, `[z0, z1]` high, off to the east (+x) and the back (+y), and a plane of the object's own.
fn boxed(z0: f64, z1: f64) -> ObjectDefinition {
    let mut f: ObjectDefinition = serde_json::from_value(json!({
        "category": "generic",
        "types": {"T": {}},
        "forms": [{"profile": [[500, 300], [1000, 300], [1000, 600], [500, 600]], "from": z0, "to": z1}],
    }))
    .unwrap();
    f.planes.push(openarchistudio_core::object::planes::RefPlane {
        id: 0,
        guid: Guid::new(),
        name: "Edge".into(),
        start: [-400.0, -2000.0, 0.0],
        end: [-400.0, 2000.0, 0.0],
        up: [0.0, 0.0, 1.0],
        reference: Default::default(),
        defines_origin: false,
        subcategory: None,
        level: false,
        pivot: None,
        turned: None,
    });
    f
}

fn staged(f: &ObjectDefinition) -> Staged {
    let mut s = Session::new();
    s.model_mut().objects.insert("Box".into(), f.clone());
    s.execute("component", &json!({"object": "Box", "variant": "T", "at": [0, 0]})).unwrap();
    let values = f.values("T", &BTreeMap::new()).unwrap();
    stage(std::sync::Arc::unwrap_or_clone(s.model.clone()), f, &values, &|_| true)
}

/// A ring 100 in and 300 out, `high` tall, turned `turn` degrees about the object's up axis.
fn revolved(high: f64, turn: f64) -> ObjectDefinition {
    let corners = [[100.0, 0.0], [300.0, 0.0], [300.0, high], [100.0, high], [100.0, 0.0]];
    let mut lines: Vec<serde_json::Value> = corners.windows(2).map(|w| json!({"start": w[0], "end": w[1]})).collect();
    lines.push(json!({"start": [0, 0], "end": [0, 1], "axis": true}));
    serde_json::from_value(json!({
        "category": "generic", "types": {"T": {}},
        "forms": [{"host": {"plane": openarchistudio_core::object::planes::CENTER_FRONT_BACK}, "sketch": lines, "to": turn}],
    }))
    .unwrap()
}

/// A plan of a revolve draws its two circles and nothing across its section, below the cut (its flat top: the triangles a
/// flat face is made of leave no line inside it) and across it (its cut: two rings, not the pieces of a region with a
/// hole), whole and part of a turn.
#[test]
fn a_revolves_plan_draws_its_rings_and_nothing_across_its_section() {
    for (high, turn) in [(500.0, 360.0), (2000.0, 360.0), (500.0, 270.0), (2000.0, 270.0)] {
        let mut st = staged(&revolved(high, turn));
        let shown = st.draw_lines(Which::Plan, 800, 800, 1.0, P2(0.0, 0.0)).unwrap();
        let mut across = Vec::new();
        let mut on_rings = 0;
        for prim in &shown.drawing.prims {
            let render::Prim::Line { pts, closed, .. } = prim else { continue };
            let ends = if *closed { pts.first().map(|&p| (p, *pts.last().unwrap())) } else { None };
            for (p, q) in pts.windows(2).map(|w| (w[0], w[1])).chain(ends) {
                let (a, b) = (shown.view.mm(p), shown.view.mm(q));
                let (ra, rb) = (a.0.hypot(a.1), b.0.hypot(b.1));
                let ring = |r: f64| (r - 100.0).abs() < 8.0 || (r - 300.0).abs() < 8.0;
                // From one ring to the other: only a part turn's ends, which run straight out from the axis.
                let radial = (a.1.atan2(a.0) - b.1.atan2(b.0)).abs() < 1e-3;
                if ring(ra) && ring(rb) && (ra - rb).abs() > 50.0 && !(turn < 360.0 && radial) {
                    across.push((a, b));
                } else if ring(ra) && ring(rb) {
                    on_rings += 1;
                }
            }
        }
        assert!(on_rings >= 16, "{high} {turn}: its rings drawn: {on_rings}");
        assert!(across.is_empty(), "{high} {turn}: {} lines across its section: {:?}", across.len(), &across[..across.len().min(4)]);
    }
}

fn pixel(s: &Shown, at: (f32, f32)) -> [u8; 4] {
    let (x, y) = (at.0.round() as usize, at.1.round() as usize);
    let i = (y * s.view.width as usize + x) * 4;
    [s.rgba[i], s.rgba[i + 1], s.rgba[i + 2], s.rgba[i + 3]]
}

fn green(c: [u8; 4]) -> bool {
    i16::from(c[1]) - i16::from(c[0]) > 12 && i16::from(c[1]) - i16::from(c[2]) > 8
}

/// Whether a pixel near `at` (within 2) is green.
fn green_near(s: &Shown, at: (f32, f32)) -> bool {
    (-2..=2).any(|dx| (-2..=2).any(|dy| green(pixel(s, (at.0 + dx as f32, at.1 + dy as f32)))))
}

/// An object's plan sees every form whatever its height until its View Range is set (`seen`); then, as a project's
/// plan, only what lies between its view depth and its top.
#[test]
fn a_plan_sees_every_form_until_its_view_range_is_set_and_then_what_lies_within_it() {
    use openarchistudio_core::view_range::ViewRange;
    let f = boxed(0.0, 2000.0);
    let mut st = staged(&f);
    // The box's front edge, in the plan's millimetres.
    let q = st.to_view(Which::Plan, [750.0, 300.0, 0.0]);
    let dark = |s: &Shown| {
        let (x, y) = s.view.px(q);
        (-2..=2).any(|d| (-2..=2).any(|e| pixel(s, (x + d as f32, y + e as f32)).iter().take(3).map(|c| u32::from(*c)).sum::<u32>() < 300))
    };
    // A View Range set as the editor sets it: the level's own range, and what it sees (`seen`).
    let set = |st: &mut Staged, r: ViewRange| {
        if let Some(Element::Level(l)) = st.model.elements.get_mut(st.level) {
            l.view_range = r;
        }
        st.seen = Some((r.bottom.min(r.depth), r.top.unwrap_or(f64::INFINITY)));
    };
    for (w, h) in [(400, 400), (900, 900)] {
        st.seen = None;
        if let Some(Element::Level(l)) = st.model.elements.get_mut(st.level) {
            l.view_range = ViewRange::default();
        }
        assert!(dark(&st.draw(Which::Plan, w, h, 1.0, P2(0.0, 0.0)).unwrap()), "{w}: the box, drawn");
        // A range above the box: from 2500 up to 3500, cut at 3000.
        let above = ViewRange { top: Some(3500.0), cut: 3000.0, bottom: 2500.0, depth: 2500.0, ..ViewRange::default() };
        set(&mut st, above);
        assert!(!dark(&st.draw(Which::Plan, w, h, 1.0, P2(0.0, 0.0)).unwrap()), "{w}: a box under the view's depth is left out");
        // Drawing leaves the range as it was set: its cut stays 3000.
        assert_eq!(st.model.level(st.level).map(|l| l.view_range), Some(above), "the range kept");
        // One through it sees it.
        set(&mut st, ViewRange { top: Some(3500.0), cut: 3000.0, bottom: 0.0, depth: 0.0, ..ViewRange::default() });
        assert!(dark(&st.draw(Which::Plan, w, h, 1.0, P2(0.0, 0.0)).unwrap()), "{w}: through it");
    }
}

/// FE-20, Select Elements by Face: off, a form or a nested instance is taken by an edge of its outline alone; on,
/// a crossing box drawn wholly inside its face takes it too. A void, never seen, is taken by neither.
#[test]
fn a_form_is_taken_by_an_edge_of_its_outline_and_by_a_crossing_box_inside_its_face() {
    use openarchistudio_core::geom::SelectBox;
    let mut f = boxed(0.0, 2000.0);
    let small = json!({"category": "generic", "types": {"S": {}},
            "forms": [{"profile": [[0, 0], [100, 0], [100, 100], [0, 100]], "to": 100}]});
    f.nested.push(serde_json::from_value(json!({"name": "Small", "object": small})).unwrap());
    f.nested_instances.push(serde_json::from_value(json!({"object": "Small", "variant": "S", "at": [1500, 0]})).unwrap());
    let st = staged(&f);
    let values = f.values("T", &BTreeMap::new()).unwrap();
    for (which, inside, edge, off, far) in [
        (Which::Plan, [750.0, 450.0, 0.0], [500.0, 450.0, 0.0], [470.0, 450.0, 0.0], [0.0, 1500.0, 0.0]),
        (Which::Elevation(Side::Front), [750.0, 0.0, 1000.0], [750.0, 0.0, 2000.0], [750.0, 0.0, 2030.0], [-300.0, 0.0, 1000.0]),
    ] {
        let at = |p: P3| st.to_view(which, p);
        assert_eq!(form_at(&f, &values, &st, which, at(inside)), Some(0), "{which:?}: by its face");
        assert_eq!(form_edge_at(&f, &values, &st, which, at(inside), 20.0), None, "{which:?}: its face is no edge");
        assert_eq!(form_edge_at(&f, &values, &st, which, at(edge), 20.0), Some(0), "{which:?}: on its outline");
        assert_eq!(form_edge_at(&f, &values, &st, which, at(off), 20.0), None, "{which:?}: 30 mm off it, out of reach");
        assert_eq!(form_edge_at(&f, &values, &st, which, at(off), 40.0), Some(0), "{which:?}: within a longer reach");
        // A box 40 mm across round a point: dragged leftwards a crossing, rightwards a window.
        let round = |p: P3, crossing: bool| {
            let (c, d) = (at(p), P2(20.0, 20.0));
            if crossing { SelectBox::dragged(c + d, c - d) } else { SelectBox::dragged(c - d, c + d) }
        };
        let form = Part::Form(0);
        assert!(face_in_box(&f, &values, &st, which, form, &round(inside, true)), "{which:?}: a crossing inside its face");
        assert!(face_in_box(&f, &values, &st, which, form, &round(edge, true)), "{which:?}: a crossing over its edge");
        assert!(!face_in_box(&f, &values, &st, which, form, &round(far, true)), "{which:?}: a crossing off it");
        assert!(!face_in_box(&f, &values, &st, which, form, &round(inside, false)), "{which:?}: a window holds none of it");
        let (lo, hi) = (at([400.0, 200.0, -100.0]), at([1100.0, 700.0, 2100.0]));
        let window = SelectBox { crossing: false, ..SelectBox::dragged(lo, hi) };
        assert!(face_in_box(&f, &values, &st, which, form, &window), "{which:?}: a window round it");
    }
    // The nested instance, 100 mm each way from (1500, 0): by its outline, and by a crossing inside it.
    let at = |p: P3| st.to_view(Which::Plan, p);
    assert_eq!(nested_at(&f, &values, &st, Which::Plan, at([1550.0, 50.0, 0.0])), Some(0));
    assert_eq!(nested_edge_at(&f, &values, &st, Which::Plan, at([1550.0, 50.0, 0.0]), 20.0), None);
    assert_eq!(nested_edge_at(&f, &values, &st, Which::Plan, at([1500.0, 50.0, 0.0]), 20.0), Some(0));
    let tiny = SelectBox::dragged(at([1560.0, 60.0, 0.0]), at([1540.0, 40.0, 0.0]));
    assert!(tiny.crossing && face_in_box(&f, &values, &st, Which::Plan, Part::Nested(0), &tiny));
    assert!(
        !face_in_box(&f, &values, &st, Which::Plan, Part::Form(0), &tiny)
            && !face_in_box(&f, &values, &st, Which::Plan, Part::Nested(3), &tiny)
    );
    // A void is never seen: neither its edge nor its face takes it.
    f.forms[0].void = true;
    let inside = SelectBox::dragged(at([760.0, 460.0, 0.0]), at([740.0, 440.0, 0.0]));
    assert_eq!(form_edge_at(&f, &values, &st, Which::Plan, at([500.0, 450.0, 0.0]), 20.0), None);
    assert!(!face_in_box(&f, &values, &st, Which::Plan, Part::Form(0), &inside));
}

/// F10: a window's frame, one extrusion across the wall with its light a hole, is cut in plan as its two jambs, as the
/// plane cuts it, not outlined whole: in the object's plan and the project's.
#[test]
fn a_window_objects_plan_cuts_its_frame_as_its_jambs() {
    let f: ObjectDefinition = serde_json::from_value(json!({
        "category": "window",
        "parameters": [{"name": "Width", "value": 1200}, {"name": "Height", "value": 1500}],
        "types": {"T": {}},
        "forms": [{"host": {"plane": openarchistudio_core::object::planes::CENTER_FRONT_BACK}, "from": -40, "to": 40, "sketch": [
            {"start": [-600, 0], "end": [600, 0]}, {"start": [600, 0], "end": [600, 1500]},
            {"start": [600, 1500], "end": [-600, 1500]}, {"start": [-600, 1500], "end": [-600, 0]},
            {"start": [-550, 50], "end": [-550, 1450]}, {"start": [-550, 1450], "end": [550, 1450]},
            {"start": [550, 1450], "end": [550, 50]}, {"start": [550, 50], "end": [-550, 50]}]}],
    }))
    .unwrap();
    let mut s = Session::new();
    s.model_mut().objects.insert("W".into(), f.clone());
    s.execute("wall", &json!({"points": [[-2500, 0], [2500, 0]]})).unwrap();
    let window = s.execute("window", &json!({"at": [0, 0], "object": "W", "variant": "T", "sill": 0})).unwrap()["id"].as_u64().unwrap();
    let values = f.values("T", &BTreeMap::new()).unwrap();
    let mut st = stage(std::sync::Arc::unwrap_or_clone(s.model.clone()), &f, &values, &|_| true);
    let d = st.draw(Which::Plan, 600, 400, 1.0, P2(0.0, 0.0)).unwrap().drawing;
    let cut = d
        .prims
        .iter()
        .zip(&d.parts)
        .zip(&d.owners)
        .filter(|((p, part), owner)| {
            **part == render::Part::Cut && owner.is_some_and(|o| o == window) && matches!(p, render::Prim::Line { closed: true, .. })
        })
        .count();
    assert_eq!(cut, 2, "each jamb cut");
    // Each a 50 by 80 ring, at either end of the opening.
    let rings: Vec<Vec<P2>> = d
        .prims
        .iter()
        .zip(&d.parts)
        .zip(&d.owners)
        .filter(|((_, part), owner)| **part == render::Part::Cut && owner.is_some_and(|o| o == window))
        .filter_map(|((p, _), _)| match p {
            render::Prim::Line { pts, closed: true, .. } => Some(pts.iter().map(|q| d.view.mm(*q)).collect()),
            _ => None,
        })
        .collect();
    for ring in &rings {
        let (x0, x1) = ring.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), q| (a.min(q.0), b.max(q.0)));
        assert!((x1 - x0 - 50.0).abs() < 2.0 && (x0.abs() - 575.0).abs() < 30.0, "a jamb: {x0} to {x1}");
    }
}

/// The lines drawn in projection of what `window` owns in `d`, in mm: each straight piece.
fn seen_lines(d: &render::Drawing, window: openarchistudio_core::ids::Id) -> Vec<(P2, P2)> {
    d.prims
        .iter()
        .zip(&d.parts)
        .zip(&d.owners)
        .filter(|((_, part), owner)| **part == render::Part::Projection && **owner == Some(window))
        .flat_map(|((p, _), _)| match p {
            render::Prim::Line { pts, .. } => pts.windows(2).map(|w| (d.view.mm(w[0]), d.view.mm(w[1]))).collect(),
            _ => Vec::new(),
        })
        .collect()
}

/// F10b: a window's forms below the plan's cut plane are seen from it, in projection, as walls below the cut are: the
/// frame's lower rail between its cut jambs, and a sill board outside the wall; its head and a hood over the cut are not
/// drawn. In the object's plan and the project's.
#[test]
fn a_window_objects_plan_sees_its_forms_below_the_cut_and_not_above() {
    let f: ObjectDefinition = serde_json::from_value(json!({
        "category": "window",
        "parameters": [{"name": "Width", "value": 1200}, {"name": "Height", "value": 1500}],
        "types": {"T": {}},
        "forms": [
            {"host": {"plane": openarchistudio_core::object::planes::CENTER_FRONT_BACK}, "from": -40, "to": 40, "sketch": [
                {"start": [-600, 0], "end": [600, 0]}, {"start": [600, 0], "end": [600, 1500]},
                {"start": [600, 1500], "end": [-600, 1500]}, {"start": [-600, 1500], "end": [-600, 0]},
                {"start": [-550, 50], "end": [-550, 1450]}, {"start": [-550, 1450], "end": [550, 1450]},
                {"start": [550, 1450], "end": [550, 50]}, {"start": [550, 50], "end": [-550, 50]}]},
            {"profile": [[-650, -150], [650, -150], [650, -40], [-650, -40]], "from": 0, "to": 30},
            {"profile": [[-650, 40], [650, 40], [650, 160], [-650, 160]], "from": 1400, "to": 1450}
        ],
    }))
    .unwrap();
    let mut s = Session::new();
    s.model_mut().objects.insert("W".into(), f.clone());
    s.execute("wall", &json!({"points": [[-2500, 0], [2500, 0]]})).unwrap();
    let window = s.execute("window", &json!({"at": [0, 0], "object": "W", "variant": "T", "sill": 0})).unwrap()["id"].as_u64().unwrap();
    let values = f.values("T", &BTreeMap::new()).unwrap();
    let mut st = stage(std::sync::Arc::unwrap_or_clone(s.model.clone()), &f, &values, &|_| true);
    let object = st.draw(Which::Plan, 600, 400, 1.0, P2(0.0, 0.0)).unwrap().drawing;
    let staged_window =
        st.model.elements.iter().find(|(_, e)| matches!(e, openarchistudio_core::model::Element::Window(_))).map(|(id, _)| *id).unwrap();
    let view = render::View { angle: 0.0, scale: 0.2, cx: 0.0, cy: 0.0, width: 600, height: 400 };
    let project = render::draw(&s.model, 100000, view);
    for (d, owner, which) in [(&object, staged_window, "object"), (&project, window, "project")] {
        let lines = seen_lines(d, owner);
        let along = |y: f64, x0: f64, x1: f64| {
            lines.iter().any(|(a, b)| (a.1 - y).abs() < 2.0 && (b.1 - y).abs() < 2.0 && a.0.min(b.0) <= x0 && a.0.max(b.0) >= x1)
        };
        let at = |y: f64| lines.iter().any(|(a, b)| (a.1 - y).abs() < 2.0 && (b.1 - y).abs() < 2.0 && a.dist(*b) > 50.0);
        // The lower rail's faces between the jambs, which the cut covers.
        let rail = [-40.0, 40.0].iter().filter(|y| along(**y, -500.0, 500.0)).count();
        assert_eq!(rail, 2, "{which}: the lower rail between the jambs: {lines:?}");
        assert!(
            !lines.iter().any(|(a, b)| (a.1.abs() - 40.0).abs() < 2.0 && a.0.abs().min(b.0.abs()) > 560.0),
            "{which}: not over the cut jambs: {lines:?}"
        );
        // The sill board's outer edge on one side, all along it; nothing of the hood over the cut on the other.
        let (board, hood) = (at(150.0) || at(-150.0), at(160.0) || at(-160.0));
        assert!(board, "{which}: the sill board below the cut: {lines:?}");
        assert!(!hood, "{which}: nothing above the cut: {lines:?}");
        // Lighter than the cut: the projection pen.
        let width = |part: render::Part| {
            d.prims.iter().zip(&d.parts).zip(&d.owners).filter(|((_, p), o)| **p == part && **o == Some(owner)).find_map(|((p, _), _)| {
                match p {
                    render::Prim::Line { width, .. } => Some(*width),
                    _ => None,
                }
            })
        };
        assert!(width(render::Part::Projection).unwrap() < width(render::Part::Cut).unwrap(), "{which}: lighter than the cut");
    }
}

#[test]
fn the_plan_cuts_a_form_crossing_its_cut_plane_and_sees_the_others() {
    for (z0, z1, crossing) in [(0.0, 2000.0, true), (0.0, 800.0, false), (1500.0, 2500.0, false)] {
        let f = boxed(z0, z1);
        assert_eq!(plan_cut(&f.pieces(&f.values("T", &BTreeMap::new()).unwrap()).unwrap()[0].tris, 1200.0).len(), usize::from(crossing));
        let mut st = staged(&f);
        let shown = st.draw(Which::Plan, 600, 400, 1.0, P2(0.0, 0.0)).unwrap();
        let d = &shown.drawing;
        let cut = d
            .prims
            .iter()
            .zip(&d.parts)
            .filter(|(p, part)| **part == render::Part::Cut && matches!(p, render::Prim::Line { closed: true, .. }))
            .count();
        assert_eq!(cut > 0, crossing, "from {z0} to {z1}: cut only where it crosses 1200");
        // Seen whatever its height: ink along its south edge.
        let at = shown.view.px(P2(750.0, 300.0));
        let dark = (-2..=2).any(|dy| pixel(&shown, (at.0, at.1 + dy as f32))[0] < 200);
        assert!(dark, "from {z0} to {z1}: its outline is drawn");
    }
    // The cut is wider than what is seen: the cut pen.
    let mut st = staged(&boxed(0.0, 2000.0));
    let d = st.draw(Which::Plan, 600, 400, 1.0, P2(0.0, 0.0)).unwrap().drawing;
    let width = |part: render::Part| {
        d.prims
            .iter()
            .zip(&d.parts)
            .filter(|(_, p)| **p == part)
            .filter_map(|(p, _)| match p {
                render::Prim::Line { width, .. } => Some(*width),
                _ => None,
            })
            .fold(0.0f32, f32::max)
    };
    assert!(width(render::Part::Cut) > width(render::Part::Projection), "cut heavier than seen");
}

#[test]
fn the_plan_draws_the_center_planes_and_the_objects_own_dashed_green_named() {
    let mut st = staged(&boxed(0.0, 2000.0));
    assert_eq!(st.planes.len(), 3, "the two Center datums and Edge; Ref. Level is the level");
    let shown = st.draw(Which::Plan, 600, 400, 1.0, P2(0.0, 0.0)).unwrap();
    for (x, y) in [(0.0, 1000.0), (1000.0, 0.0), (-400.0, 1000.0)] {
        let at = shown.view.px(P2(x, y));
        // Dashed: somewhere within a dash's length along it.
        let along_x = x == 1000.0;
        let some = (0..20).any(|k| {
            let d = k as f32;
            green_near(&shown, if along_x { (at.0 + d, at.1) } else { (at.0, at.1 + d) })
        });
        assert!(some, "a green trace at ({x}, {y})");
    }
    assert!(st.model.levels().len() == 1 && st.model.levels()[0].1.name == "Ref. Level");
}

/// F10: Ref. Level, drawn as a level in an elevation, is picked there as the object's datum, as a plane's trace is.
#[test]
fn ref_level_drawn_as_a_level_in_an_elevation_is_picked_as_the_datum() {
    let mut st = staged(&boxed(0.0, 1500.0));
    let shown = st.draw(Which::Elevation(Side::Front), 600, 400, 1.0, P2(0.0, 0.0)).unwrap();
    let at = shown.view.px(st.to_view(Which::Elevation(Side::Front), [-1300.0, 0.0, 0.0]));
    let picked: Vec<Guid> = shown.drawing.pick_all(at, 6.0).into_iter().filter_map(|id| st.plane_of(id)).collect();
    assert_eq!(picked.first(), Some(&openarchistudio_core::object::planes::REF_LEVEL), "{picked:?}");
}

/// Each elevation sees the box (east of the origin, behind it) on its own side of the Center plane across it: Front
/// (looking north) on the right, Back on the left, Left (looking east) on the left, Right on the right, as Revit's.
#[test]
fn each_elevation_looks_from_its_own_side() {
    let mut st = staged(&boxed(0.0, 1500.0));
    for (side, right) in [(Side::Front, true), (Side::Back, false), (Side::Left, false), (Side::Right, true)] {
        let shown = st.draw(Which::Elevation(side), 600, 400, 1.0, P2(0.0, 0.0)).unwrap();
        let centre = shown.view.px(st.to_view(Which::Elevation(side), [0.0, 0.0, 0.0])).0;
        let row = shown.view.px(P2(0.0, 1000.0)).1;
        // The box's edges, dark, at half its height.
        let dark: Vec<f32> = (0..shown.view.width)
            .map(|x| x as f32)
            .filter(|x| {
                let c = pixel(&shown, (*x, row));
                c[0] < 100 && c[1] < 100 && c[2] < 100
            })
            .collect();
        assert!(!dark.is_empty(), "{side:?}: the box is seen");
        assert!(
            dark.iter().all(|x| (*x > centre) == right),
            "{side:?}: the box on the {} of {centre}: {dark:?}",
            if right { "right" } else { "left" }
        );
        // Ref. Level, at height 0, as a level: its name.
        assert!(shown.drawing.prims.len() > 4);
        // The Center plane across it, dashed green.
        let at = shown.view.px(st.to_view(Which::Elevation(side), [0.0, 0.0, 1000.0]));
        assert!((0..20).any(|k| green_near(&shown, (at.0, at.1 + k as f32))), "{side:?}: the Center plane across it");
    }
}

#[test]
fn a_plane_drawn_in_plan_stands_upright_and_in_an_elevation_faces_across_it() {
    let st = staged(&boxed(0.0, 500.0));
    let (s, e, up) = new_plane(&st, Which::Plan, P2(0.0, -500.0), P2(0.0, 500.0)).unwrap();
    assert_eq!((s, e, up), ([0.0, -500.0, 0.0], [0.0, 500.0, 0.0], [0.0, 0.0, 1.0]));
    for side in Side::ALL {
        let w = Which::Elevation(side);
        let (a, b) = (st.to_view(w, [0.0, 0.0, 100.0]), st.to_view(w, [0.0, 0.0, 900.0]));
        let (s, e, up) = new_plane(&st, w, a, b).unwrap();
        assert!(view3d::dot(view3d::sub(s, [0.0, 0.0, 100.0]), view3d::sub(s, [0.0, 0.0, 100.0])) < 1e-6, "{side:?}: {s:?}");
        assert!((e[2] - 900.0).abs() < 1e-6);
        let normal = view3d::cross(view3d::sub(e, s), up);
        let l = side.looking();
        assert!((normal[0] * l.0 + normal[1] * l.1).abs() < 1e-6, "{side:?}: its normal lies in the elevation's plane");
    }
    assert!(new_plane(&st, Which::Plan, P2(1.0, 1.0), P2(1.0, 1.0)).is_none());
}

/// Pick a line: the reference line drawn nearest the click, within reach; one seen end on is a point.
#[test]
fn a_reference_line_is_found_where_a_view_draws_it() {
    let mut f = boxed(0.0, 500.0);
    let line = |start: P3, end: P3, host: Guid| openarchistudio_core::object::planes::RefLine {
        guid: Guid::new(),
        start,
        end,
        host: openarchistudio_core::object::planes::PlaneRef::Plane(host),
        ..Default::default()
    };
    f.lines.push(line([-1200.0, -1000.0, 0.0], [-600.0, -1000.0, 0.0], openarchistudio_core::object::planes::REF_LEVEL));
    f.lines.push(line([-1500.0, 0.0, 0.0], [-1500.0, 0.0, 1200.0], openarchistudio_core::object::planes::CENTER_FRONT_BACK));
    let st = staged(&f);
    assert_eq!(st.line_at(Which::Plan, P2(-900.0, -1010.0), 20.0), Some(0));
    assert_eq!(st.line_at(Which::Plan, P2(-900.0, -1100.0), 20.0), None, "out of reach");
    assert_eq!(st.line_at(Which::Plan, P2(-1505.0, 0.0), 20.0), Some(1), "end on, a point");
    let front = Which::Elevation(Side::Front);
    let at = st.to_view(front, [-1500.0, 0.0, 600.0]);
    assert_eq!(st.line_at(front, at, 5.0), Some(1));
}

/// The object's reference lines in its plan and its Front elevation: solid green, thinner than the planes' dashed traces,
/// each as the view sees it; one seen end on (upright, in plan) draws nothing there.
#[test]
fn reference_lines_are_drawn_solid_green_and_thin_in_plan_and_in_an_elevation() {
    let mut f = boxed(0.0, 500.0);
    let line = |start: P3, end: P3, host: Guid| openarchistudio_core::object::planes::RefLine {
        guid: Guid::new(),
        start,
        end,
        host: openarchistudio_core::object::planes::PlaneRef::Plane(host),
        ..Default::default()
    };
    // One on Ref. Level, in front; one upright on Center (Front/Back).
    f.lines.push(line([-1200.0, -1000.0, 0.0], [-600.0, -1000.0, 0.0], openarchistudio_core::object::planes::REF_LEVEL));
    f.lines.push(line([-1500.0, 0.0, 0.0], [-1500.0, 0.0, 1200.0], openarchistudio_core::object::planes::CENTER_FRONT_BACK));
    let mut st = staged(&f);
    let solid = |d: &Drawing| -> Vec<f32> {
        d.prims
            .iter()
            .zip(&d.owners)
            .filter_map(|(p, o)| match p {
                render::Prim::Line { dash: None, color, width, .. } if o.is_none() && *color == render::REFERENCE_PLANE => Some(*width),
                _ => None,
            })
            .collect()
    };
    let dashed = |d: &Drawing| -> f32 {
        d.prims
            .iter()
            .filter_map(|p| match p {
                render::Prim::Line { dash: Some(_), color, width, .. } if *color == render::REFERENCE_PLANE => Some(*width),
                _ => None,
            })
            .fold(f32::MAX, f32::min)
    };
    let plan = st.draw(Which::Plan, 600, 400, 1.0, P2(0.0, 0.0)).unwrap();
    assert_eq!(solid(&plan.drawing).len(), 1, "in plan the level line; the upright one is seen end on");
    assert!(solid(&plan.drawing).iter().all(|w| *w < dashed(&plan.drawing)), "thinner than a plane");
    // Green all along it, unbroken.
    for x in [-1150.0, -1000.0, -900.0, -800.0, -650.0] {
        assert!(green_near(&plan, plan.view.px(P2(x, -1000.0))), "in plan at {x}");
    }
    assert!(!green_near(&plan, plan.view.px(P2(-1000.0, -1300.0))), "nothing beside it");
    let front = Which::Elevation(Side::Front);
    let shown = st.draw(front, 600, 400, 1.0, P2(0.0, 0.0)).unwrap();
    assert_eq!(solid(&shown.drawing).len(), 2, "in Front both");
    for x in [-1150.0, -900.0, -650.0] {
        assert!(green_near(&shown, shown.view.px(st.to_view(front, [x, -1000.0, 0.0]))), "across Front at {x}");
    }
    for z in [100.0, 600.0, 1100.0] {
        assert!(green_near(&shown, shown.view.px(st.to_view(front, [-1500.0, 0.0, z]))), "upright in Front at {z}");
    }
}

/// A plane drawn into a picture of the box through its middle (level at 1000): where the box stands in front of it (above
/// it, seen from above) the box keeps its colours; where the box is behind it, and where nothing is, the plane tints.
#[test]
fn a_plane_drawn_into_a_picture_is_hidden_by_forms_in_front_of_it() {
    let f = boxed(0.0, 2000.0);
    let st = staged(&f);
    let scene = view3d::Scene::new(&st.model);
    let cam = scene.fit(view3d::AZIMUTH, view3d::ELEVATION, 400, 300);
    let before = scene.render(&cam, &[]);
    let mut after = before.clone();
    let (across, up) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    let tint = [30, 70, 140, 60];
    after.draw_plane(&cam, [0.0, 0.0, 1000.0], (across, up), ((-3000.0, -3000.0), (3000.0, 3000.0)), 100.0, tint, tint, tint);
    let (mut front, mut behind, mut empty) = (0, 0, 0);
    for y in 0..300 {
        for x in 0..400 {
            let (fx, fy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let k = 4 * (y * 400 + x) as usize;
            let changed = before.rgba[k..k + 3] != after.rgba[k..k + 3];
            match before.point(&cam, fx, fy) {
                Some(p) if p[2] > 1050.0 => {
                    assert!(!changed, "({x}, {y}) on the box above the plane keeps its colour");
                    front += 1;
                }
                Some(p) if p[2] < 950.0 && cam.on((fx, fy), [0.0, 0.0, 1000.0], [0.0, 0.0, 1.0]).is_some() => {
                    assert!(changed, "({x}, {y}) on the box below the plane is tinted");
                    behind += 1;
                }
                None if cam
                    .on((fx, fy), [0.0, 0.0, 1000.0], [0.0, 0.0, 1.0])
                    .is_some_and(|q| q[0].abs() < 2900.0 && q[1].abs() < 2900.0) =>
                {
                    assert!(changed, "({x}, {y}) on nothing is tinted");
                    empty += 1;
                }
                _ => {}
            }
        }
    }
    assert!(front > 50 && behind > 50 && empty > 50, "{front} {behind} {empty}");
}

/// A mark on the box's top, where it lies, shows there (no face it lies on hides it); a line through the box is hidden
/// where the box stands in front of it; and {3D}'s picking finds the box where it is seen and nothing beside it.
#[test]
fn a_mark_shows_on_a_face_it_lies_on_a_line_is_hidden_inside_a_form_and_3d_finds_the_form_seen() {
    let f = boxed(0.0, 2000.0);
    let st = staged(&f);
    let scene = view3d::Scene::new(&st.model);
    let cam = scene.fit(view3d::AZIMUTH, view3d::ELEVATION, 400, 300);
    let before = scene.render(&cam, &[]);
    let red = [200, 0, 0, 255];
    let level = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    let mark = view3d::PlaneMark {
        origin: [0.0, 0.0, 2000.0],
        axes: level,
        lo: (-3000.0, -3000.0),
        hi: (3000.0, 3000.0),
        step: 0.0,
        fill: red,
        grid: red,
        edge: red,
        edge_width: 1.0,
    };
    let mut after = before.clone();
    after.draw_marks(&cam, &[mark]);
    for (x, y) in [(600.0, 350.0), (750.0, 450.0), (950.0, 550.0)] {
        let (px, py, _) = cam.project([x, y, 2000.0]);
        assert_eq!(after.color(px, py), openarchistudio_core::render::Rgb(200, 0, 0), "the box's top at ({x}, {y}) shows the mark");
    }
    // A line west to east through the box at 1000: hidden where the box is in front of it, drawn where nothing is.
    let mut lined = before.clone();
    lined.draw_line(&cam, [[-1000.0, 450.0, 1000.0], [2500.0, 450.0, 1000.0]], 3.0, red);
    let at = |x: f64| cam.project([x, 450.0, 1000.0]);
    let (inside, outside) = (at(750.0), at(-500.0));
    assert_eq!(lined.color(inside.0, inside.1), before.color(inside.0, inside.1), "hidden inside the box");
    assert_eq!(lined.color(outside.0, outside.1), openarchistudio_core::render::Rgb(200, 0, 0), "drawn where nothing hides it");
    let values = f.values("T", &BTreeMap::new()).unwrap();
    let top = cam.project([750.0, 450.0, 2000.0]);
    assert_eq!(part_at_3d(&f, &values, &cam, (top.0, top.1)), Some(Part::Form(0)));
    assert_eq!(part_at_3d(&f, &values, &cam, (2.5, 2.5)), None);
}

#[test]
fn a_form_is_found_where_it_is_drawn() {
    let f = boxed(0.0, 500.0);
    let st = staged(&f);
    let values = f.values("T", &BTreeMap::new()).unwrap();
    assert_eq!(form_at(&f, &values, &st, Which::Plan, P2(750.0, 450.0)), Some(0));
    assert_eq!(form_at(&f, &values, &st, Which::Plan, P2(-750.0, 450.0)), None);
    let front = Which::Elevation(Side::Front);
    assert_eq!(form_at(&f, &values, &st, front, st.to_view(front, [750.0, 0.0, 250.0])), Some(0));
    assert_eq!(form_at(&f, &values, &st, front, st.to_view(front, [750.0, 0.0, 900.0])), None);
    assert!(!outline(&f, &values, &st, front, 0).is_empty());
}

/// FE-20, Select Elements by Face off: an L, as a form and as a nested instance, is picked by the edges the view draws, its
/// inner corner's among them, and not by its hull's chord across the empty corner.
#[test]
fn an_l_is_picked_by_its_inner_edges_and_not_by_its_hulls_chord() {
    let ell = json!({"category": "generic", "types": {"T": {}},
            "forms": [{"profile": [[0, 0], [1000, 0], [1000, 500], [500, 500], [500, 1000], [0, 1000]], "from": 0, "to": 300}]});
    let mut f: ObjectDefinition = serde_json::from_value(ell.clone()).unwrap();
    f.nested.push(serde_json::from_value(json!({"name": "Ell", "object": ell})).unwrap());
    f.nested_instances.push(serde_json::from_value(json!({"object": "Ell", "variant": "T", "at": [3000, 0]})).unwrap());
    let st = staged(&f);
    let values = f.values("T", &BTreeMap::new()).unwrap();
    let at = |x: f64, y: f64| st.to_view(Which::Plan, [x, y, 0.0]);
    for (x, y) in [(750.0, 500.0), (500.0, 750.0), (1000.0, 250.0)] {
        assert_eq!(form_edge_at(&f, &values, &st, Which::Plan, at(x, y), 20.0), Some(0), "the form's edge at ({x}, {y})");
        assert_eq!(nested_edge_at(&f, &values, &st, Which::Plan, at(x + 3000.0, y), 20.0), Some(0), "the instance's at ({x}, {y})");
    }
    assert_eq!(form_edge_at(&f, &values, &st, Which::Plan, at(750.0, 750.0), 20.0), None, "the chord: nothing drawn there");
    assert_eq!(nested_edge_at(&f, &values, &st, Which::Plan, at(3750.0, 750.0), 20.0), None, "nor the instance's");
    let edges = nested_outline_edges(&f, &values, &st, Which::Plan, 0);
    assert!(edges.iter().all(|(a, b)| a.dist(*b) > 0.0) && !edges.is_empty(), "{edges:?}");
    assert!(nested_outline_edges(&f, &values, &st, Which::Plan, 1).is_empty(), "no such instance");
}

/// A selected form is drawn by its edges as seen: an L in plan with its notch and no diagonal across it; from the front its
/// outline, the notch's wall behind its foot left out; from the back that wall's line too.
#[test]
fn an_l_is_drawn_by_its_own_edges_not_its_hull() {
    let f: ObjectDefinition = serde_json::from_value(json!({
        "category": "generic",
        "types": {"T": {}},
        "forms": [{"profile": [[0, 0], [1000, 0], [1000, 500], [500, 500], [500, 1000], [0, 1000]], "from": 0, "to": 300}],
    }))
    .unwrap();
    let st = staged(&f);
    let values = f.values("T", &BTreeMap::new()).unwrap();
    let on = |which: Which, edges: &[(P2, P2)], a: P3, b: P3| {
        let (p, q) = (st.to_view(which, a), st.to_view(which, b));
        edges.iter().any(|(x, y)| (x.dist(p) < 1e-6 && y.dist(q) < 1e-6) || (x.dist(q) < 1e-6 && y.dist(p) < 1e-6))
    };
    let plan = outline_edges(&f, &values, &st, Which::Plan, 0);
    assert!(on(Which::Plan, &plan, [1000.0, 500.0, 300.0], [500.0, 500.0, 300.0]), "{plan:?}");
    assert!(on(Which::Plan, &plan, [500.0, 500.0, 300.0], [500.0, 1000.0, 300.0]));
    assert!(!on(Which::Plan, &plan, [1000.0, 500.0, 300.0], [500.0, 1000.0, 300.0]), "no diagonal");
    let front = Which::Elevation(Side::Front);
    let edges = outline_edges(&f, &values, &st, front, 0);
    assert!(on(front, &edges, [0.0, 0.0, 300.0], [1000.0, 0.0, 300.0]), "{edges:?}");
    let x500 = |edges: &[(P2, P2)], which: Which| {
        let p = st.to_view(which, [500.0, 0.0, 0.0]).0;
        edges.iter().any(|(a, b)| (a.0 - p).abs() < 1e-6 && (b.0 - p).abs() < 1e-6)
    };
    assert!(!x500(&edges, front), "the notch's wall is behind the foot");
    let back = Which::Elevation(Side::Back);
    assert!(x500(&outline_edges(&f, &values, &st, back, 0), back), "seen across the notch");
}

/// The far walls of a hole through a form are behind its face from the front, and drawn from above; a Blend seen from above
/// keeps its top's outline, where its top and its leaning sides, both turned to the eye, meet.
#[test]
fn a_holes_far_walls_are_hidden_and_a_blends_top_is_drawn() {
    let f: ObjectDefinition = serde_json::from_value(json!({
        "category": "generic",
        "types": {"T": {}},
        "forms": [{"sketch": [
            {"start": [0, 0], "end": [1000, 0]}, {"start": [1000, 0], "end": [1000, 1000]},
            {"start": [1000, 1000], "end": [0, 1000]}, {"start": [0, 1000], "end": [0, 0]},
            {"start": [400, 400], "end": [400, 600]}, {"start": [400, 600], "end": [600, 600]},
            {"start": [600, 600], "end": [600, 400]}, {"start": [600, 400], "end": [400, 400]}], "from": 0, "to": 1000}],
    }))
    .unwrap();
    let st = staged(&f);
    let values = f.values("T", &BTreeMap::new()).unwrap();
    let front = Which::Elevation(Side::Front);
    let at_x = |edges: &[(P2, P2)], which: Which, x: f64| {
        let p = st.to_view(which, [x, 0.0, 0.0]).0;
        edges.iter().any(|(a, b)| (a.0 - p).abs() < 1e-6 && (b.0 - p).abs() < 1e-6)
    };
    let edges = outline_edges(&f, &values, &st, front, 0);
    assert!(at_x(&edges, front, 0.0) && at_x(&edges, front, 1000.0), "{edges:?}");
    assert!(!at_x(&edges, front, 400.0) && !at_x(&edges, front, 600.0), "the hole's walls are behind the face: {edges:?}");
    let plan = outline_edges(&f, &values, &st, Which::Plan, 0);
    let hole = st.to_view(Which::Plan, [400.0, 500.0, 1000.0]);
    assert!(plan.iter().any(|(a, b)| (a.0 - hole.0).abs() < 1e-6 && (b.0 - hole.0).abs() < 1e-6), "the hole from above: {plan:?}");
    let blend: ObjectDefinition = serde_json::from_value(json!({
        "category": "generic",
        "types": {"T": {}},
        "forms": [{"sketch": [
            {"start": [0, 0], "end": [600, 0]}, {"start": [600, 0], "end": [600, 600]},
            {"start": [600, 600], "end": [0, 600]}, {"start": [0, 600], "end": [0, 0]}],
            "top": [{"start": [200, 200], "end": [400, 200]}, {"start": [400, 200], "end": [400, 400]},
            {"start": [400, 400], "end": [200, 400]}, {"start": [200, 400], "end": [200, 200]}], "from": 0, "to": 800}],
    }))
    .unwrap();
    let st = staged(&blend);
    let plan = outline_edges(&blend, &values, &st, Which::Plan, 0);
    let (p, q) = (st.to_view(Which::Plan, [200.0, 200.0, 800.0]), st.to_view(Which::Plan, [400.0, 200.0, 800.0]));
    let has = |p: P2, q: P2| plan.iter().any(|(a, b)| (a.dist(p) < 1e-6 && b.dist(q) < 1e-6) || (a.dist(q) < 1e-6 && b.dist(p) < 1e-6));
    let along = plan
        .iter()
        .filter(|(a, b)| {
            (a.1 - p.1).abs() < 1e-6
                && (b.1 - p.1).abs() < 1e-6
                && a.0.min(b.0) >= p.0.min(q.0) - 1e-6
                && a.0.max(b.0) <= p.0.max(q.0) + 1e-6
        })
        .count();
    assert!(has(p, q) || along > 0, "the top's edge: {plan:?}");
}

/// A box object's planes, the datums with Left, Right, Front, Back and Top of its own, drawn in every view: no plane's
/// name lies on any plane's trace, its own or another's.
/// Fitted, no elevation mark (its name with it) is cut at a plan's edge, in a narrow window as in a wide one: each is
/// wholly inside, 8 px clear of the edges, or wholly outside; a wide one keeps the room's frame. An elevation draws all it
/// draws inside its picture.
#[test]
fn a_fitted_view_shows_every_elevation_mark_whole() {
    use openarchistudio_core::render::Prim;
    let mut st = staged(&boxed(0.0, 2000.0));
    let views = [Which::Plan, Which::Ceiling].into_iter().chain(Side::ALL.iter().map(|s| Which::Elevation(*s)));
    let mut refitted = 0;
    for which in views {
        for (w, h) in [(1040, 760), (900, 900), (1600, 700), (600, 900), (2400, 1400), (4000, 3000)] {
            let fitted = st.fitted(which, w, h);
            let lines = st.draw_lines_at(which, fitted, 1.0, P2(0.0, 0.0)).unwrap();
            let (wf, hf) = (w as f32, h as f32);
            if let Which::Elevation(_) = which {
                for (x, y) in lines.drawing.prims.iter().filter(|p| !matches!(p, Prim::Image { .. })).flat_map(Prim::points) {
                    assert!((-0.5..=wf + 0.5).contains(&x) && (-0.5..=hf + 0.5).contains(&y), "{which:?} {w}x{h}: ({x}, {y})");
                }
                continue;
            }
            let mut marks: BTreeMap<Id, Vec<(f32, f32)>> = BTreeMap::new();
            for (p, o) in lines.drawing.prims.iter().zip(&lines.drawing.owners) {
                if let Some(id) = o.filter(|id| matches!(st.model.elements.get(*id), Some(Element::Elevation(_)))) {
                    marks.entry(id).or_default().extend(p.points());
                }
            }
            assert_eq!(marks.len(), 4, "{which:?}: four marks");
            // All four shown, each whole.
            for (id, pts) in &marks {
                let within = |p: &(f32, f32)| (7.5..=wf - 7.5).contains(&p.0) && (7.5..=hf - 7.5).contains(&p.1);
                assert!(pts.iter().all(within), "{which:?} {w}x{h}: mark {id} not wholly in");
            }
            let room = st.frame(which, w, h, 1.0, P2(0.0, 0.0));
            refitted += usize::from(lines.view != room);
            // A frame that already holds every mark whole is kept as it is: the room's frame, where it does, else the fit,
            // which fitted again for the same size is itself. The room's frame fills the pane's height with the room, so
            // FRONT and BACK lie beyond it at any size: a plan's fit is the room and the marks.
            let room_marks = st.draw_lines_at(which, room, 1.0, P2(0.0, 0.0)).unwrap();
            let holds = room_marks
                .drawing
                .prims
                .iter()
                .zip(&room_marks.drawing.owners)
                .filter(|(_, o)| o.is_some_and(|id| matches!(st.model.elements.get(id), Some(Element::Elevation(_)))))
                .flat_map(|(p, _)| p.points())
                .all(|(x, y)| (7.5..=wf - 7.5).contains(&x) && (7.5..=hf - 7.5).contains(&y));
            if holds {
                assert_eq!(lines.view, room, "{which:?} {w}x{h}: the room's frame shows them all, and is kept");
            }
            assert_eq!(st.fitted(which, w, h), lines.view, "{which:?} {w}x{h}: fitted again, the same");
            // And the room wholly in.
            let corners = [st.room.0, st.room.1];
            for k in 0..8 {
                let (x, y) = lines.view.px(st.to_view(which, [corners[k & 1][0], corners[(k >> 1) & 1][1], corners[k >> 2][2]]));
                assert!((0.0..=wf).contains(&x) && (0.0..=hf).contains(&y), "{which:?} {w}x{h}: the room at ({x}, {y})");
            }
            assert_eq!(st.draw_lines(which, w, h, 1.0, P2(0.0, 0.0)).unwrap().view, lines.view);
        }
    }
    assert!(refitted > 0, "a narrow view is refitted");
}

/// Across a sweep of pane sizes, a plan's fit cuts no elevation mark, one the room's frame hid that a refit
/// brings partly in included.
#[test]
fn no_pane_size_leaves_a_mark_cut() {
    let mut st = staged(&boxed(0.0, 2000.0));
    let mut cut = Vec::new();
    for which in [Which::Plan, Which::Ceiling] {
        for w in (300..=1700).step_by(50) {
            for h in (300..=1300).step_by(50) {
                let lines = st.draw_lines(which, w, h, 1.0, P2(0.0, 0.0)).unwrap();
                let mut marks: BTreeMap<Id, Vec<(f32, f32)>> = BTreeMap::new();
                for (p, o) in lines.drawing.prims.iter().zip(&lines.drawing.owners) {
                    if let Some(id) = o.filter(|id| matches!(st.model.elements.get(*id), Some(Element::Elevation(_)))) {
                        marks.entry(id).or_default().extend(p.points());
                    }
                }
                let (wf, hf) = (w as f32, h as f32);
                let within = |p: &(f32, f32)| (7.5..=wf - 7.5).contains(&p.0) && (7.5..=hf - 7.5).contains(&p.1);
                let seen = |p: &(f32, f32)| (0.0..=wf).contains(&p.0) && (0.0..=hf).contains(&p.1);
                if marks.values().any(|pts| !pts.iter().all(within) && pts.iter().any(seen)) {
                    cut.push((which, w, h));
                }
            }
        }
    }
    assert!(cut.is_empty(), "{} sizes cut a mark, as {:?}", cut.len(), &cut[..cut.len().min(6)]);
}

#[test]
fn no_plane_name_lies_on_a_trace_in_any_view() {
    use openarchistudio_core::render::{Part, Prim};
    let mut f = boxed(0.0, 900.0);
    f.planes.retain(|p| p.datum());
    let plane = |name: &str, start: [f64; 3], end: [f64; 3], up: [f64; 3]| openarchistudio_core::object::planes::RefPlane {
        id: 0,
        guid: Guid::new(),
        name: name.into(),
        start,
        end,
        up,
        reference: Default::default(),
        defines_origin: false,
        subcategory: None,
        level: false,
        pivot: None,
        turned: None,
    };
    let up = [0.0, 0.0, 1.0];
    f.planes.extend([
        plane("Left", [-500.0, -2000.0, 0.0], [-500.0, 2000.0, 0.0], up),
        plane("Right", [500.0, -2000.0, 0.0], [500.0, 2000.0, 0.0], up),
        plane("Front", [-2000.0, -300.0, 0.0], [2000.0, -300.0, 0.0], up),
        plane("Back", [-2000.0, 300.0, 0.0], [2000.0, 300.0, 0.0], up),
        plane("Top", [-2000.0, 0.0, 900.0], [2000.0, 0.0, 900.0], [0.0, 1.0, 0.0]),
    ]);
    let mut st = staged(&f);
    let views = [Which::Plan, Which::Ceiling].into_iter().chain(Side::ALL.iter().map(|s| Which::Elevation(*s)));
    for which in views {
        for (w, h) in [(1200, 800), (900, 900)] {
            let shown = st.draw(which, w, h, 1.0, P2(0.0, 0.0)).unwrap();
            if let Ok(dir) = std::env::var("TMP_DUMP") {
                let (x0, y0, cw, ch) = (shown.view.width / 2 - 200, 0u32, 400u32, 120u32);
                let mut px = Vec::new();
                for y in y0..y0 + ch {
                    for x in x0..x0 + cw {
                        let i = ((y * shown.view.width + x) * 4) as usize;
                        px.extend_from_slice(&shown.rgba[i..i + 4]);
                    }
                }
                let pm = tiny_skia::Pixmap::from_vec(px, tiny_skia::IntSize::from_wh(cw, ch).unwrap()).unwrap();
                std::fs::write(format!("{dir}/{which:?}-{w}.png"), pm.encode_png().unwrap()).unwrap();
            }
            let d = &shown.drawing;
            let green = openarchistudio_core::render::REFERENCE_PLANE;
            let traces: Vec<((f32, f32), (f32, f32))> = d
                .prims
                .iter()
                .filter_map(|p| match p {
                    Prim::Line { pts, dash: Some(_), color, .. } if *color == green && pts.len() == 2 => Some((pts[0], pts[1])),
                    _ => None,
                })
                .collect();
            assert!(!traces.is_empty(), "{which:?}: its traces");
            let mut names: BTreeMap<Id, [f32; 4]> = BTreeMap::new();
            for ((prim, o), part) in d.prims.iter().zip(&d.owners).zip(&d.parts) {
                if let (Prim::Line { pts, color, .. }, Some(id), Part::Text) = (prim, o, part)
                    && *color == green
                {
                    let b = names.entry(*id).or_insert([f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
                    for &(x, y) in pts {
                        *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
                    }
                }
            }
            assert!(names.len() >= 3, "{which:?}: its planes' names: {}", names.len());
            for (id, r) in &names {
                for (a, b) in &traces {
                    // Sampled along the trace: a point of it inside the name's box is a name on a trace.
                    let on = (0..=2000).any(|i| {
                        let t = i as f32 / 2000.0;
                        let (x, y) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                        x > r[0] && x < r[2] && y > r[1] && y < r[3]
                    });
                    assert!(!on, "{which:?} {w}x{h}: the name of {id} at {r:?} lies on the trace {a:?}-{b:?}");
                }
            }
        }
    }
}

/// In a plan, no reference plane's name runs into an elevation mark (its ring, its arrow or its name): the datums'
/// at an object's default views, and a plane's drawn close to a mark, across pane sizes.
#[test]
fn no_plane_name_runs_into_an_elevation_mark() {
    use openarchistudio_core::render::{Part, Prim};
    let mut f = boxed(0.0, 900.0);
    f.planes.retain(|p| p.datum());
    let near: openarchistudio_core::object::planes::RefPlane = serde_json::from_value(serde_json::json!({
        "guid": Guid::new(), "name": "Near", "start": [-2000.0, 150.0, 0.0], "end": [2000.0, 150.0, 0.0], "up": [0.0, 0.0, 1.0]
    }))
    .unwrap();
    for planes in [Vec::new(), vec![near]] {
        let mut g = f.clone();
        g.planes.extend(planes);
        let mut st = staged(&g);
        for (w, h) in [(1290, 740), (1090, 640), (900, 900), (1600, 1000)] {
            let shown = st.draw(Which::Plan, w, h, 1.0, P2(0.0, 0.0)).unwrap();
            let d = &shown.drawing;
            let mut names: BTreeMap<Id, [f32; 4]> = BTreeMap::new();
            let mut marks: BTreeMap<Id, [f32; 4]> = BTreeMap::new();
            let grow = |b: &mut [f32; 4], pts: &[(f32, f32)]| {
                for &(x, y) in pts {
                    *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
                }
            };
            for ((prim, o), part) in d.prims.iter().zip(&d.owners).zip(&d.parts) {
                let Some(id) = o else { continue };
                let pts: Vec<(f32, f32)> = match prim {
                    Prim::Line { pts, .. } => pts.clone(),
                    Prim::Fill { rings, .. } => rings.iter().flatten().copied().collect(),
                    _ => continue,
                };
                let empty = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                match st.model.elements.get(*id) {
                    Some(Element::Elevation(_)) => grow(marks.entry(*id).or_insert(empty), &pts),
                    Some(Element::RefPlane(_)) if *part == Part::Text => grow(names.entry(*id).or_insert(empty), &pts),
                    _ => {}
                }
            }
            assert!(names.len() >= 2 && !marks.is_empty(), "{w}x{h}: names {} marks {}", names.len(), marks.len());
            // And no trace runs through a name: one slid in along its own is cut under it.
            let green = openarchistudio_core::render::REFERENCE_PLANE;
            let traces: Vec<Vec<(f32, f32)>> = d
                .prims
                .iter()
                .zip(&d.parts)
                .filter_map(|(p, part)| match p {
                    Prim::Line { pts, dash: Some(_), color, .. } if *color == green && *part != Part::Text => Some(pts.clone()),
                    _ => None,
                })
                .collect();
            for (n, r) in &names {
                for (m, b) in &marks {
                    let apart = r[2] <= b[0] || b[2] <= r[0] || r[3] <= b[1] || b[3] <= r[1];
                    assert!(apart, "{w}x{h}: the name of {n} at {r:?} runs into the mark {m} at {b:?}");
                }
                for t in &traces {
                    let on = t.windows(2).any(|s| {
                        (0..=200).any(|i| {
                            let k = i as f32 / 200.0;
                            let (x, y) = (s[0].0 + (s[1].0 - s[0].0) * k, s[0].1 + (s[1].1 - s[0].1) * k);
                            x > r[0] && x < r[2] && y > r[1] && y < r[3]
                        })
                    });
                    assert!(!on, "{w}x{h}: a trace runs through the name of {n} at {r:?}");
                }
            }
        }
    }
}

/// A name lettered beside its trace, crowded off both its ends, leaves the trace whole; only one slid in along
/// it cuts it.
#[test]
fn a_name_beside_its_trace_leaves_it_whole() {
    use openarchistudio_core::render::{Part, Prim};
    let plane = |name: &str, x: f64| -> openarchistudio_core::object::planes::RefPlane {
        serde_json::from_value(serde_json::json!({
            "guid": Guid::new(), "name": name, "start": [x, -2000.0, 0.0], "end": [x, 2000.0, 0.0], "up": [0.0, 0.0, 1.0]
        }))
        .unwrap()
    };
    // How long each of the three traces is drawn, by where it runs across the picture.
    let lengths = |names: [&str; 3]| -> BTreeMap<i64, f32> {
        let mut f = boxed(0.0, 900.0);
        f.planes.retain(|p| p.datum());
        f.planes.extend([plane(names[0], -600.0), plane(names[1], -590.0), plane(names[2], -580.0)]);
        let mut st = staged(&f);
        let shown = st.draw(Which::Plan, 1290, 740, 1.0, P2(0.0, 0.0)).unwrap();
        let d = &shown.drawing;
        let green = openarchistudio_core::render::REFERENCE_PLANE;
        let mut out: BTreeMap<i64, f32> = BTreeMap::new();
        for ((prim, o), part) in d.prims.iter().zip(&d.owners).zip(&d.parts) {
            if let (Prim::Line { pts, dash: Some(_), color, .. }, Some(id)) = (prim, o)
                && *color == green
                && *part != Part::Text
                && matches!(st.model.elements.get(*id), Some(Element::RefPlane(p)) if !p.name.contains('('))
                && pts.len() == 2
                && (pts[0].0 - pts[1].0).abs() < 0.5
            {
                *out.entry(pts[0].0.round() as i64).or_default() += (pts[1].1 - pts[0].1).abs();
            }
        }
        out
    };
    // Three close together: the third's ends are both taken, so it goes beside its trace, which stays as it is unnamed.
    let named = lengths(["Aaaa", "Bbbb", "Cccc"]);
    let bare = lengths(["", "", ""]);
    assert_eq!(bare.len(), 3, "{bare:?}");
    let longest = |m: &BTreeMap<i64, f32>| m.values().copied().fold(0.0f32, f32::max);
    // Beyond an end a trace runs no further in a plan, so a name there cuts nothing; beside it, nothing either.
    assert!(named.values().all(|l| (l - longest(&bare)).abs() < 1.0), "named {named:?} against bare {bare:?}");
}

/// In a narrow plan no reference plane's name lies over a form's drawn lines: a form's outline is in a name's way
/// as an elevation mark is.
#[test]
fn no_plane_name_lies_over_a_forms_lines_in_a_narrow_plan() {
    use openarchistudio_core::render::{Part, Prim};
    // A box across Center (Front/Back) and running east toward the RIGHT mark, as the starter box does narrowed.
    let f: ObjectDefinition = serde_json::from_value(json!({
        "category": "generic",
        "types": {"T": {}},
        "forms": [{"profile": [[-500, -300], [1500, -300], [1500, 300], [-500, 300]], "to": 900}],
    }))
    .unwrap();
    let mut st = staged(&f);
    for (w, h) in [(640, 320), (520, 300), (800, 360)] {
        let shown = st.draw(Which::Plan, w, h, 1.0, P2(0.0, 0.0)).unwrap();
        let d = &shown.drawing;
        let mut names: BTreeMap<Id, [f32; 4]> = BTreeMap::new();
        let mut lines: Vec<((f32, f32), (f32, f32))> = Vec::new();
        for ((prim, o), part) in d.prims.iter().zip(&d.owners).zip(&d.parts) {
            let Some(id) = o else { continue };
            match (st.model.elements.get(*id), prim) {
                (Some(Element::RefPlane(_)), Prim::Line { pts, .. }) if *part == Part::Text => {
                    let b = names.entry(*id).or_insert([f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
                    for &(x, y) in pts {
                        *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
                    }
                }
                (Some(Element::Component(_)), Prim::Line { pts, closed, .. }) => {
                    lines.extend(pts.windows(2).map(|s| (s[0], s[1])));
                    if *closed && pts.len() > 2 {
                        lines.push((pts[pts.len() - 1], pts[0]));
                    }
                }
                _ => {}
            }
        }
        assert!(names.len() >= 2 && !lines.is_empty(), "{w}x{h}: names {} lines {}", names.len(), lines.len());
        for (n, r) in &names {
            for (a, b) in &lines {
                let over = (0..=100).any(|i| {
                    let k = i as f32 / 100.0;
                    let (x, y) = (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k);
                    x > r[0] && x < r[2] && y > r[1] && y < r[3]
                });
                assert!(!over, "{w}x{h}: the name of {n} at {r:?} lies over the form's line {a:?}-{b:?}");
            }
        }
    }
}

/// A pane too small to hold a mark keeps the room's frame, of a finite scale, never one of none.
#[test]
fn a_tiny_plan_keeps_a_finite_frame() {
    let mut st = staged(&boxed(0.0, 900.0));
    for (w, h) in [(1, 1), (16, 16), (10, 300), (300, 10), (40, 40)] {
        let v = st.fitted(Which::Plan, w, h);
        assert!(v.scale.is_finite() && v.cx.is_finite() && v.cy.is_finite(), "{w}x{h}: {v:?}");
    }
}
