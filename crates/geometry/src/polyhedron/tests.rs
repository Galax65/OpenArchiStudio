use super::*;
use crate::csg::Operation;

fn cube(side: f64) -> Polyhedron {
    Polyhedron::block([0.; 3], [side; 3]).unwrap()
}

/// The face that looks `way`.
fn facing(b: &Polyhedron, way: P3) -> usize {
    (0..b.faces.len()).max_by(|&i, &j| dot(b.normal(i), way).total_cmp(&dot(b.normal(j), way))).unwrap()
}

/// The point at `p`.
fn at(b: &Polyhedron, p: P3) -> u32 {
    (0..b.points.len()).find(|&i| length(sub(b.points[i], p)) < 0.1).unwrap_or_else(|| panic!("no point at {p:?} in {:?}", b.points)) as u32
}

#[track_caller]
fn is(b: &Polyhedron, faces: usize, points: usize, volume: f64) {
    b.check().unwrap();
    assert!(b.closed(), "it isn't closed: {b:#?}");
    assert!((b.volume() - volume).abs() < volume * 1e-6, "volume {} for {volume}", b.volume());
    assert_eq!((b.faces.len(), b.points.len()), (faces, points), "{b:?}");
}

#[test]
fn a_box_is_six_faces_and_a_polygon_a_skin() {
    is(&cube(1000.), 6, 8, 1e9);
    assert_eq!(cube(1000.).area(), 6e6);
    let ring = [P2(0., 0.), P2(0., 500.), P2(900., 500.), P2(900., 0.)];
    let skin = Polyhedron::polygon(&ring, &[], 200.);
    skin.check().unwrap();
    assert!(!skin.closed());
    assert_eq!((skin.volume(), skin.area()), (0., 450_000.));
    assert!(skin.normal(0)[2] > 0.999_999);
    // Raised, or pushed down, it is a solid.
    for by in [300., -300.] {
        let mut b = skin.clone();
        b.push(0, by).unwrap();
        is(&b, 6, 8, 450_000. * 300.);
        let [lo, hi] = b.bounds().unwrap();
        assert_eq!((lo[2], hi[2]), (f64::min(200., 200. + by), f64::max(200., 200. + by)));
    }
}

#[test]
fn a_prism_keeps_its_hole() {
    let ring = [P2(0., 0.), P2(1000., 0.), P2(1000., 1000.), P2(0., 1000.)];
    let hole = vec![P2(200., 200.), P2(500., 200.), P2(500., 600.), P2(200., 600.)];
    let b = Polyhedron::prism(&ring, &[hole], 0., 100.).unwrap();
    is(&b, 10, 16, (1e6 - 300. * 400.) * 100.);
    assert_eq!(b.faces.iter().filter(|f| f.holes.len() == 1).count(), 2);
}

#[test]
fn a_face_pushed_takes_the_faces_square_to_it_along() {
    let mut b = cube(1000.);
    b.push(facing(&b, [0., 0., 1.]), 500.).unwrap();
    is(&b, 6, 8, 1.5e9);
    b.push(facing(&b, [1., 0., 0.]), -400.).unwrap();
    is(&b, 6, 8, 0.9e9);
    // Down to nothing isn't a body.
    assert!(b.clone().push(facing(&b, [0., 1., 0.]), -1000.).is_err());
}

#[test]
fn part_of_a_face_pushed_makes_a_step_or_an_opening() {
    let mut b = cube(1000.);
    let top = facing(&b, [0., 0., 1.]);
    b.divide(top, &[[400., 0., 1000.], [400., 1000., 1000.]], false).unwrap();
    is(&b, 7, 10, 1e9);
    let step = (0..b.faces.len()).find(|&i| b.normal(i)[2] > 0.9 && (b.face_area(i) - 400_000.).abs() < 1.).unwrap();
    let mut up = b.clone();
    up.push(step, 200.).unwrap();
    is(&up, 8, 12, 1e9 + 0.4e6 * 200.);
    b.push(step, -300.).unwrap();
    is(&b, 8, 12, 1e9 - 0.4e6 * 300.);

    let mut b = cube(1000.);
    let ring = [[300., 300., 1000.], [600., 300., 1000.], [600., 700., 1000.], [300., 700., 1000.]];
    b.divide(facing(&b, [0., 0., 1.]), &ring, true).unwrap();
    assert_eq!((b.faces.len(), b.closed()), (7, true));
    let inner = (0..b.faces.len()).find(|&i| (b.face_area(i) - 120_000.).abs() < 1.).unwrap();
    let mut pit = b.clone();
    pit.push(inner, -250.).unwrap();
    is(&pit, 11, 16, 1e9 - 120_000. * 250.);
    // Through to the other side: an opening.
    b.push(inner, -1000.).unwrap();
    is(&b, 10, 16, 1e9 - 120_000. * 1000.);
}

#[test]
fn a_corner_moved_parts_the_faces_it_bends() {
    let mut b = cube(1000.);
    b.shift(&[at(&b, [1000.; 3])], [0., 0., 300.]).unwrap();
    // The top is two triangles; the sides it stands in stay flat.
    is(&b, 7, 8, 1e9 + 1e6 * 300. / 3. * 1.0);
    let mut b = cube(1000.);
    let edge = [at(&b, [1000., 0., 1000.]), at(&b, [1000.; 3])];
    b.shift(&edge, [500., 0., 0.]).unwrap();
    is(&b, 6, 8, 1.25e9);
}

#[test]
fn a_corner_goes_on_an_edge_and_away_again() {
    let mut b = cube(1000.);
    let (p, q) = (at(&b, [0.; 3]), at(&b, [1000., 0., 0.]));
    let new = b.insert(p, q, [400., -50., 0.]).unwrap();
    assert_eq!(b.point(new), [400., 0., 0.]);
    assert!(b.insert(p, q, [100., 0., 0.]).is_err(), "they aren't one edge any more");
    is(&b, 6, 9, 1e9);
    b.remove_point(new).unwrap();
    is(&b, 6, 8, 1e9);
    // A cube without a corner is closed over it.
    b.remove_point(at(&b, [1000.; 3])).unwrap();
    is(&b, 7, 7, 1e9 - 1e9 / 6.);
}

#[test]
fn a_chamfer_and_a_fillet_take_an_edge_off() {
    for edge in [[[1000., 0., 1000.], [1000., 1000., 1000.]], [[1000., 0., 0.], [1000., 0., 1000.]]] {
        let mut b = cube(1000.);
        let ends = edge.map(|p| at(&b, p));
        b.fillet(&[ends], 100., 1).unwrap();
        is(&b, 7, 10, 1e9 - 100. * 100. / 2. * 1000.);
        let mut b = cube(1000.);
        b.fillet(&[ends], 100., 8).unwrap();
        is(&b, 14, 24, b.volume());
        let round = 1e9 - (1. - std::f64::consts::FRAC_PI_4) * 100. * 100. * 1000.;
        assert!((b.volume() - round).abs() < 1e5, "{} for {round}", b.volume());
        assert_eq!(b.edges.iter().filter(|e| e.kind == EdgeKind::Soft).count(), 9, "its panels shade into each other");
    }
}

#[test]
fn every_edge_of_a_box_is_rounded_at_once() {
    let mut b = cube(1000.);
    let all: Vec<[u32; 2]> = b.joins().into_keys().collect();
    b.fillet(&all, 100., 1).unwrap();
    b.check().unwrap();
    assert!(b.closed());
    assert_eq!(b.faces.len(), 18);
}

#[test]
fn an_edge_that_goes_in_is_filled() {
    let l = [P2(0., 0.), P2(1000., 0.), P2(1000., 400.), P2(400., 400.), P2(400., 1000.), P2(0., 1000.)];
    let mut b = Polyhedron::prism(&l, &[], 0., 500.).unwrap();
    let volume = b.volume();
    b.fillet(&[[at(&b, [400., 400., 0.]), at(&b, [400., 400., 500.])]], 100., 1).unwrap();
    is(&b, 9, 14, volume + 100. * 100. / 2. * 500.);
}

#[test]
fn solids_are_joined_cut_and_shared() {
    let (a, b) = (cube(1000.), Polyhedron::block([500., 500., 500.], [1500.; 3]).unwrap());
    is(&a.combined(&b, Operation::Union).unwrap(), 12, 20, 2e9 - 0.125e9);
    is(&a.combined(&b, Operation::Subtract).unwrap(), 9, 14, 1e9 - 0.125e9);
    is(&a.combined(&b, Operation::Intersect).unwrap(), 6, 8, 0.125e9);
    // Side by side they are one box.
    let beside = Polyhedron::block([1000., 0., 0.], [1700., 1000., 1000.]).unwrap();
    is(&a.combined(&beside, Operation::Union).unwrap(), 6, 8, 1.7e9);
    assert!(a.combined(&Polyhedron::block([-1.; 3], [2000.; 3]).unwrap(), Operation::Subtract).is_err());
}

#[test]
fn a_profile_turns_into_a_body() {
    let profile = [P2(0., 0.), P2(300., 0.), P2(300., 800.), P2(0., 800.)];
    let b = Polyhedron::revolved(&profile, false, 360., 36).unwrap();
    is(&b, 38, 72, b.volume());
    let disc = 18. * (10f64).to_radians().sin() * 300. * 300.;
    assert!((b.volume() - disc * 800.).abs() < 1., "{}", b.volume());
    let half = Polyhedron::revolved(&profile, false, 180., 36).unwrap();
    assert!(half.closed());
    assert!((half.volume() - disc * 400.).abs() < 1., "{}", half.volume());
    // A ring off the axis is a hoop, whole or part.
    let ring = [P2(300., 0.), P2(400., 0.), P2(400., 100.), P2(300., 100.)];
    for turn in [360., -90.] {
        let hoop = Polyhedron::revolved(&ring, true, turn, 24).unwrap();
        assert!(hoop.closed() && hoop.volume() > 0., "{turn}");
    }
    assert!(!Polyhedron::revolved(&[P2(300., 0.), P2(300., 800.)], false, 360., 24).unwrap().closed());
}

#[test]
fn a_face_is_swept_offset_and_bulged() {
    let mut b = Polyhedron::polygon(&[P2(0., 0.), P2(100., 0.), P2(100., 100.), P2(0., 100.)], &[], 0.);
    b.sweep(0, &[[50., 50., 0.], [50., 50., 1000.], [1050., 50., 1000.]]).unwrap();
    is(&b, 10, 12, 100. * 100. * 2000.);

    let mut b = cube(1000.);
    b.offset(facing(&b, [0., 0., 1.]), -200.).unwrap();
    is(&b, 6, 8, 1000. / 3. * (1e6 + 360_000. + 600_000.));

    let mut b = cube(1000.);
    b.bulge(facing(&b, [0., 0., 1.]), 300., 6).unwrap();
    b.check().unwrap();
    assert!(b.closed() && b.volume() > 1e9 + 1e6 * 300. * 0.6, "{}", b.volume());
}

#[test]
fn an_edge_bends_into_an_arc() {
    let mut b = cube(1000.);
    let ends = [at(&b, [1000., 0., 1000.]), at(&b, [1000.; 3])];
    b.curve(ends[0], ends[1], [1200., 500., 1000.], 8).unwrap();
    b.check().unwrap();
    assert!(b.closed());
    // Two halves of what the arc cuts off, each a cone to its corner below, and what lies between them.
    assert!((b.volume() - 1e9 - 78.4e6).abs() < 4e6, "{}", b.volume());
    assert_eq!(b.edges.len(), 8, "its panels shade into each other");
    assert!(b.points.iter().any(|p| length(sub(*p, [1200., 500., 1000.])) < 0.01));
}

#[test]
fn a_broken_box_is_made_a_solid() {
    let mut b = cube(1000.);
    b.remove_faces(&[facing(&b, [0., 0., 1.])]).unwrap();
    assert!(!b.closed());
    b.faces[1].ring.reverse();
    // Its corners said over again for one face, as a mesh does.
    let f = b.faces[2].ring.clone();
    let first = b.points.len() as u32;
    b.points.extend(f.iter().map(|p| b.points[*p as usize]).collect::<Vec<_>>());
    b.faces[2].ring = (first..first + 4).collect();
    let (turned, added) = b.solidify().unwrap();
    assert_eq!((turned, added), (1, 1));
    is(&b, 6, 8, 1e9);
}

#[test]
fn triangles_come_back_as_the_faces_they_were() {
    let hole = vec![P2(200., 200.), P2(500., 200.), P2(500., 600.), P2(200., 600.)];
    let ring = [P2(0., 0.), P2(1000., 0.), P2(1000., 1000.), P2(0., 1000.)];
    let b = Polyhedron::prism(&ring, &[hole], 0., 100.).unwrap().moved(|p| add(p, [4e6, -3e6, 1e4]), false);
    let tris: Vec<_> = b.triangles().into_iter().map(|t| t.0).collect();
    is(&Polyhedron::of_triangles(&tris, &vec![0; tris.len()], &[None]).unwrap(), 10, 16, b.volume());
}

#[test]
fn a_ray_finds_the_face_it_meets() {
    let b = cube(1000.);
    let (face, p) = b.hit([500., 400., 5000.], [0., 0., -1.]).unwrap();
    assert!(b.normal(face)[2] > 0.999_999);
    assert_eq!(p, [500., 400., 1000.]);
    assert!(b.hit([5000., 400., 5000.], [0., 0., -1.]).is_none());
}

#[test]
fn a_plan_shows_the_edges_seen_from_above() {
    let long = |lines: Vec<(P2, P2)>| lines.iter().map(|(a, b)| a.dist(*b)).sum::<f64>();
    let b = cube(1000.);
    assert_eq!(long(b.seen(0., 1200.)), 4000.);
    // A step: the edge of its upper part is drawn, and what it hides isn't.
    let step = b.combined(&Polyhedron::block([-200., -200., 0.], [400., 1200., 500.]).unwrap(), Operation::Union).unwrap();
    assert!((long(step.seen(0., 1200.)) - 7000.).abs() < 0.1, "{}", long(step.seen(0., 1200.)));
    // Cut under its top, what is over the cut hides nothing and isn't drawn.
    let cut = step.seen(0., 700.);
    assert!(cut.iter().all(|(a, b)| a.is_finite() && b.is_finite()));
    assert_eq!(b.sliced(500.).iter().map(|(a, b)| a.dist(*b)).sum::<f64>(), 4000.);
    // A soft edge isn't drawn.
    let mut soft = b.clone();
    soft.show(None, EdgeKind::Soft).unwrap();
    // But where it is its outline.
    assert_eq!(long(soft.seen(0., 1200.)), 4000.);
    let mut step = Polyhedron::prism(&[P2(0., 0.), P2(1000., 0.), P2(1000., 1000.), P2(0., 1000.)], &[], 0., 500.).unwrap();
    step.divide(
        step.faces.iter().position(|f| step.point(f.ring[0])[2] > 1. && f.ring.iter().all(|p| step.point(*p)[2] > 1.)).unwrap(),
        &[[500., 0., 500.], [500., 1000., 500.]],
        false,
    )
    .unwrap();
    assert_eq!(long(step.seen(0., 1200.)), 5000.);
    step.show(None, EdgeKind::Hidden).unwrap();
    assert_eq!(long(step.seen(0., 1200.)), 4000.);
}

#[test]
fn soft_edges_join_faces_into_one_surface() {
    use super::Surface;
    let b = cube(1000.);
    assert!(b.surfaces().iter().all(|s| *s == Surface::Flat(0)));
    // Round its upright edges, each turn is one surface, and the flat sides are others.
    let upright: Vec<[u32; 2]> = b.joins().into_keys().filter(|[p, q]| (b.point(*p)[2] - b.point(*q)[2]).abs() > 1.).collect();
    let mut round = b.clone();
    round.fillet(&upright, 100., 6).unwrap();
    let said = round.surfaces();
    assert!(said.iter().any(|s| matches!(s, Surface::Curved(_))), "{said:?}");
    // Two faces in one plane with a hard edge between them are two.
    let mut parted = b.clone();
    let top = (0..6).find(|i| parted.normal(*i)[2] > 0.5).unwrap();
    parted.divide(top, &[[500., 0., 1000.], [500., 1000., 1000.]], false).unwrap();
    let said = parted.surfaces();
    let tops: Vec<Surface> = (0..said.len()).filter(|i| parted.normal(*i)[2] > 0.5).map(|i| said[i]).collect();
    assert_eq!(tops.len(), 2);
    assert_ne!(tops[0], tops[1]);
}

#[test]
fn separate_bodies_are_told_apart() {
    let mut both = cube(1000.);
    let far = Polyhedron::polygon(&[P2(3000., 0.), P2(4000., 0.), P2(4000., 500.)], &[], 0.);
    let first = both.points.len() as u32;
    both.points.extend(&far.points);
    both.faces.push(Face::of(far.faces[0].ring.iter().map(|p| p + first).collect()));
    let parts = both.bodies();
    assert_eq!(parts.iter().map(|(b, closed)| (b.faces.len(), *closed)).collect::<Vec<_>>(), [(6, true), (1, false)]);
}

#[test]
fn what_is_no_body_is_refused() {
    let good = cube(1000.);
    let bad = |f: &dyn Fn(&mut Polyhedron)| {
        let mut b = good.clone();
        f(&mut b);
        b.check().unwrap_err()
    };
    assert!(bad(&|b| b.faces.clear()).contains("no faces"));
    assert!(bad(&|b| b.points[0][1] = f64::NAN).contains("within"));
    assert!(bad(&|b| b.faces[0].ring[0] = 99).contains("point 99"));
    assert!(bad(&|b| b.faces[0].ring.truncate(2)).contains("fewer than 3"));
    assert!(bad(&|b| b.edges.push(Edge { ends: [3, 1], kind: EdgeKind::Soft })).contains("edge"));
    let mut b = good.clone();
    assert!(b.push(77, 100.).is_err() && b.shift(&[88], [1., 0., 0.]).is_err() && b.fillet(&[[0, 77]], 10., 1).is_err());
}

#[test]
fn a_side_whose_top_and_foot_are_bent_together_is_a_round_wall() {
    let mut body = Polyhedron::block([0.; 3], [1000., 1000., 500.]).unwrap();
    let over: Vec<([u32; 2], P3)> = body
        .joins()
        .into_keys()
        .filter(|e| e.iter().all(|p| body.point(*p)[1] == 1000.) && body.point(e[0])[2] == body.point(e[1])[2])
        .map(|e| (e, [500., 1500., body.point(e[0])[2]]))
        .collect();
    assert_eq!(over.len(), 2);
    body.arch(&over, 64).unwrap();
    let whole = 500. * (1e6 + std::f64::consts::PI * 125_000.);
    assert!(body.closed() && (body.volume() / whole - 1.).abs() < 1e-3, "{} {whole}", body.volume());
    assert_eq!(body.faces.len(), 5 + 64, "a panel for each piece of the arc");
    assert_eq!(body.edges.len(), 63, "soft between them");
}
