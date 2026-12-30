//! Roof slopes are calculated by the straight skeleton in BIMCraft.
use crate::geom::P2;
pub use bimcraft_core::skeleton::Face;

/// Keep errors shown by the editor in its own terminology.
pub fn faces<R: AsRef<[P2]>>(rings: &[R], speeds: &[f64]) -> Result<Vec<Vec<Face>>, String> {
    bimcraft_core::skeleton::faces(rings, speeds).map_err(|why| why.replace("BIMCraft", "OpenArchiStudio"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom;

    fn area(face: &[(P2, f64)]) -> f64 {
        geom::area(&face.iter().map(|(p, _)| *p).collect::<Vec<_>>())
    }

    fn highest(faces: &[Vec<Face>]) -> f64 {
        faces.iter().flatten().flatten().map(|(_, t)| *t).fold(0.0, f64::max)
    }

    #[test]
    fn a_rectangle_hips_its_ends_and_ridges_its_middle() {
        let ring = [P2(0.0, 0.0), P2(10.0, 0.0), P2(10.0, 4.0), P2(0.0, 4.0)];
        let f = faces(&[ring], &[1.0; 4]).unwrap();
        // Its long sides' faces are trapezoids up to the ridge, 2 in; its ends', triangles.
        assert_eq!(f.iter().flatten().map(Vec::len).collect::<Vec<_>>(), [4, 3, 4, 3]);
        assert!((highest(&f) - 2.0).abs() < 1e-9);
        let total: f64 = f.iter().flatten().map(|x| area(x)).sum();
        assert!((total - 40.0).abs() < 1e-9, "the faces cover it: {total}");
        // Its ends left upright, gables: the ridge runs out to them.
        let g = faces(&[ring], &[1.0, 0.0, 1.0, 0.0]).unwrap();
        assert!(g[1].is_empty() && g[3].is_empty());
        assert!((g[0].iter().map(|x| area(x)).sum::<f64>() - 20.0).abs() < 1e-9, "{:?}", g[0]);
        // One side sloping, the rest upright: a shed, up to the far side.
        let shed = faces(&[ring], &[1.0, 0.0, 0.0, 0.0]).unwrap();
        assert!((shed[0].iter().map(|x| area(x)).sum::<f64>() - 40.0).abs() < 1e-9 && (highest(&shed) - 4.0).abs() < 1e-9, "{shed:?}");
        assert!(faces(&[ring], &[0.0; 4]).is_err());
    }

    #[test]
    fn an_l_meets_in_a_valley_at_its_inner_corner() {
        let ring = [P2(0.0, 0.0), P2(10.0, 0.0), P2(10.0, 4.0), P2(4.0, 4.0), P2(4.0, 10.0), P2(0.0, 10.0)];
        let f = faces(&[ring], &[1.0; 6]).unwrap();
        let total: f64 = f.iter().flatten().map(|x| area(x)).sum();
        assert!((total - 64.0).abs() < 1e-9, "{total}");
        assert!((highest(&f) - 2.0).abs() < 1e-9);
        // The inner corner's edges each sweep up to the valley from it to (2, 2).
        let valley = |x: &Vec<(P2, f64)>| x.iter().any(|(p, t)| p.dist(P2(2.0, 2.0)) < 1e-9 && (t - 2.0).abs() < 1e-9);
        assert!(f[2].iter().any(valley) && f[3].iter().any(valley), "{f:?}");
    }

    #[test]
    fn a_convex_polygon_rises_to_a_point_or_a_ridge() {
        // A triangle: three slopes up to its incentre.
        let tri = [P2(0.0, 0.0), P2(6.0, 0.0), P2(3.0, 5.196152422706632)];
        let f = faces(&[tri], &[1.0; 3]).unwrap();
        assert!((highest(&f) - 3.0f64.sqrt()).abs() < 1e-9);
        // A skewed quadrilateral and a pentagon close up whole.
        for ring in [
            vec![P2(0.0, 0.0), P2(9.0, 1.0), P2(8.0, 6.0), P2(1.0, 4.0)],
            vec![P2(0.0, 0.0), P2(6.0, 0.0), P2(8.0, 4.0), P2(3.0, 7.0), P2(-2.0, 4.0)],
        ] {
            let f = faces(&[&ring], &vec![1.0; ring.len()]).unwrap();
            let total: f64 = f.iter().flatten().map(|x| area(x)).sum();
            assert!((total - geom::area(&ring)).abs() < 1e-6, "{ring:?}: {total}");
        }
    }

    /// Whether each face is flat: every corner of it as far in from its edge as its edge has moved.
    fn flat(rings: &[Vec<P2>], speeds: &[f64], f: &[Vec<Face>]) -> bool {
        let edges: Vec<(P2, P2)> = rings.iter().flat_map(|r| geom::ring_edges(r)).collect();
        f.iter().zip(edges.iter().zip(speeds)).all(|(face, ((a, b), s))| {
            let n = (*b - *a).unit().perp();
            face.iter().flatten().all(|(p, t)| ((*p - *a).dot(n) - t * s).abs() < 1e-3)
        })
    }

    #[test]
    fn a_courtyard_slopes_up_from_its_eaves_to_a_ring_of_ridges() {
        // A 12 square round a 4 square courtyard, clockwise: its edges move out into the roof.
        let rings = [
            vec![P2(0.0, 0.0), P2(12.0, 0.0), P2(12.0, 12.0), P2(0.0, 12.0)],
            vec![P2(4.0, 4.0), P2(4.0, 8.0), P2(8.0, 8.0), P2(8.0, 4.0)],
        ];
        let f = faces(&rings, &[1.0; 8]).unwrap();
        // Every slope a trapezoid from its eaves up to the ridges, 2 in from both.
        assert_eq!(f.iter().flatten().map(Vec::len).collect::<Vec<_>>(), [4; 8], "{f:?}");
        let total: f64 = f.iter().flatten().map(|x| area(x)).sum();
        assert!((total - 128.0).abs() < 1e-9, "{total}");
        assert!(flat(&rings, &[1.0; 8], &f));
        // The ridges: a ring 2 out from the courtyard, 2 in from the outline.
        for (p, t) in f.iter().flatten().flatten() {
            let ring = (p.0 - 6.0).abs().max((p.1 - 6.0).abs());
            assert!(*t == 0.0 || ((t - 2.0).abs() < 1e-9 && (ring - 4.0).abs() < 1e-9), "{p:?} at {t}");
        }
        // Its north edge upright, a gable: the outline's north slope runs up to it, 4 in.
        let speeds = [1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0];
        let g = faces(&rings, &speeds).unwrap();
        assert!(g[5].is_empty());
        let total: f64 = g.iter().flatten().map(|x| area(x)).sum();
        assert!((total - 128.0).abs() < 1e-9 && flat(&rings, &speeds, &g), "{total}: {g:?}");
        assert!((highest(&g) - 4.0).abs() < 1e-9);
        let gable = |x: &Vec<(P2, f64)>| {
            [P2(4.0, 8.0), P2(8.0, 8.0)].iter().all(|q| x.iter().any(|(p, t)| p.dist(*q) < 1e-9 && (t - 4.0).abs() < 1e-9))
        };
        assert!(g[2].iter().any(gable), "{:?}", g[2]);
        // Off the middle, each wing's ridge halfway across it: the widest, 5 across, highest.
        let off = [
            vec![P2(0.0, 0.0), P2(12.0, 0.0), P2(12.0, 10.0), P2(0.0, 10.0)],
            vec![P2(3.0, 3.0), P2(3.0, 7.0), P2(7.0, 7.0), P2(7.0, 3.0)],
        ];
        let f = faces(&off, &[1.0; 8]).unwrap();
        let total: f64 = f.iter().flatten().map(|x| area(x)).sum();
        assert!((total - 104.0).abs() < 1e-9 && flat(&off, &[1.0; 8], &f), "{total}: {f:?}");
        assert!((highest(&f) - 2.5).abs() < 1e-9);
        // Holes go clockwise.
        assert!(faces(&[off[0].clone(), off[0].clone()], &[1.0; 8]).is_err());
    }

    #[test]
    fn a_slope_closes_round_a_courtyard_whose_far_side_is_upright() {
        // A courtyard 200 in from the south eaves, its north side a gable: the south slope rises
        // past it on both sides and on over it, its face a loop round the courtyard and its slopes.
        let rings = [
            vec![
                P2(90.0, 0.0),
                P2(90.0, 10.0),
                P2(70.0, 10.0),
                P2(70.0, 30.0),
                P2(-30.0, 30.0),
                P2(-30.0, 10.0),
                P2(-80.0, 10.0),
                P2(-80.0, 0.0),
            ],
            vec![P2(-5.0, 2.0), P2(-5.0, 8.0), P2(5.0, 8.0), P2(5.0, 2.0)],
        ];
        let speeds = [1.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0];
        // Turned, too: events that met exactly now nearly do.
        let (c, s) = 0.3468f64.sin_cos();
        let turned: Vec<Vec<P2>> = rings.iter().map(|r| r.iter().map(|p| P2(p.0 * c - p.1 * s, p.0 * s + p.1 * c)).collect()).collect();
        for rings in [rings.to_vec(), turned] {
            let f = faces(&rings, &speeds).unwrap();
            let total: f64 = f.iter().flatten().map(|x| area(x)).sum();
            assert!((total - 3640.0).abs() < 1e-6 && flat(&rings, &speeds, &f), "{total}: {f:?}");
            let island = 60.0 + [8, 10, 11].iter().flat_map(|i| &f[*i]).map(|x| area(x)).sum::<f64>();
            assert!(f[7].len() == 2 && (area(&f[7][1]) + island).abs() < 1e-6, "{:?}", f[7]);
        }
    }

    #[test]
    fn a_slope_closing_round_a_courtyard_can_touch_itself_where_two_gables_meet() {
        // Two courtyards near the south eaves, the east one's west and north sides gables: their
        // corner stays put, and the south slope, closing round the courtyard, meets itself there.
        let rings = [
            vec![P2(-30.0, 0.0), P2(80.0, 0.0), P2(80.0, 70.0), P2(-30.0, 70.0)],
            vec![P2(-9.0, 2.0), P2(-9.0, 8.0), P2(-4.0, 8.0), P2(-4.0, 2.0)],
            vec![P2(4.0, 2.0), P2(4.0, 8.0), P2(9.0, 8.0), P2(9.0, 2.0)],
        ];
        let mut speeds = [1.0; 12];
        (speeds[8], speeds[9]) = (0.0, 0.0);
        let (c, s) = 0.3468f64.sin_cos();
        let turned: Vec<Vec<P2>> = rings.iter().map(|r| r.iter().map(|p| P2(p.0 * c - p.1 * s, p.0 * s + p.1 * c)).collect()).collect();
        for rings in [rings.to_vec(), turned] {
            let f = faces(&rings, &speeds).unwrap();
            let total: f64 = f.iter().flatten().map(|x| area(x)).sum();
            assert!((total - 7640.0).abs() < 1e-6 && flat(&rings, &speeds, &f), "{total}: {:?}", f[0]);
            assert!(f[0].len() == 2 && area(&f[0][1]) < 0.0, "{:?}", f[0]);
        }
    }

    /// Footprints a house might have: random stars (many reflex corners, splits everywhere) and
    /// random stepped outlines (square corners, events at the same time), with some edges upright,
    /// half of them round a courtyard, some stepped ones round two.
    #[test]
    fn random_footprints_close_up_whole() {
        let mut seed = 12345u64;
        let mut rand = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as f64 / (1u64 << 31) as f64
        };
        for round in 0..2000 {
            let n = 5 + (rand() * 12.0) as usize;
            let court = round % 4 >= 2;
            let rings: Vec<Vec<P2>> = if round % 2 == 0 {
                let star = (0..n)
                    .map(|i| {
                        let a = (i as f64 + rand() * 0.8) / n as f64 * std::f64::consts::TAU;
                        let r = 3000.0 + rand() * 7000.0;
                        P2(r * a.cos(), r * a.sin())
                    })
                    .collect();
                // A courtyard round its middle, clockwise, within the 1277 every edge keeps clear of it.
                let k = 3 + (rand() * 6.0) as usize;
                let mut hole: Vec<P2> = (0..k)
                    .rev()
                    .map(|i| {
                        let a = (i as f64 + rand() * 0.8) / k as f64 * std::f64::consts::TAU;
                        let r = 300.0 + rand() * 900.0;
                        P2(r * a.cos(), r * a.sin())
                    })
                    .collect();
                // A triangle's corners may span more than half a turn, and go round the other way.
                if geom::area(&hole) > 0.0 {
                    hole.reverse();
                }
                if court { vec![star, hole] } else { vec![star] }
            } else {
                // Up a staircase of random steps on the right, back down the left.
                let steps = 1 + (rand() * 4.0) as usize;
                let mut right = vec![];
                let mut left = vec![];
                let mut y = 0.0;
                for _ in 0..steps {
                    let (xr, xl, h) = (
                        2000.0 + (rand() * 8.0).floor() * 1000.0,
                        -2000.0 - (rand() * 8.0).floor() * 1000.0,
                        1000.0 + (rand() * 5.0).floor() * 1000.0,
                    );
                    right.extend([P2(xr, y), P2(xr, y + h)]);
                    left.splice(0..0, [P2(xl, y + h), P2(xl, y)]);
                    y += h;
                }
                let first = right.get(1).map_or(1000.0, |p| p.1);
                let mut ring: Vec<P2> = right;
                ring.extend(left);
                ring.dedup_by(|b, a| a.dist(*b) < 1e-9);
                // A courtyard in its first step, clockwise; or two, side by side.
                let (w, y0, g) = (
                    500.0 + (rand() * 3.0).floor() * 500.0,
                    200.0 + (rand() * 3.0).floor() * 100.0,
                    200.0 + (rand() * 3.0).floor() * 100.0,
                );
                let hole = |a: f64, b: f64| vec![P2(a, y0), P2(a, first - y0), P2(b, first - y0), P2(b, y0)];
                let holes = if round % 8 == 7 { vec![hole(-w - g, -g), hole(g, w + g)] } else { vec![hole(-w, w)] };
                // Turned any way, so edges meant parallel are only nearly so.
                let (c, s) = (rand() * 7.0).sin_cos();
                let turn = |r: Vec<P2>| r.into_iter().map(|p| P2(p.0 * c - p.1 * s, p.0 * s + p.1 * c)).collect();
                let mut rings = vec![turn(ring)];
                if court {
                    rings.extend(holes.into_iter().map(turn));
                }
                rings
            };
            let count = rings.iter().map(Vec::len).sum();
            let mut speeds: Vec<f64> = (0..count).map(|_| if rand() < 0.15 { 0.0 } else { 1.0 }).collect();
            if let Some(s) = speeds.first_mut() {
                *s = 1.0;
            }
            let whole: f64 = rings.iter().map(|r| geom::area(r)).sum();
            for speeds in [vec![1.0; count], speeds] {
                let f = match faces(&rings, &speeds) {
                    Ok(f) => f,
                    Err(e) if e.contains("fence") && speeds.contains(&0.0) => continue,
                    Err(e) => panic!("{e}: {rings:?} {speeds:?}"),
                };
                let total: f64 = f.iter().flatten().map(|x| area(x)).sum();
                assert!((total - whole).abs() < 1e-3 * whole, "{rings:?} {speeds:?}: {total} vs {whole}");
                assert!(flat(&rings, &speeds, &f), "{rings:?} {speeds:?}: {f:?}");
            }
        }
    }

    #[test]
    fn a_t_and_a_u_close_up_whole() {
        let t = [P2(0.0, 0.0), P2(4.0, 0.0), P2(4.0, 6.0), P2(9.0, 6.0), P2(9.0, 10.0), P2(-5.0, 10.0), P2(-5.0, 6.0), P2(0.0, 6.0)];
        let u = [P2(0.0, 0.0), P2(12.0, 0.0), P2(12.0, 9.0), P2(8.0, 9.0), P2(8.0, 4.0), P2(4.0, 4.0), P2(4.0, 9.0), P2(0.0, 9.0)];
        for ring in [&t[..], &u[..]] {
            let f = faces(&[ring], &vec![1.0; ring.len()]).unwrap();
            let total: f64 = f.iter().flatten().map(|x| area(x)).sum();
            assert!((total - geom::area(ring)).abs() < 1e-6, "{ring:?}: {total}");
            assert!(f.iter().flatten().all(|x| area(x) > 0.0), "{f:?}");
        }
    }
}
