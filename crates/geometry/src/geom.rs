//! BIMCraft plan geometry in millimetres. Keep its point and selection types across the
//! entire editor, including imported objects. Our ring measurements also work far from
//! the project origin. The local cuts provide both sides of a construction joint.

pub use bimcraft_core::geom::{
    P2, SelectBox, Similarity, clip, contains, corners, dist_to_segment, edge_grips, grow, hull, inner_point, line_intersection, micron,
    middle, move_edge, parallel, param_on_segment, perimeter, ray_hit, ring_box, ring_edges, without_fins,
};

mod cut;
mod faces;
mod rings;
mod segments;

pub use cut::*;
pub use faces::*;
pub use rings::*;
pub use segments::*;

#[cfg(test)]
mod tests {
    use super::*;

    /// The faces of segments cut through a grid of their boxes are those of segments each cut by every other: random lines
    /// on a 1 m lattice and off it, crossing, meeting end to end, ending on one another, overlapping and just missing.
    #[test]
    fn faces_found_through_a_grid_are_those_found_among_every_segment() {
        let mut seed = 0x9e37_79b9_u64;
        let mut next = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for round in 0..40 {
            let mut segs = Vec::new();
            for _ in 0..(20 + round * 5) {
                let p = P2(next(20) as f64 * 1000.0, next(20) as f64 * 1000.0);
                let q = if next(3) == 0 {
                    p + P2(next(9000) as f64 - 4500.0, next(9000) as f64 - 4500.0)
                } else {
                    p + if next(2) == 0 { P2(next(8) as f64 * 1000.0, 0.0) } else { P2(0.0, next(8) as f64 * 1000.0) }
                };
                segs.push((p, q));
                // Now and then one a hair off another's end.
                if next(10) == 0 {
                    segs.push((q + P2(0.0005, 0.0), q + P2(1500.0, 700.0)));
                }
            }
            assert_eq!(faces(&segs, 1e-3), faces_everywhere(&segs, 1e-3), "round {round}");
        }
    }

    #[test]
    fn distant_takeoff_preserves_ring_area_winding_and_centroid() {
        let origin = P2(800_000_000.0, 800_000_000.0);
        let mut ring = [P2(0.0, 0.0), P2(6.0, 0.0), P2(6.0, 3.0), P2(0.0, 1.0)].map(|p| p + origin);
        let centre = origin + P2(3.5, 13.0 / 12.0);
        assert_eq!(area(&ring), 12.0);
        assert_eq!(centroid(&ring), centre);
        ring.reverse();
        assert_eq!(area(&ring), -12.0);
        assert_eq!(centroid(&ring), centre);
        assert_eq!(area(&ring[..2]), 0.0);
        assert_eq!(area(&[]), 0.0);
    }

    #[test]
    fn rings_grow_outward_at_every_edge() {
        let l = [P2(0.0, 0.0), P2(4000.0, 0.0), P2(4000.0, 2000.0), P2(2000.0, 2000.0), P2(2000.0, 5000.0), P2(0.0, 5000.0)];
        let g = grow(&l, 100.0);
        assert_eq!(g[0], P2(-100.0, -100.0));
        assert_eq!(g[3], P2(2100.0, 2100.0), "an inner corner moves out too");
        // d times the perimeter, and d² for each outer corner less each inner one: five less one.
        assert!((area(&g) - area(&l) - 100.0 * perimeter(&l) - 4.0 * 100.0 * 100.0).abs() < 1e-6);
    }

    #[test]
    fn rings_clip_to_where_a_linear_function_is_not_negative() {
        let sq = [P2(0.0, 0.0), P2(4.0, 0.0), P2(4.0, 4.0), P2(0.0, 4.0)];
        let left = clip(&sq, |p| 1.0 - p.0);
        assert_eq!(area(&left), 4.0);
        assert!(clip(&sq, |p| -1.0 - p.0).is_empty());
        assert_eq!(clip(&sq, |p| 9.0 - p.0), sq);
    }

    #[test]
    fn a_convex_partition_returns_both_sides_of_the_same_cut() {
        let square = |a, b| vec![P2(a, a), P2(b, a), P2(b, b), P2(a, b)];
        let ring = square(0., 4.);
        for (mut mask, common) in [(square(2., 6.), 4.), (square(-1., 5.), 16.), (square(4., 7.), 0.), (square(6., 8.), 0.)] {
            for _ in 0..2 {
                let (outside, inside) = partition_convex(&ring, &mask);
                assert_eq!(outside, subtract_convex(&ring, &mask));
                assert_eq!(inside.is_some(), common > 0.);
                assert_eq!(inside.as_deref().map(area).unwrap_or_default(), common);
                assert_eq!(outside.iter().map(|r| area(r)).sum::<f64>() + common, area(&ring));
                mask.reverse();
            }
        }
        assert_eq!(partition_convex(&ring, &[]), (vec![ring.clone()], None));
    }

    #[test]
    fn a_convex_hole_is_cut_out_of_a_ring_in_pieces_that_never_overlap_it() {
        let square = |lo: f64, hi: f64| vec![P2(lo, lo), P2(hi, lo), P2(hi, hi), P2(lo, hi)];
        let (ring, hole) = (square(0.0, 4.0), square(1.0, 3.0));
        let pieces = subtract_convex(&ring, &hole);
        assert!((pieces.iter().map(|p| area(p)).sum::<f64>() - 12.0).abs() < 1e-9, "16 less the hole's 4");
        // Nothing of any piece lies inside the hole, and the rest of the ring is covered.
        for (x, y) in [(2.0, 2.0), (1.5, 2.5), (2.9, 1.1)] {
            assert!(!pieces.iter().any(|p| contains(p, P2(x, y))), "({x}, {y}) is in the hole");
        }
        for (x, y) in [(0.5, 0.5), (3.5, 3.5), (2.0, 0.5), (0.5, 2.0), (3.5, 2.0), (2.0, 3.5)] {
            assert!(pieces.iter().any(|p| contains(p, P2(x, y))), "({x}, {y}) is lost");
        }
        // A hole turned the other way round cuts the same; one that is not there, or covers the ring, is nothing or everything.
        let turned: Vec<P2> = hole.iter().rev().copied().collect();
        assert!((subtract_convex(&ring, &turned).iter().map(|p| area(p)).sum::<f64>() - 12.0).abs() < 1e-9);
        assert_eq!(subtract_convex(&ring, &square(10.0, 12.0)), vec![ring.clone()]);
        assert!(subtract_convex(&ring, &square(-1.0, 5.0)).is_empty());
        // Half over the edge: what is left is the other half.
        let edge = vec![P2(2.0, -1.0), P2(6.0, -1.0), P2(6.0, 5.0), P2(2.0, 5.0)];
        assert!((subtract_convex(&ring, &edge).iter().map(|p| area(p)).sum::<f64>() - 8.0).abs() < 1e-9);
    }

    #[test]
    fn drawing_queries_treat_an_edge_and_a_strict_crossing_differently() {
        let tri = [(0., 0., 10.), (4., 0., 14.), (0., 4., 18.)];
        assert_eq!(depth_at(tri, (1., 1.)), Some(13.));
        assert_eq!(depth_at(tri, (2., 2.)), Some(16.));
        assert_eq!(depth_at(tri, (3., 3.)), None);
        assert_eq!(depth_at([tri[0]; 3], (0., 0.)), None);
        let across = |x| crossing(P2(0., 0.), P2(4., 0.), P2(x, -1.), P2(x, 1.));
        assert_eq!(across(1.), Some(0.25));
        assert_eq!(across(0.), None);
        assert_eq!(across(4.), None);
        assert_eq!(crossing(P2(0., 0.), P2(4., 0.), P2(1., 0.), P2(3., 0.)), None);
    }

    #[test]
    fn a_line_through_a_convex_hole_keeps_the_parts_outside_it() {
        let hole = [P2(1.0, 1.0), P2(3.0, 1.0), P2(3.0, 3.0), P2(1.0, 3.0)];
        let line = [P2(-2.0, 2.0), P2(6.0, 2.0)];
        assert_eq!(line_outside_convex(&line, &hole), vec![vec![P2(-2.0, 2.0), P2(1.0, 2.0)], vec![P2(3.0, 2.0), P2(6.0, 2.0)]]);
        // A line that misses it stays whole; one inside it is gone; a bend outside stays one line.
        assert_eq!(line_outside_convex(&[P2(-2.0, 5.0), P2(6.0, 5.0)], &hole), vec![vec![P2(-2.0, 5.0), P2(6.0, 5.0)]]);
        assert!(line_outside_convex(&[P2(1.5, 2.0), P2(2.5, 2.0)], &hole).is_empty());
        let bent = [P2(0.0, 0.0), P2(0.0, 5.0), P2(5.0, 5.0)];
        assert_eq!(line_outside_convex(&bent, &hole), vec![bent.to_vec()]);
        // One that ends inside the hole stops at its edge.
        assert_eq!(line_outside_convex(&[P2(-2.0, 2.0), P2(2.0, 2.0)], &hole), vec![vec![P2(-2.0, 2.0), P2(1.0, 2.0)]]);
    }

    #[test]
    fn concave_outlines_triangulate_into_their_area() {
        // An L, counter-clockwise; its inner corner can't be an ear.
        let l = [P2(0.0, 0.0), P2(4000.0, 0.0), P2(4000.0, 2000.0), P2(2000.0, 2000.0), P2(2000.0, 5000.0), P2(0.0, 5000.0)];
        let tris = triangulate(&l);
        assert_eq!(tris.len(), 4);
        let areas: Vec<f64> = tris.iter().map(|t| area(&t.map(|i| l[i]))).collect();
        assert!(areas.iter().all(|a| *a > 0.0), "{areas:?}");
        assert!((areas.iter().sum::<f64>() - area(&l)).abs() < 1e-6);
        assert!(triangulate(&l[..2]).is_empty(), "two points enclose nothing");
        // A corner given twice, as a clipped outline may, is one corner.
        let twice = [l[0], l[1], l[2], l[2], l[3], l[4], l[5], l[0]];
        let sum: f64 = triangulate(&twice).iter().map(|t| area(&t.map(|i| twice[i]))).sum();
        assert!((sum - area(&l)).abs() < 1e-6, "{sum}");
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<(P2, P2)> {
        let (a, b, c, d) = (P2(x0, y0), P2(x1, y0), P2(x1, y1), P2(x0, y1));
        vec![(a, b), (b, c), (c, d), (d, a)]
    }

    fn areas(segs: &[(P2, P2)]) -> Vec<f64> {
        let mut a: Vec<f64> = faces(segs, 1.0).iter().map(|f| area(f)).collect();
        a.sort_by(f64::total_cmp);
        a
    }

    #[test]
    fn ring_area_is_positive_counter_clockwise() {
        let ccw = [P2(0.0, 0.0), P2(4.0, 0.0), P2(4.0, 3.0), P2(0.0, 3.0)];
        assert_eq!(area(&ccw), 12.0);
        let cw: Vec<P2> = ccw.iter().rev().copied().collect();
        assert_eq!(area(&cw), -12.0);
        assert_eq!(perimeter(&ccw), 14.0);
    }

    #[test]
    fn contains_is_even_odd() {
        let sq = [P2(0.0, 0.0), P2(4.0, 0.0), P2(4.0, 4.0), P2(0.0, 4.0)];
        assert!(contains(&sq, P2(2.0, 2.0)));
        assert!(!contains(&sq, P2(5.0, 2.0)));
        assert!(!contains(&sq, P2(-1.0, 2.0)));
    }

    #[test]
    fn distance_to_a_segment_clamps_to_its_ends() {
        let (a, b) = (P2(0.0, 0.0), P2(10.0, 0.0));
        assert_eq!(dist_to_segment(P2(5.0, 3.0), a, b), 3.0);
        assert_eq!(dist_to_segment(P2(13.0, 4.0), a, b), 5.0);
    }

    #[test]
    fn lines_meet_where_they_cross_and_parallel_ones_never() {
        let hit = line_intersection(P2(0.0, 3000.0), P2(8000.0, 3000.0), P2(9000.0, 0.0), P2(9000.0, 6000.0));
        assert_eq!(hit, Some(P2(9000.0, 3000.0)), "past the ends of both");
        assert_eq!(line_intersection(P2(0.0, 0.0), P2(1.0, 0.0), P2(0.0, 1.0), P2(5.0, 1.0)), None);
    }

    #[test]
    fn a_closed_loop_has_an_inside_and_an_outside_face() {
        assert_eq!(areas(&rect(0.0, 0.0, 4000.0, 3000.0)), vec![-12e6, 12e6]);
    }

    #[test]
    fn partitions_split_rooms_at_t_junctions_and_crossings() {
        // A partition meeting the top and bottom walls mid-span (T-junctions)...
        let mut segs = rect(0.0, 0.0, 6000.0, 4000.0);
        segs.push((P2(2000.0, 0.0), P2(2000.0, 4000.0)));
        assert_eq!(areas(&segs), vec![-24e6, 8e6, 16e6]);
        // ...and one crossing it (an X-junction) that overshoots the outer walls.
        segs.push((P2(-500.0, 2000.0), P2(6500.0, 2000.0)));
        let rooms: Vec<f64> = areas(&segs).into_iter().filter(|a| *a > 0.0).collect();
        assert_eq!(rooms, vec![4e6, 4e6, 8e6, 8e6]);
    }

    #[test]
    fn a_wall_stub_inside_a_room_leaves_its_area_alone() {
        let mut segs = rect(0.0, 0.0, 4000.0, 3000.0);
        segs.push((P2(4000.0, 1500.0), P2(3000.0, 1500.0)));
        let r = region_at(&segs, P2(1000.0, 1000.0), 1.0).unwrap();
        assert_eq!(r.area(), 12e6);
    }

    #[test]
    fn rooms_take_the_smallest_loop_around_them_minus_free_standing_islands() {
        let mut segs = rect(0.0, 0.0, 10000.0, 10000.0);
        segs.extend(rect(4000.0, 4000.0, 6000.0, 6000.0)); // a shaft touching nothing
        segs.extend(rect(4500.0, 4500.0, 5500.0, 5500.0)); // a duct inside the shaft
        let hall = region_at(&segs, P2(1000.0, 1000.0), 1.0).unwrap();
        assert_eq!(hall.holes.len(), 1, "only the outermost island is a hole");
        assert_eq!(hall.area(), 96e6);
        assert_eq!(hall.perimeter(), 48000.0);
        let shaft = region_at(&segs, P2(4200.0, 4200.0), 1.0).unwrap();
        assert_eq!(shaft.area(), 3e6);
        assert!(region_at(&segs, P2(-10.0, 5.0), 1.0).is_none());
    }

    #[test]
    fn one_arrangement_answers_as_many_points_as_a_fresh_one_would() {
        let mut segs = rect(0.0, 0.0, 10000.0, 10000.0);
        segs.extend(rect(4000.0, 4000.0, 6000.0, 6000.0));
        segs.push((P2(0.0, 5000.0), P2(3000.0, 5000.0)));
        let all = faces(&segs, 1.0);
        for p in [P2(1000.0, 1000.0), P2(7000.0, 2000.0), P2(4200.0, 4200.0), P2(-10.0, 5.0)] {
            assert_eq!(region_in(&all, p, 1.0), region_at(&segs, p, 1.0), "at {p:?}");
        }
    }

    /// A selection box: dragged left to right a window, which takes what lies wholly inside it; right to left a
    /// crossing, which takes what it touches too. Its edges count as inside; what draws nothing, or isn't finite, is never
    /// taken.
    #[test]
    fn a_box_dragged_rightwards_takes_what_lies_wholly_inside_it_and_leftwards_what_it_touches_too() {
        let (a, b) = (P2(0.0, 0.0), P2(100.0, 50.0));
        let window = SelectBox::dragged(a, b);
        let crossing = SelectBox::dragged(b, a);
        assert!(!window.crossing && crossing.crossing);
        assert_eq!((window.lo, window.hi), (crossing.lo, crossing.hi), "the same box either way");
        // Upwards or downwards makes no difference: only left or right does.
        assert!(!SelectBox::dragged(P2(0.0, 50.0), P2(100.0, 0.0)).crossing);
        assert!(SelectBox::dragged(P2(100.0, 0.0), P2(0.0, 50.0)).crossing);
        let inside = [(P2(10.0, 10.0), P2(90.0, 40.0))];
        let half_out = [(P2(50.0, 25.0), P2(150.0, 25.0))];
        let through = [(P2(-50.0, 25.0), P2(150.0, 25.0))];
        let outside = [(P2(-50.0, 80.0), P2(150.0, 80.0))];
        let point = [(P2(30.0, 30.0), P2(30.0, 30.0))];
        let on_edge = [(P2(0.0, 0.0), P2(100.0, 50.0))];
        let ring = [(P2(10.0, 10.0), P2(90.0, 10.0)), (P2(90.0, 10.0), P2(90.0, 60.0))];
        for (what, pieces, by_window, by_crossing) in [
            ("inside", &inside[..], true, true),
            ("half out", &half_out[..], false, true),
            ("through it, both ends out", &through[..], false, true),
            ("outside", &outside[..], false, false),
            ("a point inside", &point[..], true, true),
            ("on its edges", &on_edge[..], true, true),
            ("a ring with one side out", &ring[..], false, true),
            ("nothing", &[][..], false, false),
        ] {
            assert_eq!((window.takes(pieces), crossing.takes(pieces)), (by_window, by_crossing), "{what}");
        }
        let lost = [(P2(f64::NAN, 10.0), P2(20.0, 20.0))];
        assert!(!window.takes(&lost) && !crossing.takes(&lost), "what isn't finite is never taken");
    }

    /// A face is touched by a box that lies inside it, that it lies inside, or that crosses its edge: Select Elements by
    /// Face's crossing box.
    #[test]
    fn a_box_touches_a_triangle_it_lies_in_holds_or_crosses_and_none_it_misses() {
        let boxed = SelectBox::dragged(P2(100.0, 50.0), P2(0.0, 0.0));
        for (what, t, touched) in [
            ("round the box, none of its edges near", [P2(-500.0, -500.0), P2(900.0, -500.0), P2(-500.0, 900.0)], true),
            ("the same, wound the other way", [P2(-500.0, -500.0), P2(-500.0, 900.0), P2(900.0, -500.0)], true),
            ("inside the box", [P2(10.0, 10.0), P2(40.0, 10.0), P2(10.0, 40.0)], true),
            ("a corner in the box", [P2(90.0, 40.0), P2(300.0, 40.0), P2(300.0, 200.0)], true),
            ("an edge across it, no corner in it", [P2(-50.0, 25.0), P2(150.0, 25.0), P2(50.0, 400.0)], true),
            ("meeting it at a corner", [P2(100.0, 50.0), P2(200.0, 50.0), P2(100.0, 150.0)], true),
            ("beside it", [P2(101.0, 0.0), P2(200.0, 0.0), P2(101.0, 50.0)], false),
            ("its sloping edge past the box's corner", [P2(110.0, 60.0), P2(200.0, 60.0), P2(200.0, -100.0)], false),
            ("of no area, its line through the box's corner", [P2(-300.0, -150.0), P2(-200.0, -100.0), P2(-100.0, -50.0)], false),
        ] {
            assert_eq!(boxed.touches(&t), touched, "{what}");
        }
        assert!(!boxed.touches(&[P2(f64::NAN, 0.0), P2(10.0, 10.0), P2(20.0, 0.0)]), "what isn't finite is never touched");
    }

    #[test]
    fn wall_ends_within_tolerance_still_close_a_room() {
        let segs = vec![
            (P2(0.0, 0.0), P2(4000.0, 0.0)),
            (P2(4000.4, 0.3), P2(4000.0, 3000.0)),
            (P2(4000.0, 3000.0), P2(0.0, 3000.0)),
            (P2(0.0, 3000.0), P2(0.2, -0.2)),
        ];
        let r = region_at(&segs, P2(2000.0, 1500.0), 1.0).unwrap();
        assert!((r.area() - 12e6).abs() < 3000.0, "{}", r.area());
    }

    fn sq(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<P2> {
        vec![P2(x0, y0), P2(x1, y0), P2(x1, y1), P2(x0, y1)]
    }

    fn circle(cx: f64, cy: f64, r: f64, n: usize) -> Vec<P2> {
        (0..n)
            .map(|i| {
                P2(
                    cx + r * (i as f64 / n as f64 * std::f64::consts::TAU).cos(),
                    cy + r * (i as f64 / n as f64 * std::f64::consts::TAU).sin(),
                )
            })
            .collect()
    }

    /// Checks what every cut must give: convex counter-clockwise pieces whose area is the footprint's less its courtyards, none holding a
    /// point of a courtyard.
    fn assert_cut(outer: &[P2], holes: &[Vec<P2>], pieces: &[Piece]) {
        let want = area(outer).abs() - holes.iter().map(|h| area(h).abs()).sum::<f64>();
        let got: f64 = pieces.iter().map(|p| area(&p.ring)).sum();
        assert!((got - want).abs() < 1e-6 * want, "{got} {want}");
        for p in pieces {
            assert!(area(&p.ring) > 0.0, "counter-clockwise");
            let n = p.ring.len();
            assert!((0..n).all(|i| (p.ring[(i + 1) % n] - p.ring[i]).cross(p.ring[(i + 2) % n] - p.ring[(i + 1) % n]) >= -1e-6), "convex");
            for h in holes {
                let c = h.iter().fold(P2(0.0, 0.0), |a, q| a + *q * (1.0 / h.len() as f64));
                assert!(!contains(&p.ring, c), "the courtyard's middle is inside a piece");
            }
        }
    }

    #[test]
    fn a_ring_with_an_opening_is_cut_into_convex_pieces_that_leave_it_open() {
        let (outer, hole) = (sq(0.0, 0.0, 7400.0, 7400.0), sq(2200.0, 2200.0, 5200.0, 5200.0));
        let pieces = split_holes(&outer, std::slice::from_ref(&hole)).unwrap();
        assert_cut(&outer, std::slice::from_ref(&hole), &pieces);
        assert!((4..=8).contains(&pieces.len()), "{}", pieces.len());
        // The edges along the footprint's own sides are not cut; the others are.
        assert!(pieces.iter().all(|p| p.cut.len() < p.ring.len()));
        assert!(pieces.iter().any(|p| !p.cut.is_empty()));
        let total_cut: f64 = pieces.iter().flat_map(|p| p.cut.iter().map(|i| p.ring[*i].dist(p.ring[(i + 1) % p.ring.len()]))).sum();
        assert!(total_cut > 0.0);
    }

    #[test]
    fn round_rings_two_openings_and_a_hole_by_a_corner_are_cut_without_losing_area() {
        let outer = circle(0.0, 0.0, 3700.0, 22);
        let hole = circle(0.0, 0.0, 1500.0, 16);
        let pieces = split_holes(&outer, std::slice::from_ref(&hole)).unwrap();
        assert_cut(&outer, &[hole], &pieces);
        assert!(pieces.len() <= MAX_PIECES);
        let two = [sq(1000.0, 1000.0, 3000.0, 3000.0), sq(5000.0, 4000.0, 8000.0, 8000.0)];
        let big = sq(0.0, 0.0, 10000.0, 10000.0);
        assert_cut(&big, &two, &split_holes(&big, &two).unwrap());
        // A courtyard against a side of the footprint is a notch, cut all the same.
        let notch = sq(0.0, 3000.0, 2000.0, 5000.0);
        assert!(
            split_holes(&big, std::slice::from_ref(&notch))
                .is_none_or(|p| (p.iter().map(|x| area(&x.ring)).sum::<f64>() - (1e8 - 4e6)).abs() < 1.0)
        );
        // No courtyard: the footprint, in the pieces it takes to make it convex.
        let plain = split_holes(&sq(0.0, 0.0, 4000.0, 3000.0), &[]).unwrap();
        assert_eq!((plain.len(), plain[0].cut.len()), (1, 0));
    }

    #[test]
    fn what_cannot_be_cut_is_none_and_never_a_panic() {
        let big = sq(0.0, 0.0, 10000.0, 10000.0);
        // Outside the footprint, across its side, inside another courtyard, as large as it, and empty.
        assert!(split_holes(&big, &[sq(20000.0, 0.0, 22000.0, 2000.0)]).is_none());
        assert!(split_holes(&big, &[sq(8000.0, 8000.0, 12000.0, 12000.0)]).is_none());
        assert!(split_holes(&big, &[sq(1000.0, 1000.0, 9000.0, 9000.0), sq(2000.0, 2000.0, 3000.0, 3000.0)]).is_none());
        assert!(split_holes(&big, std::slice::from_ref(&big)).is_none());
        assert!(split_holes(&[], &[]).is_none());
        assert!(split_holes(&big, &[vec![P2(1.0, 1.0)]]).is_none());
        for bad in [f64::NAN, f64::INFINITY, 1e300] {
            assert!(split_holes(&[P2(0.0, 0.0), P2(bad, 0.0), P2(0.0, 5.0)], &[]).is_none());
        }
        // A bow tie.
        assert!(split_holes(&[P2(0.0, 0.0), P2(10.0, 10.0), P2(10.0, 0.0), P2(0.0, 10.0)], &[]).is_none_or(|p| p.len() <= MAX_PIECES));
        // A courtyard with very many corners makes too many pieces.
        assert!(split_holes(&circle(0.0, 0.0, 50000.0, 200), &[circle(0.0, 0.0, 20000.0, 150)]).is_none_or(|p| p.len() <= MAX_PIECES));
    }
}
