use openarchistudio_core::engine::Session;
use openarchistudio_core::geom;
use openarchistudio_core::geom::P2;
use openarchistudio_core::ids::Id;
use openarchistudio_core::model::Element;
use openarchistudio_core::walls::*;
use std::f64::consts::PI;

fn session(script: &str) -> Session {
    let mut s = Session::new();
    s.script(script).unwrap();
    s
}

fn near(a: P2, b: P2) -> bool {
    a.dist(b) < 1e-6
}

#[test]
fn a_walls_openings_from_the_lookup_are_those_every_element_names_it_host_of_in_order() {
    let m = openarchistudio_core::sample::tower::small_tower(2).unwrap_or_else(|e| panic!("{e}"));
    let (mut walls, mut holed) = (0, 0);
    for (id, e) in m.elements.iter() {
        let Element::Wall(_) = e else { continue };
        let guid = m.guid(*id);
        let every: Vec<&Element> =
            m.elements.values().filter(|e| matches!(e, Element::Door(o) | Element::Window(o) if o.host == guid)).collect();
        let found: Vec<&Element> = openings_of(&m, *id, None).collect();
        assert_eq!(found, every, "wall {id}");
        walls += 1;
        holed += usize::from(!every.is_empty());
    }
    assert!(walls > 20 && holed > 10, "{walls} walls, {holed} with openings: the tower should have both");
}

/// Two 200 mm walls leaving the origin, east and `degrees` round from it.
fn corner(degrees: f64) -> Session {
    let (x, y) = (4000.0 * degrees.to_radians().cos(), 4000.0 * degrees.to_radians().sin());
    session(&format!(r#"wall {{"points": [[4000, 0], [0, 0], [{x}, {y}]]}}"#))
}

#[test]
fn walls_meet_at_any_angle_in_a_mitre() {
    for degrees in [90.0, 60.0, 120.0, 150.0] {
        let s = corner(degrees);
        let (a, b) = (outline(&s.model, 100002), outline(&s.model, 100003));
        // The faces cross on the bisector, 100 / sin(half the angle) from the corner, both ways.
        let half = (degrees / 2.0f64).to_radians();
        let inner = P2(half.cos(), half.sin()) * (100.0 / half.sin());
        for o in [&a, &b] {
            assert!(o.iter().any(|p| near(*p, inner)) && o.iter().any(|p| near(*p, inner * -1.0)), "{degrees}°: {o:?}");
            // Mitred, each is as big as its length times its thickness: nothing overlaps, nothing's missing.
            assert!((geom::area(o).abs() - 800_000.0).abs() < 1e-3, "{degrees}°: {}", geom::area(o));
        }
    }
}

#[test]
fn ordered_corner_takeoff_shares_only_the_common_height_and_keeps_the_mitre() {
    let mut s = session(
        r#"wall {"points":[[4000,0],[0,0]],"height":3000,"takeoff_order":[2,1]}
               wall {"points":[[0,0],[0,4000]],"height":6000,"takeoff_order":[2,2]}"#,
    );
    let volumes = |s: &Session| [100002, 100003].map(|id| s.model.volume(id).unwrap() / 1e9);
    let before = outline(&s.model, 100003);
    assert_eq!(before.len(), 5);
    assert!(before.contains(&P2(0., 0.)));
    // The tall wall has 3.9 m below the neighbour's top and 4 m above.
    assert_eq!(volumes(&s), [2.46, 4.74]);
    s.script(r#"modify {"id":100003,"takeoff_order":[2,0]}"#).unwrap();
    assert_eq!(volumes(&s), [2.34, 4.86]);
    assert_eq!(outline(&s.model, 100003), before);
    s.script("undo").unwrap();
    assert_eq!(volumes(&s), [2.46, 4.74]);
    s.script("redo").unwrap();
    assert_eq!(volumes(&s), [2.34, 4.86]);
    s.script(r#"modify {"id":100002,"takeoff_order":null}"#).unwrap();
    assert_eq!(volumes(&s), [2.4, 4.86]);
    assert_eq!(outline(&s.model, 100003), before);
}

#[test]
fn ordered_corner_takeoff_ignores_bodies_that_miss_the_reference_segment() {
    // Only the second wall reaches the first's axis. The low strip
    // stops just short, and the far end lies within a wall's width
    // without reaching that wall's axis.
    let mut s = session(
        r#"wall {"points":[[4000,0],[0,0]],"height":3000,"takeoff_order":[2,1]}
           wall {"points":[[0,0],[0,4000]],"height":3000,"takeoff_order":[2,2]}
           wall {"points":[[0,10],[0,2000]],"height":150,"takeoff_order":[2,3]}
           wall {"points":[[4050,-1000],[4050,1000]],"height":3000,"takeoff_order":[2,4]}"#,
    );
    let before = outline(&s.model, 100002);
    let check = |s: &Session, len: f64| {
        let q = s.model.quantities(100002).unwrap();
        assert_eq!(q.areas.net, len * 3000.);
        assert_eq!(q.volume, len * 3000. * 200.);
        assert_eq!(outline(&s.model, 100002), before);
    };
    check(&s, 4100.);
    s.script(r#"modify {"id":100002,"takeoff_order":[2,5]}"#).unwrap();
    check(&s, 3900.);
    s.script("undo").unwrap();
    check(&s, 4100.);
    s.script("redo").unwrap();
    check(&s, 3900.);
}

#[test]
fn ordered_corner_takeoff_retains_a_crossing_inside_the_end() {
    // Neither end touches the other axis. The reference segments
    // actually cross 20 mm inside the first wall, so this is a tee.
    let mut s = session(
        r#"wall {"points":[[0,0],[4000,0]],"height":3000,"takeoff_order":[2,1]}
           wall {"points":[[3980,-1000],[3980,1000]],"height":3000,"takeoff_order":[2,2]}"#,
    );
    let ordered = s.model.volume(100002).unwrap();
    s.script(r#"modify {"id":100002,"takeoff_order":null}"#).unwrap();
    assert_eq!(ordered, s.model.volume(100002).unwrap());
}

#[test]
fn ordered_corner_takeoff_counts_a_linked_run_once_at_its_first_position() {
    let mut s = session(
        r#"wall {"points":[[0,0],[0,-4000]],"location":"interior-finish","height":3000,"takeoff_order":[2,1]}
           wall {"points":[[2000,0],[0,0]],"location":"interior-finish","height":3000,"takeoff_order":[2,2]}
           wall {"points":[[0,0],[0,-4000]],"location":"interior-finish","height":3000,"takeoff_order":[2,3]}"#,
    );
    let owner = s.model.guid(100004);
    let Some(Element::Wall(shadowed)) = s.model_mut().elements.get_mut(100002) else { panic!("missing wall") };
    shadowed.contacts.push(owner);
    s.model_mut().resolve();
    let lengths = |s: &Session| [100002, 100003, 100004].map(|id| s.model.volume(id).unwrap() / 600_000.);
    assert_eq!(lengths(&s), [0., 1800., 4000.]);
    s.script(r#"modify {"id":100002,"takeoff_order":[2,4]}"#).unwrap();
    assert_eq!(lengths(&s), [0., 2000., 3800.]);
    s.script("undo").unwrap();
    assert_eq!(lengths(&s), [0., 1800., 4000.]);
    s.script("redo").unwrap();
    assert_eq!(lengths(&s), [0., 2000., 3800.]);
}

#[test]
fn ordered_corner_takeoff_separates_a_straight_continuation_from_a_return_above_it() {
    let mut s = session(
        r#"wall {"points":[[4000,0],[0,0]],"height":5000,"takeoff_order":[2,1]}
           wall {"points":[[0,0],[-4000,0]],"height":3000,"takeoff_order":[2,4]}
           wall {"points":[[0,0],[0,4000]],"base_offset":3000,"height":2000,"takeoff_order":[2,2]}"#,
    );
    let corner = |s: &Session| {
        [100002, 100003, 100004].map(|id| {
            let q = s.model.quantities(id).unwrap();
            (q.areas.net / 1e6, q.volume / 1e9)
        })
    };
    let before = outline(&s.model, 100002);
    // Below 3000 the two straight runs meet square. Above it the
    // earlier wall owns 100 mm beyond the corner's reference point.
    let first = [(20.2, 4.04), (12., 2.4), (7.8, 1.56)];
    let last = [(19.8, 3.96), (12., 2.4), (8.2, 1.64)];
    let check = |s: &Session, expected: [(f64, f64); 3]| {
        for ((area, volume), (a, v)) in corner(s).into_iter().zip(expected) {
            assert_eq!(area, a);
            // The same cuboid can be summed in a different order at a return.
            assert!((volume - v).abs() <= 2. * f64::EPSILON * v, "{volume} vs {v}");
        }
    };
    check(&s, first);
    s.script(r#"modify {"id":100002,"takeoff_order":[2,3]}"#).unwrap();
    check(&s, last);
    assert_eq!(outline(&s.model, 100002), before);
    s.script("undo").unwrap();
    check(&s, first);
    s.script("redo").unwrap();
    check(&s, last);

    // Where all three stand, the stem meets a continuous run.
    s.script(r#"modify {"id":100003,"height":5000}"#).unwrap();
    let tee = corner(&s);
    s.script(r#"modify {"id":100002,"takeoff_order":[2,1]}"#).unwrap();
    assert_eq!(corner(&s), tee);
}

#[test]
fn ordered_corner_takeoff_leaves_both_runs_whole_when_their_ends_touch_side_to_side() {
    // The second wall's inner face is at x = 4000, where the first
    // wall stops. There is a common face but no overlap to apportion.
    let s = session(
        r#"wall {"points":[[0,0],[4000,0]],"location":"exterior-finish","height":3000,"takeoff_order":[1,1]}
           wall {"points":[[4200,0],[4200,-1000]],"location":"exterior-finish","height":3000,"takeoff_order":[1,2]}"#,
    );
    for (id, area) in [(100002, 12.), (100003, 3.)] {
        let q = s.model.quantities(id).unwrap();
        assert_eq!(q.areas.net, area * 1e6);
        assert_eq!(q.volume, area * 2e8);
    }
}

#[test]
fn ordered_corner_takeoff_does_not_extend_a_short_return_past_a_flush_joint() {
    // The short return occupies x < 0. Its continuation and the
    // transverse wall fill x >= 0 and stop at the same end plane.
    let mut s = session(
        r#"type {"category":"wall","name":"Pier","thickness":1000}
           type {"category":"wall","name":"Return","thickness":800}
           wall {"points":[[0,0],[-400,0]],"location":"exterior-finish","type":"Pier","height":3000,"takeoff_order":[1,1]}
           wall {"points":[[400,200],[0,200]],"location":"exterior-finish","type":"Return","height":3000,"takeoff_order":[1,2]}
           wall {"points":[[0,-3000],[0,200]],"location":"exterior-finish","height":3000,"takeoff_order":[1,3]}"#,
    );
    let whole = |s: &Session| {
        let q = s.model.quantities(100002).unwrap();
        assert_eq!(q.areas.net, 1_200_000.);
        assert_eq!(q.volume, 1_200_000_000.);
    };
    let before = outline(&s.model, 100002);
    whole(&s);
    s.script(r#"modify {"id":100002,"takeoff_order":null}"#).unwrap();
    assert_eq!(outline(&s.model, 100002), before);
    s.script("undo").unwrap();
    whole(&s);
}

#[test]
fn a_taller_wall_closes_the_corner_square_over_the_lower_one_it_mitres_with() {
    // An L: the east wall 3000 high, the north one 6000. Below 3000 they mitre; above, the north wall's end is square,
    // flush with the east wall's outer face, with no 45° face over the lower wall's top.
    let s = session(
        r#"wall {"points": [[4000, 0], [0, 0]], "height": 3000}
               wall {"points": [[0, 0], [0, 4000]], "height": 6000}"#,
    );
    let tall = 100003;
    let below = cap_at(&s.model, tall, false, 1500.0);
    assert_eq!(below, cap(&s.model, tall, false), "mitred where both stand");
    assert_eq!(below.len(), 3, "{below:?}");
    let above = cap_at(&s.model, tall, false, 4500.0);
    assert_eq!(above.len(), 2, "square: {above:?}");
    // Square across the wall at the lower wall's outer face, 100 mm south of the corner.
    assert!(above.iter().all(|p| (p.1 + 100.0).abs() < 1e-6), "{above:?}");
    assert!(above.iter().any(|p| near(*p, P2(-100.0, -100.0))) && above.iter().any(|p| near(*p, P2(100.0, -100.0))), "{above:?}");
    // The lower wall never changes.
    assert_eq!(cap_at(&s.model, 100002, true, 1500.0), cap(&s.model, 100002, true));
    // Its solid: prisms below 3000 end in the mitre, those above square; together, the whole wall.
    let prisms = prisms(&s.model, tall, false);
    assert_eq!(prisms.len(), 2, "{prisms:?}");
    let high = prisms.iter().find(|p| p.bottom.at(P2(0.0, 0.0)) > 2999.0).unwrap_or_else(|| panic!("{prisms:?}"));
    assert!(high.ring.iter().all(|p| p.1 > -100.0 - 1e-6), "{:?}", high.ring);
    assert!(!high.ring.iter().any(|p| near(*p, P2(0.0, 0.0))), "no mitre's node up there: {:?}", high.ring);
    let low = prisms.iter().find(|p| p.top.at(P2(0.0, 0.0)) < 3001.0).unwrap_or_else(|| panic!("{prisms:?}"));
    assert!(low.ring.iter().any(|p| near(*p, P2(0.0, 0.0))), "{:?}", low.ring);
    // A plan cutting above the lower wall sees the square end.
    assert_eq!(outline_at(&s.model, tall, 4500.0).len(), 4);
}

#[test]
fn an_upright_wall_meets_a_slanted_one_where_it_has_leant_to_with_no_spike_to_its_foot() {
    // A slanted wall east along y = 0 leaning 15° north, and an upright one north from its start. At 1200 mm the slanted wall
    // has leant 322 mm north: the upright wall's end meets it there, and nothing of it reaches back to the corner at its foot.
    let s = session(
        r#"wall {"points": [[4000, 0], [0, 0]], "height": 3000, "slant": -15}
               wall {"points": [[0, 0], [0, 4000]], "height": 3000}"#,
    );
    let lean = 1200.0 * 15f64.to_radians().tan();
    let half = 100.0 / 15f64.to_radians().cos();
    for id in [100002, 100003] {
        let o = outline_at(&s.model, id, 1200.0);
        let low = o.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        assert!(low > lean - half - 1e-6, "{id}: {o:?}");
    }
}

#[test]
fn sharp_corners_square_off_rather_than_spike() {
    let s = corner(20.0);
    let o = outline(&s.model, 100003);
    // Outside the corner the faces would cross 5.7 thicknesses back: the end goes square there.
    assert!(o.iter().all(|p| p.length() < 700.0 || p.length() > 3000.0), "{o:?}");
    assert!(o.iter().any(|p| near(*p, P2(-20f64.to_radians().sin(), 20f64.to_radians().cos()) * 100.0)), "{o:?}");
}

#[test]
fn walls_meeting_at_a_shallow_angle_square_off_rather_than_run_on_metres() {
    // 7.5° apart: their faces would cross 1.5 m along each wall, which is no corner but a wedge. A wall's end goes
    // square instead, no farther from the node than the thickest wall there is thick.
    let s = corner(7.5);
    for id in [100002, 100003] {
        let o = outline(&s.model, id);
        assert!(o.iter().all(|p| p.length() < 300.0 || p.length() > 3000.0), "{id}: {o:?}");
    }
}

#[test]
fn a_wall_ending_on_another_stops_at_its_face() {
    let s = session(
        r#"wall {"points": [[-2000, 0], [2000, 0]], "type": "Exterior - 300mm"}
               wall {"points": [[0, 0], [1000, 3000]], "type": "Interior - 100mm"}"#,
    );
    let t = outline(&s.model, 100003);
    assert!(t.iter().filter(|p| p.1 < 1000.0).all(|p| (p.1 - 150.0).abs() < 1e-6), "{t:?}");
    assert_eq!(cap(&s.model, 100003, false).len(), 2, "the through wall fills the node");
    // The through wall goes on, square at its ends.
    assert_eq!(outline(&s.model, 100002).len(), 4);
}

#[test]
fn three_walls_meeting_share_the_node() {
    let s = session(
        r#"wall {"points": [[0, 0], [3000, 0]]}
               wall {"points": [[0, 0], [-1500, 2598.0762]]}
               wall {"points": [[0, 0], [-1500, -2598.0762]]}"#,
    );
    let total: f64 = [100_002, 100_003, 100_004].iter().map(|id| geom::area(&outline(&s.model, *id)).abs()).sum();
    // Three 3 m arms 200 mm thick, less the triangle they'd all three cover where they meet.
    let hub = 3f64.sqrt() / 4.0 * 200.0 * 200.0;
    assert!((total - (3.0 * 600_000.0 - hub)).abs() < 1.0, "{total}");
    for id in [100_002, 100_003, 100_004] {
        assert!(cap(&s.model, id, false).iter().any(|p| near(*p, P2(0.0, 0.0))), "{id}");
    }
}

#[test]
fn curved_walls_outline_their_arc_and_join_at_their_ends() {
    let s = session(
        r#"wall {"points": [[0, 0], [4000, 0]], "arc": 180}
               wall {"points": [[4000, 0], [4000, 3000]]}"#,
    );
    // Half a ring 2 m out, 200 mm thick: its length on the centre line times its thickness.
    let o = outline(&s.model, 100002);
    let ring = PI * 2000.0 * 200.0;
    assert!((geom::area(&o).abs() - ring).abs() < 0.005 * ring, "{}", geom::area(&o));
    // At its east end it runs north, on into the straight wall: their ends meet square.
    let end = cap(&s.model, 100002, true);
    assert!(end.iter().any(|p| near(*p, P2(3900.0, 0.0))) && end.iter().any(|p| near(*p, P2(4100.0, 0.0))), "{end:?}");
}

#[test]
fn faces_and_layers_lie_where_the_location_line_puts_them() {
    let s = session(
        r#"type {"category": "wall", "name": "C", "layers": [{"function": "finish", "thickness": 100}, {"function": "thermal", "thickness": 50}, {"function": "structure", "thickness": 140}, {"function": "finish", "thickness": 10}]}
               wall {"points": [[0, 0], [5000, 0]], "type": "C"}
               wall {"points": [[0, 2000], [5000, 2000]], "type": "C", "location": "core-centre"}"#,
    );
    let (a, b) = (s.model.wall(100002).unwrap(), s.model.wall(100003).unwrap());
    assert_eq!(boundaries(&s.model, a), [150.0, 50.0, 0.0, -140.0, -150.0]);
    assert_eq!(boundaries(&s.model, b), [220.0, 120.0, 70.0, -70.0, -80.0]);
    assert_eq!((faces(&s.model, b), centre(&s.model, b)), ((220.0, -80.0), 70.0));
    let lines = layer_lines(&s.model, 100003);
    assert_eq!(lines.len(), 5);
    assert!(near(lines[2][0], P2(0.0, 2070.0)) && near(lines[2][1], P2(5000.0, 2070.0)));
}

#[test]
fn wall_reference_offset_keeps_the_axis_and_joins_the_shifted_faces() {
    let s = session(r#"wall {"points":[[-4000,0],[0,0],[0,3000]],"location":"exterior-finish","reference_offset":60,"height":2500}"#);
    let a = s.model.wall(100002).unwrap();
    let b = s.model.wall(100003).unwrap();
    assert_eq!((a.end, b.start), (P2(0., 0.), P2(0., 0.)));
    assert_eq!(faces(&s.model, a), (60., -140.));
    assert_eq!(joined(&s.model, 100002, true).0, [100003]);
    for (id, end) in [(100002, true), (100003, false)] {
        let edge = cap(&s.model, id, end);
        for p in [P2(-60., 60.), P2(140., -140.)] {
            assert!(edge.iter().any(|q| near(p, *q)), "{edge:?}");
        }
    }
    // At the mitre both walls extend 40 mm on their physical centre lines.
    let volume: f64 = [100002, 100003].map(|id| s.model.volume(id).unwrap()).into_iter().sum();
    assert!((volume - 7080. * 200. * 2500.).abs() < 0.1);
    let mut m = (*s.model).clone();
    let layer = m.project_layer(100002);
    m.project_layers.catalogue.combinations.entry(7).or_default().set_intersection_group(layer, 0);
    let index = Index::new(&m);
    assert!(joined_at(&m, 100002, true, Some(&index)));
    assert!(!joined_at(&m, 100002, true, Some(&index.for_layers(7))));
}

#[test]
fn wall_reference_offset_moves_a_layered_host_and_its_window_as_one() {
    let mut s = session(
        r#"type {"category":"wall","name":"Panel","layers":[{"function":"finish","thickness":30},{"function":"structure","thickness":180},{"function":"finish","thickness":10}]}
wall {"type":"Panel","location":"exterior-core","points":[[0,0],[4300,0]],"height":2800}
window {"wall":100002,"offset":1750}"#,
    );
    let frame = |s: &Session| {
        let Some(Element::Window(o)) = s.model.elements.get(100003) else { panic!("missing window") };
        assert_eq!(o.host, s.model.guid(100002));
        s.model.opening_frame(o).unwrap().0
    };
    let net = s.model.volume(100002).unwrap();
    assert!(net < 4300. * 220. * 2800.);
    assert!(near(frame(&s), P2(1750., -80.)));
    s.script(r#"modify {"id":100002,"reference_offset":-45}"#).unwrap();
    let wall = s.model.wall(100002).unwrap();
    assert_eq!(wall.start, P2(0., 0.));
    assert_eq!(boundaries(&s.model, wall), [-15., -45., -225., -235.]);
    assert_eq!(core_faces(&s.model, wall), Some((-45., -225.)));
    assert!(near(frame(&s), P2(1750., -125.)));
    assert!((s.model.volume(100002).unwrap() - net).abs() < 0.1);
    s.script(r#"modify {"id":100002,"reference_offset":15,"keep":"body"}"#).unwrap();
    assert_eq!(s.model.wall(100002).unwrap().start, P2(0., -60.));
    assert!(near(frame(&s), P2(1750., -125.)));
    s.script("undo").unwrap();
    assert_eq!(s.model.wall(100002).unwrap().reference_offset, -45.);
    s.script("undo").unwrap();
    assert!(near(frame(&s), P2(1750., -80.)));
}

#[test]
fn wall_reference_offset_preserves_an_arcs_curvature_and_rejects_an_inverted_face() {
    let mut s = session(r#"wall {"points":[[0,0],[4000,0]],"arc":180,"reference_offset":250}"#);
    let wall = s.model.wall(100002).unwrap();
    assert_eq!(wall.axis().radius(), Some(2000.));
    let ring = PI * 1750. * 200.;
    assert!((geom::area(&outline(&s.model, 100002)).abs() - ring).abs() < 0.005 * ring);
    assert!(s.execute("modify", &serde_json::json!({"id":100002,"reference_offset":1901})).is_err());
    assert_eq!(s.model.wall(100002).unwrap().reference_offset, 250.);
}

#[test]
fn walls_put_on_other_location_lines_keep_their_corner() {
    // An L of 200 mm walls on their centre lines, mitred where they meet.
    let mut s = session(
        r#"wall {"points": [[-4000, 0], [0, 0]]}
               wall {"points": [[0, 0], [0, 4000]]}"#,
    );
    // The corner's two points, outside and in, on each wall's cap, and the cap no other point off the line between them.
    let corner = |s: &Session, id, at_end, outer: P2, inner: P2| {
        let c = cap(&s.model, id, at_end);
        assert!(c.iter().any(|p| near(*p, outer)) && c.iter().any(|p| near(*p, inner)), "{id}: {c:?}");
        let u = (inner - outer).unit();
        assert!(c.iter().all(|p| (*p - outer).cross(u).abs() < 1e-6), "{id}: a mitre, straight: {c:?}");
    };
    corner(&s, 100002, true, P2(-100.0, 100.0), P2(100.0, -100.0));
    // The first put on its exterior face: its line stays where it is, the wall moves across it, its exterior face now on it
    // (from 0 to -200), and the corner is mitred still.
    s.execute("modify", &serde_json::json!({"id": 100002, "location": "exterior-finish"})).unwrap();
    assert!(near(s.model.wall(100002).unwrap().end, P2(0.0, 0.0)), "its line stays");
    assert_eq!(faces(&s.model, s.model.wall(100002).unwrap()), (0.0, -200.0));
    corner(&s, 100002, true, P2(-100.0, 0.0), P2(100.0, -200.0));
    corner(&s, 100003, false, P2(-100.0, 0.0), P2(100.0, -200.0));
    // Kept where it is instead (`keep: body`), back on its centre: its line moves across it, off the other's end, and the
    // lines across their ends still cross where the two lines met.
    s.execute("modify", &serde_json::json!({"id": 100002, "location": "centre", "keep": "body"})).unwrap();
    assert!(near(s.model.wall(100002).unwrap().end, P2(0.0, -100.0)), "its line moved");
    corner(&s, 100002, true, P2(-100.0, 0.0), P2(100.0, -200.0));
    s.execute("modify", &serde_json::json!({"id": 100003, "location": "interior-finish", "keep": "body"})).unwrap();
    assert!(near(s.model.wall(100003).unwrap().start, P2(100.0, 0.0)), "its line moved");
    corner(&s, 100002, true, P2(-100.0, 0.0), P2(100.0, -200.0));
    corner(&s, 100003, false, P2(-100.0, 0.0), P2(100.0, -200.0));
    assert_eq!(joined(&s.model, 100003, false).0, [100002]);
    // Moving one stretches the other, as it did when their lines met.
    s.execute("move", &serde_json::json!({"ids": [100002], "by": [0, -500]})).unwrap();
    assert!(near(s.model.wall(100003).unwrap().start, P2(100.0, -500.0)), "{:?}", s.model.wall(100003).unwrap().start);
    corner(&s, 100003, false, P2(-100.0, -500.0), P2(100.0, -700.0));
    corner(&s, 100002, true, P2(-100.0, -500.0), P2(100.0, -700.0));
}

#[test]
fn a_walls_core_faces_lie_where_its_layers_put_them() {
    let s = session(
        r#"type {"category": "wall", "name": "C60", "layers": [{"function": "finish", "thickness": 50}, {"function": "structure", "thickness": 100}, {"function": "finish", "thickness": 50}]}
               wall {"points": [[0, 0], [5000, 0]], "type": "C60"}
               wall {"points": [[0, 2000], [5000, 2000]], "type": "C60", "location": "exterior-finish"}
               wall {"points": [[0, 4000], [5000, 4000]], "type": "C60", "location": "interior-core"}
               wall {"points": [[0, 6000], [5000, 6000]], "type": "C60", "location": "exterior-core"}"#,
    );
    let m = &s.model;
    let ids: Vec<Id> = m.elements.keys().copied().filter(|id| m.wall(*id).is_some()).collect();
    let at = |id| {
        let w = m.wall(id).unwrap_or_else(|| panic!("no wall {id}"));
        (core_faces(m, w), face_offset(m, w, Face::Centre), faces(m, w))
    };
    assert_eq!(at(ids[0]), (Some((50.0, -50.0)), Some(0.0), (100.0, -100.0)));
    assert_eq!(at(ids[1]), (Some((-50.0, -150.0)), Some(-100.0), (0.0, -200.0)));
    assert_eq!(at(ids[2]), (Some((100.0, 0.0)), Some(50.0), (150.0, -50.0)));
    assert_eq!(at(ids[3]), (Some((0.0, -100.0)), Some(-50.0), (50.0, -150.0)));
}

#[test]
fn a_wall_without_a_core_falls_back_to_its_finish_face() {
    let s = session(r#"wall {"points": [[0, 0], [5000, 0]]}"#);
    let m = &s.model;
    let w = m.wall(100002).unwrap_or_else(|| panic!("no wall"));
    assert_eq!(core_faces(m, w), None);
    let line = face_line(m, 100002, Face::ExteriorCore, 0.0).unwrap_or_else(|| panic!("no line"));
    assert!(near(line.start(), P2(0.0, 100.0)) && near(line.end(), P2(5000.0, 100.0)), "{line:?}");
    assert!(face_line(m, 100002, Face::ExteriorFinish, 0.0).is_some(), "the finish is there");
}

#[test]
fn face_lines_of_walls_meeting_at_a_corner_cross_on_the_same_point() {
    let s = session(
        r#"type {"category": "wall", "name": "C60", "layers": [{"function": "finish", "thickness": 50}, {"function": "structure", "thickness": 100}, {"function": "finish", "thickness": 50}]}
               wall {"points": [[0, 0], [4000, 0]], "type": "C60"}
               wall {"points": [[0, 0], [0, -4000]], "type": "C60"}"#,
    );
    let m = &s.model;
    let ids: Vec<Id> = m.elements.keys().copied().filter(|id| m.wall(*id).is_some()).collect();
    let a = face_line(m, ids[0], Face::ExteriorCore, 0.0).unwrap_or_else(|| panic!("no line"));
    let b = face_line(m, ids[1], Face::ExteriorCore, 0.0).unwrap_or_else(|| panic!("no line"));
    // Each face line is cut at its wall's cap; their lines cross on the corner's bisector, 50 mm out from
    // each location line, where the floor outline miters them.
    let cross = geom::line_intersection(a.start(), a.end(), b.start(), b.end()).unwrap_or_else(|| panic!("parallel"));
    assert!(near(cross, P2(50.0, 50.0)), "{a:?} {b:?} {cross:?}");
}

#[test]
fn a_curved_walls_face_line_is_an_arc_at_the_faces_off_the_axis() {
    let s = session(r#"wall {"points": [[0, 0], [4000, 0]], "arc": 180}"#);
    let m = &s.model;
    let w = m.wall(100002).unwrap_or_else(|| panic!("no wall"));
    let axis = w.axis();
    let line = face_line(m, 100002, Face::InteriorFinish, 0.0).unwrap_or_else(|| panic!("no line"));
    assert!(near(line.start(), axis.at(0.0, -100.0)) && near(line.end(), axis.at(axis.length(), -100.0)), "{line:?}");
    let centre = axis.centre().unwrap_or_else(|| panic!("no centre"));
    assert!(line.points().iter().all(|p| (p.dist(centre) - 2100.0).abs() < 1.0), "its face runs 2100 mm from the centre");
}

#[test]
fn a_face_lines_offset_moves_it_away_from_the_wall() {
    let s = session(r#"wall {"points": [[0, 0], [5000, 0]]}"#);
    let m = &s.model;
    let at = |face, off: f64| {
        let line = face_line(m, 100002, face, off).unwrap_or_else(|| panic!("no line"));
        line.start()
    };
    assert!(near(at(Face::ExteriorFinish, 0.0), P2(0.0, 100.0)));
    assert!(near(at(Face::ExteriorFinish, 50.0), P2(0.0, 150.0)), "out from the exterior face");
    assert!(near(at(Face::ExteriorFinish, -50.0), P2(0.0, 50.0)), "in toward the wall");
    assert!(near(at(Face::InteriorFinish, 0.0), P2(0.0, -100.0)));
    assert!(near(at(Face::InteriorFinish, 50.0), P2(0.0, -150.0)), "out from the interior face");
}

#[test]
fn walls_split_into_prisms_around_their_openings_and_under_what_they_follow() {
    let tapered = session(
        r#"wall {"points":[[0,0],[0,4000]],"height":3000,"plan_profile":[[0,0],[1,0],[1,300],[0,200]]}
            window {"at":[0,2000],"sill":800}"#,
    );
    let model = &tapered.model;
    assert_eq!(geom::area(&outline(model, 100002)), 1_000_000.);
    let gross: f64 = prisms(model, 100002, false).iter().map(prism_volume).sum();
    let net: f64 = prisms(model, 100002, true).iter().map(prism_volume).sum();
    assert!((gross - 3e9).abs() < 0.01 && net > 0. && net < gross);
    let s = session(
        r#"wall {"points": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "closed": true}
               window {"at": [8000, 3000]}
               roof {"gable": true}"#,
    );
    // A sill exactly at the base leaves no sliver underneath.
    let flush = session(
        r#"wall {"points": [[0, 0], [8000, 0]]}
               window {"at": [4000, 0], "sill": 0}"#,
    );
    assert_eq!(prisms(&flush.model, 100002, true).len(), 3);
    // Unattached: below and above the window, and either side of it.
    assert_eq!(prisms(&s.model, 100003, true).len(), 4);
    assert_eq!(prisms(&s.model, 100003, false).len(), 1);
    let mut m = (*s.model).clone();
    let roof = m.guid(100007);
    if let Some(Element::Wall(w)) = m.elements.get_mut(100003) {
        w.attach_top = Some(roof);
    }
    // Attached under a gable: up to where the walls either side stop (3000), its ends mitred with theirs; over that, the
    // parts either side of the ridge, under the two slopes, square at their ends.
    let whole = prisms(&m, 100003, false);
    assert_eq!(whole.len(), 3);
    let tan = 30f64.to_radians().tan();
    let (low, high): (Vec<&Prism>, Vec<&Prism>) = whole.iter().partition(|p| p.top.g == P2(0.0, 0.0));
    assert_eq!((low.len(), high.len()), (1, 2));
    assert!((low[0].top.z - 3000.0).abs() < 1e-6);
    assert!(high.iter().all(|p| (p.top.at(P2(8000.0, 3000.0)) - (3000.0 + 3100.0 * tan)).abs() < 1e-6));
}

#[test]
fn an_openings_hole_is_its_type_in_its_hosts_frame() {
    // A wall 6000 long whose base is 500 above its level, a 900 x 2100 door, and a 1200 x 1500
    // window with its sill 900 up.
    let s = session(
        r#"wall {"points": [[0,0],[6000,0]], "base_offset": 500}
               door {"wall": 100002, "offset": 2000}
               window {"wall": 100002, "offset": 4500}"#,
    );
    let m = &s.model;
    let w = m.wall(100002).unwrap_or_else(|| panic!("no wall"));
    let at = |id: Id| {
        let e = m.elements.get(id).unwrap_or_else(|| panic!("no element {id}"));
        let (Element::Door(o) | Element::Window(o)) = e else { panic!("{id} isn't an opening") };
        hole(m, w, e, o).unwrap_or_else(|| panic!("no hole for {id}"))
    };
    assert_eq!(at(100003), Hole { s0: 1550.0, s1: 2450.0, bottom: 500.0, top: 2600.0 });
    assert_eq!(at(100004), Hole { s0: 3900.0, s1: 5100.0, bottom: 1400.0, top: 2900.0 });
}
