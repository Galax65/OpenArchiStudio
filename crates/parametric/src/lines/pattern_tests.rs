use crate::render::Prim;
use crate::render::Rgb;

#[test]
fn text_rotates_with_the_curve_and_offset_count_is_bounded_and_symmetric() {
    use super::{LinePattern, Segment};
    let ink = Rgb(0, 0, 0);
    let p = LinePattern::paper(vec![Segment::Text { length: 12.0, size: 2.0, text: "Gas".into() }]);
    let vertical = p.draw(&[(100.0, 0.0), (100.0, 120.0)], 10.0, 2.0, ink);
    let points: Vec<_> = vertical.iter().flat_map(Prim::points).collect();
    let (lo, hi) = points
        .iter()
        .fold(((f32::MAX, f32::MAX), (f32::MIN, f32::MIN)), |(lo, hi), &(x, y)| ((lo.0.min(x), lo.1.min(y)), (hi.0.max(x), hi.1.max(y))));
    assert!(hi.1 - lo.1 > hi.0 - lo.0, "glyphs rotate along a vertical tangent");
    assert!(lo.0 < 100.0 && hi.0 > 100.0, "cap-height midpoint sits on the axis");
    for count in [2, 9] {
        let p = LinePattern::paper(vec![Segment::Offset { length: 10.0, count, distance: 0.5 }]);
        let lines = p.draw(&[(0.0, 100.0), (100.0, 100.0)], 10.0, 2.0, ink);
        assert_eq!(lines.len(), count as usize);
        let ys: Vec<_> = lines.iter().map(|p| p.points()[0].1).collect();
        assert_eq!((ys[0] + ys[ys.len() - 1]) * 0.5, 100.0);
        assert!(ys.windows(2).all(|w| (w[1] - w[0] - 5.0).abs() < 1e-5));
    }
    assert!(LinePattern::paper(vec![Segment::Space(0.1)]).draw(&[(0.0, 0.0), (1e8, 0.0)], 0.01, 2.0, ink).is_empty());
    assert_eq!(p.draw(&[(0.0, 0.0), (1e8, 0.0)], 1.0, 2.0, ink).len(), 1, "extreme density has bounded output");
}

#[test]
fn offsets_stay_parallel_on_both_sides_of_a_polyline_corner() {
    use super::{LinePattern, Segment};
    let p = LinePattern::paper(vec![Segment::Offset { length: 20.0, count: 2, distance: 1.0 }]);
    let out = p.draw(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)], 10.0, 2.0, Rgb(0, 0, 0));
    assert_eq!(out.len(), 2);
    for prim in out {
        let points = prim.points();
        assert_eq!(points.len(), 3);
        assert!((points[0].1 - points[1].1).abs() < 1e-5, "first side stays horizontal");
        assert!((points[1].0 - points[2].0).abs() < 1e-5, "second side stays vertical");
    }
    let p = LinePattern::paper(vec![Segment::Offset { length: 40.0, count: 2, distance: 1.0 }]);
    let out = p.draw(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0), (0.0, 0.0)], 10.0, 2.0, Rgb(0, 0, 0));
    for prim in out {
        let points = prim.points();
        assert_eq!(points.first(), points.last(), "closed offsets meet at their seam");
    }
}
