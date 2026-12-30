//! Use the same constrained triangulator as BIMCraft for model geometry and previews.
pub use bimcraft_core::triangulation::{MAX_ACROSS, MAX_CORNERS, Net, Triangulation, constrained, merge, pieces, scattered};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom;
    use crate::geom::P2;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<P2> {
        vec![P2(x0, y0), P2(x1, y0), P2(x1, y1), P2(x0, y1)]
    }

    fn corners(t: &Triangulation, k: &[usize; 3]) -> [P2; 3] {
        k.map(|i| t.points[i])
    }

    fn area(t: &Triangulation) -> f64 {
        t.triangles.iter().map(|k| geom::area(&corners(t, k))).sum()
    }

    fn edges(t: &Triangulation) -> Vec<(P2, P2)> {
        t.triangles.iter().flat_map(|k| geom::ring_edges(&corners(t, k)).collect::<Vec<_>>()).collect()
    }

    fn has_corner(t: &Triangulation, p: P2) -> bool {
        t.points.iter().any(|q| q.dist(p) < 1e-9)
    }

    /// Whether any triangle's edge properly crosses `a`–`b`.
    fn crossed(t: &Triangulation, a: P2, b: P2) -> bool {
        edges(t).into_iter().any(|(p, q)| geom::crossing(a, b, p, q).is_some_and(|s| s > 1e-9 && s < 1.0 - 1e-9))
    }

    /// The region's area: the outline less its holes.
    fn region(outline: &[P2], holes: &[Vec<P2>]) -> f64 {
        geom::area(outline).abs() - holes.iter().map(|h| geom::area(h).abs()).sum::<f64>()
    }

    /// Every triangle turns counter-clockwise with some area, and together they cover the region exactly once.
    fn covers(t: &Triangulation, outline: &[P2], holes: &[Vec<P2>]) {
        for k in &t.triangles {
            assert!(geom::area(&corners(t, k)) > 0.0, "{k:?} is clockwise or flat: {:?}", corners(t, k));
        }
        let (got, want) = (area(t), region(outline, holes));
        assert!((got - want).abs() <= want * 1e-9, "the triangles cover {got} mm², the region is {want} mm²");
    }

    /// Whether `d` lies inside the circle through counter-clockwise `a`, `b`, `c`, by more than rounding.
    fn in_circle(a: P2, b: P2, c: P2, d: P2) -> bool {
        let w = |p: P2| (p.0 - d.0, p.1 - d.1, (p.0 - d.0).powi(2) + (p.1 - d.1).powi(2));
        let ((ax, ay, al), (bx, by, bl), (cx, cy, cl)) = (w(a), w(b), w(c));
        let det = al * (bx * cy - cx * by) + bl * (cx * ay - ax * cy) + cl * (ax * by - bx * ay);
        let scale = [al, bl, cl].into_iter().fold(0.0, f64::max);
        det > scale * scale * 1e-9
    }

    /// Every edge two triangles share is Delaunay, unless it lies along one of `lines` or the region's edges.
    fn delaunay(t: &Triangulation, fixed: &[(P2, P2)]) {
        let along =
            |p: P2, q: P2| fixed.iter().any(|&(a, b)| geom::dist_to_segment(p, a, b) < 1e-6 && geom::dist_to_segment(q, a, b) < 1e-6);
        for k in &t.triangles {
            for i in 0..3 {
                let (a, b, c) = (k[i], k[(i + 1) % 3], k[(i + 2) % 3]);
                let Some(other) = t.triangles.iter().find(|o| (0..3).any(|j| o[j] == b && o[(j + 1) % 3] == a)) else { continue };
                let Some(&d) = other.iter().find(|&&v| v != a && v != b) else { continue };
                let [pa, pb, pc, pd] = [a, b, c, d].map(|v| t.points[v]);
                assert!(along(pa, pb) || !in_circle(pa, pb, pc, pd), "{pa:?}–{pb:?} isn't Delaunay: {pd:?} is inside the circle of {pc:?}");
            }
        }
    }

    /// A small random number generator, so the sweeps repeat.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn real(&mut self, lo: f64, hi: f64) -> f64 {
            lo + (hi - lo) * (self.next() % 1_000_000) as f64 / 1_000_000.0
        }
        fn shuffle<T>(&mut self, v: &mut [T]) {
            for i in (1..v.len()).rev() {
                v.swap(i, (self.next() % (i as u64 + 1)) as usize);
            }
        }
    }

    /// An L 20 m by 16 m with a 4 m square hole, and points scattered inside it.
    fn ell(rng: &mut Rng, n: usize) -> (Vec<P2>, Vec<Vec<P2>>, Vec<P2>) {
        let outline = vec![P2(0.0, 0.0), P2(20000.0, 0.0), P2(20000.0, 8000.0), P2(9000.0, 8000.0), P2(9000.0, 16000.0), P2(0.0, 16000.0)];
        let holes = vec![rect(2000.0, 2000.0, 6000.0, 6000.0)];
        let mut points = Vec::new();
        while points.len() < n {
            let p = P2(rng.real(100.0, 19900.0), rng.real(100.0, 15900.0));
            let clear = geom::contains(&outline, p)
                && !holes.iter().any(|h| geom::contains(&geom::grow(h, 100.0), p))
                && geom::ring_edges(&outline).all(|(a, b)| geom::dist_to_segment(p, a, b) > 100.0);
            if clear {
                points.push(p);
            }
        }
        (outline, holes, points)
    }

    #[test]
    fn a_grid_of_heights_keeps_all_its_points_whichever_way_it_lies() {
        // Heights come on a grid, whole rows and columns of them in line: 64 by 64, straight and turned.
        for degrees in [0.0f64, 30.0, 45.0, 58.28, 90.0, 121.72] {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let grid: Vec<P2> = (0..64 * 64)
                .map(|i| P2((i % 64) as f64 * 1000.0, (i / 64) as f64 * 1000.0))
                .map(|q| P2(q.0 * cos - q.1 * sin, q.0 * sin + q.1 * cos))
                .collect();
            let outline = [grid[0], grid[63], grid[4095], grid[4032]];
            let net = constrained(&outline, &[], &grid, &[]).unwrap();
            assert_eq!(net.points.len(), grid.len(), "turned {degrees} degrees");
            assert_eq!(net.triangles.len(), 2 * 63 * 63, "turned {degrees} degrees");
        }
    }

    #[test]
    fn a_square_with_a_centre_point_makes_four_triangles() {
        let outline = rect(0.0, 0.0, 10000.0, 10000.0);
        let t = constrained(&outline, &[], &[P2(5000.0, 5000.0)], &[]).unwrap();
        assert_eq!((t.points.len(), t.triangles.len()), (5, 4));
        assert!(t.triangles.iter().all(|k| corners(&t, k).contains(&P2(5000.0, 5000.0))), "a drain in the middle: {t:?}");
        covers(&t, &outline, &[]);
        // Without it, the two triangles of either diagonal.
        let bare = constrained(&outline, &[], &[], &[]).unwrap();
        assert_eq!((bare.points.len(), bare.triangles.len()), (4, 2));
        covers(&bare, &outline, &[]);
    }

    #[test]
    fn a_line_is_always_an_edge() {
        let outline = rect(0.0, 0.0, 10000.0, 10000.0);
        for (a, b) in [(P2(0.0, 0.0), P2(10000.0, 10000.0)), (P2(0.0, 10000.0), P2(10000.0, 0.0))] {
            let t = constrained(&outline, &[], &[], &[(a, b)]).unwrap();
            assert_eq!(t.triangles.len(), 2);
            assert!(!crossed(&t, a, b), "{a:?}–{b:?} is crossed: {t:?}");
            covers(&t, &outline, &[]);
        }
        // A valley from a corner to a drain off the middle, and a ridge across: no edge crosses either.
        let (drain, ridge) = (P2(6000.0, 4000.0), (P2(0.0, 7000.0), P2(10000.0, 7000.0)));
        let lines = [(P2(0.0, 0.0), drain), ridge];
        let t = constrained(&outline, &[], &[drain], &lines).unwrap();
        for (a, b) in lines {
            assert!(!crossed(&t, a, b), "{a:?}–{b:?} is crossed");
        }
        // The ridge's ends cut the sides they land on.
        assert!(has_corner(&t, ridge.0) && has_corner(&t, ridge.1));
        covers(&t, &outline, &[]);
        delaunay(&t, &lines);
    }

    #[test]
    fn a_hole_stays_empty() {
        let outline = rect(0.0, 0.0, 10000.0, 10000.0);
        let holes = vec![rect(4000.0, 4000.0, 6000.0, 6000.0)];
        let t = constrained(&outline, &holes, &[], &[]).unwrap();
        for k in &t.triangles {
            let c = corners(&t, k);
            let middle = P2((c[0].0 + c[1].0 + c[2].0) / 3.0, (c[0].1 + c[1].1 + c[2].1) / 3.0);
            assert!(!geom::contains(&holes[0], middle), "a triangle in the hole: {c:?}");
        }
        covers(&t, &outline, &holes);
        // Either way round, outline and hole alike.
        let mut back = outline.clone();
        back.reverse();
        let mut hole_back = holes[0].clone();
        hole_back.reverse();
        assert_eq!(constrained(&back, &[hole_back], &[], &[]).unwrap(), t);
    }

    #[test]
    fn a_point_on_an_edge_or_near_a_corner_joins_it() {
        let outline = rect(0.0, 0.0, 10000.0, 10000.0);
        // On the south side, half a millimetre in: it becomes a corner of the side, which bends through it.
        let on = P2(5000.0, 0.5);
        let t = constrained(&outline, &[], &[on], &[]).unwrap();
        assert!(has_corner(&t, on));
        assert_eq!((t.points.len(), t.triangles.len()), (5, 3));
        assert!((area(&t) - (1e8 - 0.5 * 10000.0 * 0.5)).abs() < 1e-3);
        // Within a millimetre of a corner: that corner.
        let t = constrained(&outline, &[], &[P2(10000.4, 9999.7)], &[]).unwrap();
        assert_eq!((t.points.len(), t.triangles.len()), (4, 2));
        // A line from a corner to a point on the far side ends there, at a new corner of that side.
        let t = constrained(&outline, &[], &[], &[(P2(0.0, 0.0), P2(10000.0, 4000.0))]).unwrap();
        assert!(has_corner(&t, P2(10000.0, 4000.0)));
        covers(&t, &outline, &[]);
    }

    #[test]
    fn any_order_gives_the_same_triangles() {
        let mut rng = Rng(0x5eed_1234_abcd_0001);
        let (outline, holes, points) = ell(&mut rng, 60);
        let lines = vec![
            (P2(0.0, 16000.0), P2(9000.0, 8000.0)),
            (P2(20000.0, 0.0), P2(14000.0, 4000.0)),
            (P2(14000.0, 4000.0), P2(14000.0, 8000.0)),
        ];
        let t = constrained(&outline, &holes, &points, &lines).unwrap();
        covers(&t, &outline, &holes);
        delaunay(&t, &[lines.clone(), geom::ring_edges(&outline).collect(), geom::ring_edges(&holes[0]).collect()].concat());
        for (a, b) in &lines {
            assert!(!crossed(&t, *a, *b));
        }
        for _ in 0..5 {
            let (mut o, mut h, mut p, mut l) = (outline.clone(), holes[0].clone(), points.clone(), lines.clone());
            o.rotate_left((rng.next() % 6) as usize);
            if rng.next().is_multiple_of(2) {
                o.reverse();
                h.reverse();
            }
            rng.shuffle(&mut p);
            rng.shuffle(&mut l);
            for x in l.iter_mut().filter(|_| rng.next().is_multiple_of(2)) {
                *x = (x.1, x.0);
            }
            assert_eq!(constrained(&o, &[h], &p, &l).unwrap(), t);
        }
    }

    #[test]
    fn points_on_one_circle_still_give_one_answer() {
        // A 1 m grid over a 4 m square, its sides' points too: every four neighbours lie on one circle.
        let outline = rect(0.0, 0.0, 4000.0, 4000.0);
        let mut grid: Vec<P2> = (0..5).flat_map(|i| (0..5).map(move |j| P2(1000.0 * f64::from(i), 1000.0 * f64::from(j)))).collect();
        let t = constrained(&outline, &[], &grid, &[]).unwrap();
        assert_eq!((t.points.len(), t.triangles.len()), (25, 32));
        covers(&t, &outline, &[]);
        let mut rng = Rng(77);
        for _ in 0..5 {
            rng.shuffle(&mut grid);
            assert_eq!(constrained(&outline, &[], &grid, &[]).unwrap(), t);
        }
    }

    #[test]
    fn what_it_refuses_it_says() {
        let outline = rect(0.0, 0.0, 10000.0, 10000.0);
        let holes = vec![rect(4000.0, 4000.0, 6000.0, 6000.0)];
        let refused = |o: &[P2], h: &[Vec<P2>], p: &[P2], l: &[(P2, P2)], says: &str| {
            let why = constrained(o, h, p, l).unwrap_err();
            assert!(why.contains(says), "`{why}` doesn't say `{says}`");
        };
        refused(&outline, &[], &[P2(12000.0, 5000.0)], &[], "outside the outline");
        refused(&outline, &holes, &[P2(5000.0, 5000.0)], &[], "in a hole");
        refused(&outline, &[], &[], &[(P2(1000.0, 1000.0), P2(9000.0, 9000.0)), (P2(1000.0, 9000.0), P2(9000.0, 1000.0))], "crosses");
        refused(&outline, &[], &[], &[(P2(5000.0, 5000.0), P2(15000.0, 5000.0))], "outside the outline");
        refused(&outline, &holes, &[], &[(P2(1000.0, 5000.0), P2(9000.0, 5000.0))], "crosses");
        refused(&outline, &[], &[], &[(P2(1000.0, 1000.0), P2(1000.5, 1000.0))], "shorter than a millimetre");
        refused(&outline, &[], &[P2(f64::NAN, 0.0)], &[], "not a finite point");
        refused(&[P2(0.0, 0.0), P2(1e10, 0.0), P2(0.0, 1.0)], &[], &[], &[], "not a finite point");
        refused(&[P2(0.0, 0.0), P2(5000.0, 0.0), P2(10000.0, 0.0)], &[], &[], &[], "no area");
        refused(&rect(0.0, 0.0, 20_000_000.0, 1000.0), &[], &[], &[], "across");
        let many: Vec<P2> = (0..MAX_CORNERS).map(|i| P2(1.0 + (i % 100) as f64 * 90.0, 1.0 + (i / 100) as f64 * 40.0)).collect();
        refused(&outline, &[], &many, &[], "corners");
    }

    #[test]
    fn hostile_input_never_panics() {
        let mut rng = Rng(0xdead_beef_0000_0042);
        let mut made = 0;
        for case in 0..400 {
            // A rectangle, a star round the origin (simple either way), or now and then any corners at all.
            let outline: Vec<P2> = if case % 9 == 0 {
                (0..3 + rng.next() % 9).map(|_| P2(rng.real(-5000.0, 5000.0), rng.real(-5000.0, 5000.0))).collect()
            } else if case % 2 == 0 {
                rect(-4000.0, -3000.0, 4000.0, 3000.0)
            } else {
                let n = 3 + rng.next() % 12;
                (0..n)
                    .map(|k| {
                        let turn = std::f64::consts::TAU * (k as f64 + rng.real(0.0, 0.8)) / n as f64;
                        let r = rng.real(1500.0, 5000.0);
                        P2(r * turn.cos(), r * turn.sin())
                    })
                    .collect()
            };
            let holes = if case % 4 == 0 && case % 9 != 0 { vec![rect(-500.0, -500.0, 500.0, 500.0)] } else { Vec::new() };
            let mut points = Vec::new();
            let want = (rng.next() % 40) as usize;
            for _ in 0..200 {
                let p = P2(rng.real(-5000.0, 5000.0), rng.real(-5000.0, 5000.0));
                if points.len() < want && geom::contains(&outline, p) && !holes.iter().any(|h| geom::contains(&geom::grow(h, 2.0), p)) {
                    points.push(p);
                }
            }
            // Repeats of the corners, clusters closer than a millimetre, a run along a line, points on the edges and
            // just off them, and a number that isn't.
            if case % 5 == 0 {
                points.extend(outline.iter().copied());
            }
            if case % 3 == 0 {
                let near: Vec<P2> = points.iter().take(5).flat_map(|&p| [p + P2(0.3, -0.2), p + P2(0.9, 0.0), p + P2(1.6, 0.1)]).collect();
                points.extend(near);
            }
            if case % 7 == 0 {
                points.extend((0..8).map(|i| P2(-2000.0 + 400.0 * f64::from(i), 1500.0)));
            }
            if case % 6 == 0 {
                let rim: Vec<P2> =
                    geom::ring_edges(&outline).map(|(a, b)| (a + b) * 0.5 + (b - a).unit().perp() * rng.real(-0.4, 0.4)).collect();
                points.extend(rim);
            }
            if case % 11 == 0 {
                points.push(P2(f64::INFINITY, 0.0));
            }
            let ends: Vec<P2> = outline.iter().chain(&points).copied().collect();
            let lines: Vec<(P2, P2)> = (0..rng.next() % 4)
                .filter_map(|_| {
                    let pick = |k: u64| ends.get((k % ends.len().max(1) as u64) as usize).copied();
                    Some((pick(rng.next())?, pick(rng.next())?))
                })
                .collect();
            if let Ok(t) = constrained(&outline, &holes, &points, &lines) {
                made += 1;
                assert!(t.triangles.iter().all(|k| k.iter().all(|&i| i < t.points.len())), "case {case}");
                assert!(t.triangles.iter().all(|k| geom::area(&corners(&t, k)) > 0.0), "case {case}: a clockwise or flat triangle");
                // Corners merged or edges bent within a millimetre move the region's edge by no more than that.
                let slack = (geom::perimeter(&outline) + holes.iter().map(|h| geom::perimeter(h)).sum::<f64>()) * TOL_TEST + 1.0;
                let (got, region) = (area(&t), region(&outline, &holes));
                assert!((got - region).abs() <= slack, "case {case}: the triangles cover {got} mm², the region is {region} mm²");
                for &(a, b) in &lines {
                    let run = path(&t, a, b);
                    assert!(run.windows(2).all(|w| !crossed(&t, w[0], w[1])), "case {case}: {a:?}–{b:?} is crossed, along {run:?}");
                }
            }
        }
        assert!(made >= 100, "only {made} of 400 came out: the sweep tests little but refusals");
    }

    /// How far a corner may move as corners within `TOL` become one: mm.
    const TOL_TEST: f64 = crate::model::TOL;

    /// The corners a line runs through once triangulated, in order: the corner each end became, and every corner within
    /// `TOL` of the line between them, which bends it.
    fn path(t: &Triangulation, a: P2, b: P2) -> Vec<P2> {
        let corner = |p: P2| t.points.iter().copied().find(|q| q.dist(p) <= TOL_TEST).unwrap_or(p);
        let (a, b) = (corner(a), corner(b));
        let mut on: Vec<(f64, P2)> = t
            .points
            .iter()
            .copied()
            .filter(|&p| p != a && p != b && geom::dist_to_segment(p, a, b) <= TOL_TEST)
            .map(|p| (geom::param_on_segment(p, a, b), p))
            .collect();
        on.sort_by(|x, y| x.0.total_cmp(&y.0));
        std::iter::once(a).chain(on.into_iter().map(|(_, p)| p)).chain(std::iter::once(b)).collect()
    }

    #[test]
    fn two_thousand_points_and_lines_triangulate() {
        let mut rng = Rng(0x0dd5_eed5_0000_2000);
        let (outline, holes, points) = ell(&mut rng, 2000);
        let lines = [(P2(0.0, 16000.0), P2(9000.0, 8000.0)), (P2(20000.0, 0.0), P2(9000.0, 8000.0))];
        let t = constrained(&outline, &holes, &points, &lines).unwrap();
        covers(&t, &outline, &holes);
        delaunay(&t, &[lines.to_vec(), geom::ring_edges(&outline).collect(), geom::ring_edges(&holes[0]).collect()].concat());
        for (a, b) in lines {
            assert!(!crossed(&t, a, b));
        }
    }
}
