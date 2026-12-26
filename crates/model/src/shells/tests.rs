use super::*;
use crate::view3d::cross;
use crate::view3d::unit;

type Mesh = Vec<[P3; 3]>;

fn line(points: &[[f64; 2]], arcs: &[f64]) -> Path {
    Path { points: points.iter().map(|p| P2(p[0], p[1])).collect(), arcs: arcs.to_vec() }
}

fn shell(profile: Path, sweep: Sweep) -> Shell {
    Shell { profile, sweep, edge_angle: 90., ..Shell::default() }
}

/// 1000 x 2000 flat, its body over it.
fn slab() -> Shell {
    shell(line(&[[0., 0.], [1000., 0.]], &[]), Sweep::Extruded { along: [0., 2000., 0.] })
}

/// A half barrel of a metre's radius, its body towards its middle.
fn barrel() -> Shell {
    shell(line(&[[1000., 0.], [-1000., 0.]], &[180.]), Sweep::Extruded { along: [0., 3000., 0.] })
}

fn square_at(at: [f64; 2], side: f64) -> Path {
    let [x, y] = at;
    line(&[[x, y], [x + side, y], [x + side, y + side], [x, y + side]], &[])
}

fn volume(mesh: &Mesh) -> f64 {
    mesh.iter().map(|[a, b, c]| dot(*a, cross(*b, *c)) / 6.).sum()
}

fn area(mesh: &Mesh) -> f64 {
    mesh.iter().map(|[a, b, c]| cross(sub(*b, *a), sub(*c, *a))).map(|n| dot(n, n).sqrt() / 2.).sum()
}

pub fn reach(mesh: &Mesh) -> [P3; 2] {
    mesh.iter().flatten().fold([[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]], |[lo, hi], p| {
        [std::array::from_fn(|i| lo[i].min(p[i])), std::array::from_fn(|i| hi[i].max(p[i]))]
    })
}

/// Its faces turned out and no gap between them: each line of a face is run as far one way as the other.
fn closed(mesh: &Mesh) {
    let way = |p: P3, q: P3| {
        let d = unit(sub(q, p));
        if d.iter().find(|v| v.abs() > 1e-6).is_some_and(|v| *v < 0.) { mul(d, -1.) } else { d }
    };
    // The lines that lie on one another together, whatever pieces they are in.
    let mut lines: BTreeMap<[i64; 6], Vec<(f64, f64)>> = BTreeMap::new();
    for t in mesh {
        for k in 0..3 {
            let (p, q) = (t[k], t[(k + 1) % 3]);
            let d = way(p, q);
            let foot = sub(p, mul(d, dot(p, d)));
            let key = |v: f64, by: f64| (v * by).round() as i64;
            let key = [key(d[0], 1e3), key(d[1], 1e3), key(d[2], 1e3), key(foot[0], 1.), key(foot[1], 1.), key(foot[2], 1.)];
            lines.entry(key).or_default().push((dot(p, d), dot(q, d)));
        }
    }
    let open: f64 = lines.values().map(|runs| runs.iter().map(|(a, b)| b - a).sum::<f64>().abs()).sum();
    let all: f64 = lines.values().flatten().map(|(a, b)| (b - a).abs()).sum();
    assert!(open < 1e-3 * all, "{open} mm of its {all} mm of edges are open");
    let out = mesh.iter().fold([0.; 3], |sum, [a, b, c]| add(sum, cross(sub(*b, *a), sub(*c, *a))));
    assert!(dot(out, out).sqrt() < 1e-6 * area(mesh), "its faces don't add up: {out:?}");
    assert!(volume(mesh) > 0.);
}

fn whole(s: &Shell, thickness: f64) -> Mesh {
    s.check("a shell", thickness).unwrap();
    let body = s.body(thickness, &[0., thickness]).unwrap();
    closed(&body.layers[0]);
    body.layers[0].clone()
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-6 * b.abs().max(1.), "{a} isn't {b}");
}

fn about(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() <= by * b.abs(), "{a} isn't within {by} of {b}");
}

#[test]
fn a_line_moved_along_makes_a_slab_on_the_left_of_it() {
    let mut s = slab();
    let mesh = whole(&s, 100.);
    near(volume(&mesh), 1000. * 2000. * 100.);
    assert_eq!(reach(&mesh), [[0., 0., 0.], [1000., 2000., 100.]]);
    s.flip = true;
    assert_eq!(reach(&whole(&s, 100.)), [[0., 0., -100.], [1000., 2000., 0.]]);
    // The other way along, the left of the profile stays its left.
    s = Shell { sweep: Sweep::Extruded { along: [0., -2000., 0.] }, ..slab() };
    assert_eq!(reach(&whole(&s, 100.)), [[0., -2000., 0.], [1000., 0., 100.]]);
    // Out of square: as thick as ever, square to its surface.
    s.sweep = Sweep::Extruded { along: [500., 2000., 700.] };
    near(volume(&whole(&s, 100.)), 100. * 1000. * 2000f64.hypot(700.));
}

#[test]
fn a_folded_profile_keeps_its_thickness_round_the_corner() {
    let mut s = shell(line(&[[0., 0.], [1000., 0.], [1000., 1000.]], &[]), Sweep::Extruded { along: [0., 2000., 0.] });
    near(volume(&whole(&s, 100.)), 2000. * (2. * 1000. * 100. - 100. * 100.));
    s.flip = true;
    near(volume(&whole(&s, 100.)), 2000. * (2. * 1000. * 100. + 100. * 100.));
    // A closed profile is a tube, without a seam.
    s = shell(line(&[[0., 0.], [1000., 0.], [1000., 1000.], [0., 1000.], [0., 0.]], &[]), s.sweep);
    let body = s.body(100., &[0., 100.]).unwrap();
    closed(&body.layers[0]);
    near(volume(&body.layers[0]), 2000. * (1000. * 1000. - 800. * 800.));
    // Two lines round each end, a line at each corner.
    assert_eq!(body.edges.len(), 12);
}

#[test]
fn an_arc_is_as_many_tangent_panels_as_it_is_told() {
    let mut s = barrel();
    s.segments = Some(36);
    let body = s.body(100., &[0., 100.]).unwrap();
    closed(&body.layers[0]);
    // Its panels touch the circle from outside: 17 whole ones and half a one at each end.
    let half = (5f64).to_radians().tan();
    near(area(&body.reference), 3000. * 36. * 1000. * half);
    near(volume(&body.layers[0]), 3000. * 36. * half * (1000f64.powi(2) - 900f64.powi(2)) / 2.);
    near(s.whole_area().unwrap(), 3000. * std::f64::consts::PI * 1000.);
    // A smooth surface has no lines but those round it.
    assert_eq!(body.edges.len(), 2 * 19 + 2);
}

#[test]
fn a_profile_turned_about_the_axis_makes_domes_and_cones() {
    let sphere = |r: f64| 4. / 3. * std::f64::consts::PI * r.powi(3);
    let mut dome = shell(line(&[[1000., 0.], [0., 1000.]], &[90.]), Sweep::Revolved { turn: 360. });
    about(volume(&whole(&dome, 100.)), (sphere(1000.) - sphere(900.)) / 2., 0.02);
    dome.sweep = Sweep::Revolved { turn: -90. };
    let quarter = whole(&dome, 100.);
    about(volume(&quarter), (sphere(1000.) - sphere(900.)) / 8., 0.02);
    let [lo, hi] = reach(&quarter);
    assert!(lo[0] > -1e-6 && hi[1] < 1e-6, "it turns clockwise: {lo:?} {hi:?}");
    // A cone, its body outside it.
    let cone = shell(line(&[[0., 1000.], [1000., 0.]], &[]), Sweep::Revolved { turn: 360. });
    let (out, up) = (100. / 2f64.sqrt(), 100. * 2f64.sqrt());
    let ring = [[0., 1000.], [1000., 0.], [1000. + out, out], [0., 1000. + up]];
    let turned = |[a, z]: [f64; 2], [b, w]: [f64; 2]| std::f64::consts::PI / 3. * (a * a + a * b + b * b) * (w - z);
    about(volume(&whole(&cone, 100.)), (0..4).map(|i| turned(ring[i], ring[(i + 1) % 4])).sum(), 0.01);
    // On the other side of the axis it is the same half a turn on.
    let other = shell(line(&[[-1000., 0.], [0., 1000.]], &[-90.]), Sweep::Revolved { turn: 360. });
    let flipped = Shell { flip: true, ..other };
    about(volume(&whole(&flipped, 100.)), (sphere(1000.) - sphere(900.)) / 2., 0.02);
    for bad in [line(&[[-10., 0.], [10., 100.]], &[]), line(&[[0., 0.], [0., 100.]], &[])] {
        assert!(shell(bad, Sweep::Revolved { turn: 360. }).check("a shell", 10.).unwrap_err().contains("axis"));
    }
}

#[test]
fn two_profiles_are_joined_by_straight_lines() {
    let upright = |y: f64| Sheet { at: [0., y, 0.], angle: 0., tilt: 90. };
    let flat = line(&[[0., 0.], [1000., 0.]], &[]);
    let mut s = shell(flat.clone(), Sweep::Ruled { second: line(&[[0., 0.], [500., 0.]], &[]), sheet: upright(2000.) });
    let mesh = whole(&s, 100.);
    near(volume(&mesh), 100. * 2000. * 750.);
    assert_eq!(reach(&mesh), [[0., 0., 0.], [1000., 2000., 100.]]);
    // To a line at another slope it twists.
    s.sweep = Sweep::Ruled { second: line(&[[0., 0.], [1000., 1000.]], &[]), sheet: upright(2000.) };
    let mesh = whole(&s, 100.);
    // The corners of its flat panels stand off as far as the panels round them turn.
    about(volume(&mesh), 100. * area(&s.body(100., &[0., 100.]).unwrap().reference), 0.01);
    // An arc and a line of three pieces: met by how far along each they are.
    s.profile = line(&[[1000., 0.], [-1000., 0.]], &[180.]);
    s.sweep = Sweep::Ruled { second: line(&[[1000., 0.], [500., 800.], [-500., 800.], [-1000., 0.]], &[]), sheet: upright(3000.) };
    whole(&s, 50.);
    s.sweep = Sweep::Ruled { second: square_at([0., 0.], 100.), sheet: upright(1.) };
    s.profile = line(&[[0., 0.], [100., 0.], [0., 100.], [0., 0.]], &[]);
    assert!(s.check("a shell", 1.).unwrap_err().contains("closed"));
}

#[test]
fn an_outline_keeps_what_lies_over_it_and_a_hole_goes_through() {
    let mut s = slab();
    s.outline = Some(Cut { sheet: Sheet::default(), path: line(&[[-100., -100.], [2100., -100.], [-100., 2100.]], &[]) });
    // The corner a slanting line cuts off the slab.
    near(volume(&whole(&s, 100.)), 100. * 1000. * 1500.);
    s.outline = None;
    s.holes = vec![Cut { sheet: Sheet::default(), path: square_at([200., 200.], 300.) }];
    let body = s.body(100., &[0., 100.]).unwrap();
    closed(&body.layers[0]);
    near(volume(&body.layers[0]), 100. * (1000. * 2000. - 300. * 300.));
    near(area(&body.reference), 1000. * 2000. - 300. * 300.);
    assert_eq!(body.edges.len(), 8);
    // One over its edge is a notch; one all over it leaves nothing.
    s.holes[0].path = square_at([900., 200.], 300.);
    near(volume(&whole(&s, 100.)), 100. * (1000. * 2000. - 100. * 300.));
    s.holes[0].path = square_at([-100., -100.], 3000.);
    assert!(s.check("a shell", 100.).unwrap_err().contains("leave nothing"));
}

#[test]
fn a_hole_through_a_bent_shell_goes_square_to_the_plane_it_is_drawn_on() {
    let mut s = barrel();
    // Round, from above, over the ridge.
    let ring = Path { points: vec![P2(300., 1500.), P2(-300., 1500.)], arcs: vec![180., 180.] };
    s.holes = vec![Cut { sheet: Sheet::default(), path: ring }];
    let hole = |s: &Shell| volume(&whole(&barrel(), 100.)) - volume(&whole(s, 100.));
    // Square to the surface the hole is narrower inside.
    let taken = hole(&s);
    let disc = std::f64::consts::PI * 300f64.powi(2);
    assert!((0.9..1.0).contains(&(taken / (100. * disc))), "{}", taken / (100. * disc));
    // Plumb it is as wide there, and the shell over it is a little thicker than it is square to itself.
    s.edge = Edge::Vertical;
    let taken = hole(&s);
    let deep = |r: f64| (r * r - 150f64.powi(2)).sqrt();
    about(taken, disc * (deep(1000.) - deep(900.)), 0.02);
    // Its sides stand upright.
    let mesh = whole(&s, 100.);
    let inside = |p: &P3| p[0].hypot(p[1] - 1500.) < 320.;
    let sides: Vec<P3> = mesh
        .iter()
        .filter(|t| t.iter().all(inside))
        .map(|[a, b, c]| unit(cross(sub(*b, *a), sub(*c, *a))))
        .filter(|n| n[2].abs() < 0.5)
        .collect();
    assert!(sides.len() > 60 && sides.iter().all(|n| n[2].abs() < 2e-3), "{sides:?}");
    // Seen from the side, a hole drawn upright goes through both flanks.
    s.edge = Edge::Perpendicular;
    s.holes = vec![Cut { sheet: Sheet { at: [0., 0., 0.], angle: 90., tilt: 90. }, path: square_at([1000., 300.], 200.) }];
    let two = hole(&s);
    s.holes[0].path = square_at([1000., -300.], 200.);
    near(hole(&s), 0.);
    assert!(two > 2. * 100. * 200. * 200., "{two}");
}

#[test]
fn edges_are_cut_square_plumb_or_at_an_angle() {
    // Tilted up by 30°.
    let mut s = Shell { roll: -30., ..slab() };
    near(volume(&whole(&s, 100.)), 1000. * 2000. * 100.);
    s.edge = Edge::Vertical;
    let mesh = whole(&s, 100.);
    near(volume(&mesh), 1000. * 2000. * 100.);
    let world: Mesh = mesh.iter().map(|t| t.map(|p| s.frame(0.).out(p))).collect();
    let [lo, hi] = reach(&world);
    near(hi[0] - lo[0], 1000. * 30f64.to_radians().cos());
    near(hi[2] - lo[2], 500. + 100. / 30f64.to_radians().cos());
    // At 45° its far face reaches out by its thickness all round.
    s = Shell { edge: Edge::Custom, edge_angle: 45., ..slab() };
    let mesh = whole(&s, 100.);
    let [lo, hi] = reach(&mesh);
    for (got, want) in lo.iter().chain(&hi).zip([-100., -100., 0., 1100., 2100., 100.]) {
        near(*got, want);
    }
    // And by as much into a hole.
    s.holes = vec![Cut { sheet: Sheet::default(), path: square_at([200., 200.], 300.) }];
    let frustum = |a: f64, b: f64| 100. / 3. * (a * a + a * b + b * b);
    near(volume(&mesh) - volume(&whole(&s, 100.)), frustum(300., 100.));
    s.edge_angle = 10.;
    assert!(s.check("a shell", 100.).unwrap_err().contains("edge angle"));
}

#[test]
fn its_layers_fill_it() {
    let mut s = barrel();
    s.holes = vec![Cut { sheet: Sheet::default(), path: square_at([-200., 1000.], 400.) }];
    for edge in [Edge::Perpendicular, Edge::Vertical] {
        s.edge = edge;
        let body = s.body(100., &[0., 20., 70., 100.]).unwrap();
        assert_eq!(body.layers.len(), 3);
        body.layers.iter().for_each(closed);
        about(body.layers.iter().map(volume).sum(), volume(&whole(&s, 100.)), 1e-6);
    }
}

#[test]
fn mirrored_it_is_its_own_mirror_image() {
    let cut =
        || Cut { sheet: Sheet { at: [100., 50., 0.], angle: 20., tilt: 10. }, path: line(&[[0., 0.], [300., 0.], [100., 200.]], &[]) };
    let placed = |s: Shell| Shell { at: P2(3000., -500.), angle: 35., tilt: 12., roll: -8., holes: vec![cut()], edge: Edge::Vertical, ..s };
    let second = || line(&[[0., 0.], [900., 300.]], &[]);
    for s in [
        placed(slab()),
        placed(Shell { sweep: Sweep::Extruded { along: [300., 2000., 100.] }, ..slab() }),
        // In panels that come out even, its arcs being divided from one end.
        placed(Shell { segments: Some(36), ..shell(line(&[[1000., 0.], [0., 1000.]], &[90.]), Sweep::Revolved { turn: 130. }) }),
        placed(shell(
            line(&[[0., 0.], [1000., 0.]], &[]),
            Sweep::Ruled { second: second(), sheet: Sheet { at: [0., 900., 0.], angle: 5., tilt: 80. } },
        )),
    ] {
        let mut m = s.clone();
        let (a, u) = (P2(100., 200.), P2(3., 1.).unit());
        let across = |m: &mut Shell| {
            let d = m.at - a;
            m.stand(a + u * (2. * d.dot(u)) - d, 2. * u.1.atan2(u.0).to_degrees() - m.angle, true);
        };
        across(&mut m);
        let world = |s: &Shell| -> Vec<P3> { whole(s, 50.).iter().flatten().map(|p| s.frame(0.).out(*p)).collect() };
        let image = |p: P3| {
            let d = P2(p[0], p[1]) - a;
            let q = a + u * (2. * d.dot(u)) - d;
            [q.0, q.1, p[2]]
        };
        let mut want: Vec<[i64; 3]> = world(&s).into_iter().map(|p| image(p).map(|v| (v * 10.).round() as i64)).collect();
        let mut got: Vec<[i64; 3]> = world(&m).into_iter().map(|p| p.map(|v| (v * 10.).round() as i64)).collect();
        want.sort_unstable();
        want.dedup();
        got.sort_unstable();
        got.dedup();
        assert_eq!(got.len(), want.len());
        let near = |p: &[i64; 3]| got.iter().any(|q| (0..3).all(|i| (p[i] - q[i]).abs() <= 1));
        assert!(want.iter().all(near), "{:?}", s.sweep);
        across(&mut m);
        assert!((m.angle - s.angle).abs() < 1e-9 && m.at.dist(s.at) < 1e-6);
        assert_eq!((m.profile, m.flip, m.roll), (s.profile, s.flip, s.roll));
    }
}

#[test]
fn its_axes_give_back_the_angles_they_are_turned_by() {
    for (angle, tilt, roll) in [(0., 0., 0.), (35., 12., -8.), (-120., -75., 170.), (90., 45., 0.), (10., 90., 0.), (180., 0., 90.)] {
        let axes = turned(angle, tilt, roll);
        let f = Frame { origin: [0.; 3], axes };
        let (a, t, r) = f.angles();
        for (got, want) in turned(a, t, r).iter().flatten().zip(axes.iter().flatten()) {
            assert!((got - want).abs() < 1e-9, "{angle} {tilt} {roll}: {a} {t} {r}");
        }
        assert!((a - angle).abs() < 1e-6 && (t - tilt).abs() < 1e-6, "{angle} {tilt} {roll}: {a} {t} {r}");
    }
    for normal in [[0., 0., 1.], [0., 0., -1.], [1., 0., 0.], [0.6, -0.48, 0.64], [-0.8, 0., -0.6]] {
        let z = Sheet::facing([1., 2., 3.], normal).frame().axes[2];
        assert!((0..3).all(|i| (z[i] - normal[i]).abs() < 1e-9), "{normal:?}: {z:?}");
    }
}

#[test]
fn what_cannot_be_built_says_why() {
    let says = |s: Shell, thickness: f64, what: &str| {
        let why = s.check("Shell 1", thickness).unwrap_err();
        assert!(why.starts_with("Shell 1: ") && why.contains(what), "{why}");
    };
    // Its own thickness turned over its middle.
    says(barrel(), 1200., "thicker");
    says(Shell { sweep: Sweep::Extruded { along: [1000., 0., 0.] }, ..slab() }, 100., "no surface");
    says(Shell { sweep: Sweep::Extruded { along: [0.; 3] }, ..slab() }, 100., "no surface");
    says(shell(line(&[[0., 0.], [1000., 0.], [0., 1.]], &[]), Sweep::Extruded { along: [0., 9., 0.] }), 1., "folds back");
    says(Shell { at: P2(f64::NAN, 0.), ..slab() }, 100., "point");
    says(Shell { angle: f64::INFINITY, ..slab() }, 100., "angle");
    says(Shell { segments: Some(3), ..slab() }, 100., "panels");
    says(Shell { holes: vec![Cut::default(); MAX_HOLES + 1], ..slab() }, 100., "holes");
    says(Shell { profile: Path::default(), ..slab() }, 100., "profile");
    says(slab(), 0., "thick");
    says(shell(line(&[[1., 0.], [2., 0.]], &[]), Sweep::Revolved { turn: 0. }), 1., "turns");
}
