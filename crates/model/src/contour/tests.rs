use super::*;

/// A slab 6 by 4 m, its corners in turn from the origin.
fn slab() -> Contour {
    let ring = [P2(0., 0.), P2(6000., 0.), P2(6000., 4000.), P2(0., 4000.)];
    Contour { kind: Kind::Sketch, lines: sketch::lines_of(&ring, &[]), rim: Vec::new(), joined: Vec::new(), body: None }
}

fn edit(part: Part, action: Action, to: P2) -> Edit {
    Edit { part, action, to, value: None, all: false }
}

/// The area its lines enclose, and that they enclose one at all.
fn area(e: &Edited) -> f64 {
    sketch::solve_one(&e.lines).unwrap_or_else(|p| panic!("{p:?}: {:?}", e.lines)).area()
}

#[test]
fn a_corner_is_rounded_and_cut_through_the_pointer_and_no_bigger_than_its_edges() {
    let s = slab();
    let corner = Part::Node(P2(6000., 4000.));
    let mut by = edit(corner, Action::Fillet, P2(5500., 3500.));
    by.value = Some(1000.);
    let round = s.edited(&by).unwrap();
    assert_eq!(round.lines.len(), 5);
    assert!((area(&round) - (24e6 - 1e6 * (1. - std::f64::consts::PI / 4.))).abs() < 2e3, "{}", area(&round));
    // Through the pointer: the arc of radius 1000 passes 414.2 mm from the corner, 292.9 mm in along each edge.
    let far = 1000. * (1. - 0.5f64.sqrt());
    let through = s.edited(&edit(corner, Action::Fillet, P2(6000. - far, 4000. - far))).unwrap();
    assert!((through.value - 1000.).abs() < 1e-6, "{}", through.value);
    let cut = s.edited(&edit(corner, Action::Chamfer, P2(5200., 4000.))).unwrap();
    assert!((cut.value - 800.).abs() < 1e-6);
    assert!((area(&cut) - (24e6 - 0.32e6)).abs() < 1.);
    // The pointer out of the outline's reach: as big as the shorter edge, which is gone.
    let most = s.edited(&edit(corner, Action::Fillet, P2(-90000., -90000.))).unwrap();
    assert!((most.value - 4000.).abs() < 1e-6 && most.lines.len() == 4, "{} {}", most.value, most.lines.len());
    by.value = Some(4001.);
    assert!(s.edited(&by).unwrap_err().contains("4000"));
}

#[test]
fn every_corner_is_rounded_at_once_by_what_all_have_room_for() {
    let s = slab();
    let mut e = edit(Part::Node(P2(0., 0.)), Action::Fillet, P2(300., 300.));
    (e.all, e.value) = (true, Some(500.));
    let all = s.edited(&e).unwrap();
    assert_eq!(all.lines.len(), 8);
    assert!((area(&all) - (24e6 - 4. * 0.25e6 * (1. - std::f64::consts::PI / 4.))).abs() < 5e3);
    // Two of them share an edge of 4 m.
    e.value = Some(2000.);
    assert_eq!(s.edited(&e).unwrap().lines.len(), 6);
    e.value = Some(2100.);
    assert!(s.edited(&e).is_err());
}

#[test]
fn an_edge_moves_beside_itself_and_the_ones_it_meets_follow() {
    let s = slab();
    let edge = Part::Edge(P2(6000., 1000.));
    let out = s.edited(&edit(edge, Action::OffsetEdge, P2(6500., 1200.))).unwrap();
    assert_eq!((out.value, out.lines.len()), (500., 4));
    assert!((area(&out) - 26e6).abs() < 1.);
    let mut typed = edit(edge, Action::OffsetEdge, P2(5990., 0.));
    typed.value = Some(1000.);
    assert!((area(&s.edited(&typed).unwrap()) - 20e6).abs() < 1., "by the number, on the pointer's side");
    assert!(s.edited(&edit(edge, Action::OffsetEdge, P2(-10., 0.))).is_err(), "past the other side");
    // Beside an arc, the edge still meets it.
    let round = s.edited(&edit(Part::Node(P2(6000., 4000.)), Action::Fillet, P2(5700., 3700.))).unwrap();
    let round = Contour { lines: round.lines, ..slab() };
    let moved = round.edited(&edit(Part::Edge(P2(6000., 1000.)), Action::OffsetEdge, P2(5950., 0.))).unwrap();
    assert!(area(&moved) < 24e6 - 0.15e6);
}

#[test]
fn every_edge_moves_out_or_in_as_far() {
    let s = slab();
    let out = s.edited(&edit(Part::Edge(P2(3000., 0.)), Action::OffsetAll, P2(3000., -500.))).unwrap();
    assert!((area(&out) - 35e6).abs() < 1.);
    let inside = s.edited(&edit(Part::Edge(P2(3000., 0.)), Action::OffsetAll, P2(3000., 500.))).unwrap();
    assert!((area(&inside) - 15e6).abs() < 1.);
    assert!(s.edited(&edit(Part::Edge(P2(3000., 0.)), Action::OffsetAll, P2(3000., 2100.))).is_err(), "nothing would be left");
    // Round corners stay round about the same centres.
    let mut e = edit(Part::Node(P2(0., 0.)), Action::Fillet, P2(300., 300.));
    (e.all, e.value) = (true, Some(500.));
    let round = Contour { lines: s.edited(&e).unwrap().lines, ..slab() };
    let wide = round.edited(&edit(Part::Edge(P2(3000., 0.)), Action::OffsetAll, P2(3000., -500.))).unwrap();
    let corners = 1e6 * (4. - std::f64::consts::PI);
    assert!((area(&wide) - (35e6 - corners)).abs() < 2e4, "{}", area(&wide));
}

#[test]
fn an_edge_takes_a_node_bends_and_straightens() {
    let s = slab();
    let edge = Part::Edge(P2(3000., 4000.));
    let node = s.edited(&edit(edge, Action::AddNode, P2(3000., 5000.))).unwrap();
    assert_eq!(node.lines.len(), 5);
    assert!((area(&node) - 27e6).abs() < 1.);
    let bent = s.edited(&edit(edge, Action::CurveEdge, P2(3000., 7000.))).unwrap();
    assert!((area(&bent) - (24e6 + std::f64::consts::PI * 4.5e6)).abs() < 3e4, "half a circle: {}", area(&bent));
    let bent = Contour { lines: bent.lines, ..slab() };
    let top = Part::Edge(P2(3000., 7000.));
    assert!(bent.actions(top).contains(&Action::StraightenEdge));
    assert!((area(&bent.edited(&edit(top, Action::StraightenEdge, P2(0., 0.))).unwrap()) - 24e6).abs() < 1.);
    // By a radius, on the pointer's side.
    let mut typed = edit(edge, Action::CurveEdge, P2(3000., 3900.));
    typed.value = Some(5000.);
    let inward = s.edited(&typed).unwrap();
    assert!(area(&inward) < 24e6 - 3e6 && (inward.value - 5000.).abs() < 1e-6);
    typed.value = Some(2999.);
    assert!(s.edited(&typed).is_err(), "a circle through both ends is wider");
}

#[test]
fn a_node_goes_with_its_corner_and_a_triangle_keeps_its_three() {
    let s = slab();
    let gone = s.edited(&edit(Part::Node(P2(6000., 4000.)), Action::RemoveNode, P2(0., 0.))).unwrap();
    assert_eq!(gone.lines.len(), 3);
    assert!((area(&gone) - 12e6).abs() < 1.);
    let three = Contour { lines: gone.lines, ..slab() };
    assert!(!three.actions(Part::Node(P2(0., 0.))).contains(&Action::RemoveNode));
    assert!(three.edited(&edit(Part::Node(P2(0., 0.)), Action::RemoveNode, P2(0., 0.))).is_err());
}

#[test]
fn an_open_polyline_is_edited_by_its_segments_and_stays_one_line() {
    let c = Curve::Poly { points: vec![P2(0., 0.), P2(1000., 0.), P2(1000., 1000.)], arcs: Vec::new(), closed: false };
    let line = Contour { kind: Kind::Line, lines: vec![c.into()], rim: Vec::new(), joined: Vec::new(), body: None };
    let round = line.edited(&edit(Part::Node(P2(1000., 0.)), Action::Fillet, P2(800., 200.))).unwrap();
    let Some(Curve::Poly { points, arcs, closed: false }) = Contour::joined(&round.lines) else { panic!("{round:?}") };
    assert_eq!((points.len(), arcs.iter().filter(|a| **a != 0.).count()), (4, 1));
    let moved = line.edited(&edit(Part::Edge(P2(500., 0.)), Action::OffsetEdge, P2(500., -200.))).unwrap();
    assert_eq!(Contour::joined(&moved.lines).unwrap().vertices(), [P2(0., -200.), P2(1000., -200.), P2(1000., 1000.)]);
    let all = line.edited(&edit(Part::Edge(P2(500., 0.)), Action::OffsetAll, P2(500., -200.))).unwrap();
    assert_eq!(Contour::joined(&all.lines).unwrap().vertices(), [P2(0., -200.), P2(1200., -200.), P2(1200., 1000.)]);
}

#[test]
fn hostile_numbers_are_refused_and_nothing_panics() {
    let s = slab();
    let odd = [f64::NAN, f64::INFINITY, -1.0, 0.0, 1e300, 1e-300, 3000.0];
    for (_, action) in Action::ALL {
        for x in odd {
            for y in odd {
                for part in [Part::Node(P2(x, y)), Part::Edge(P2(x, y)), Part::Node(P2(0., 0.)), Part::Edge(P2(3000., 0.))] {
                    for value in [None, Some(x), Some(y)] {
                        for all in [false, true] {
                            if let Ok(e) = s.edited(&Edit { part, action, to: P2(y, x), value, all }) {
                                assert!(e.lines.iter().all(|l| l.curve.in_range()));
                            }
                        }
                    }
                }
            }
        }
    }
}
