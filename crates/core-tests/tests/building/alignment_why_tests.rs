use openarchistudio_core::alignment::*;
use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::ids::Id;

/// A slanted wall, a level, and the service over them: what a line drawn beside it borrows.
fn beside_a_slanted_wall() -> (Session, Id) {
    let mut s = Session::new();
    s.script(r#"wall {"points": [[0, 0], [4000, 2309]]}"#).unwrap();
    let level = s.model.levels()[0].0;
    (s, level)
}

/// A guide the cursor is near runs through the point being drawn from, parallel to the wall beside
/// it: Plasticity's `Parallel`, the direction taken and made exact.
#[test]
fn a_line_borrows_the_direction_of_the_wall_beside_it() {
    let (s, level) = beside_a_slanted_wall();
    let config = AlignmentConfig::default();
    let service = AlignmentGuideService::from_model(&s.model, level, config);
    let start = P2(0.0, 2000.0);
    let along = P2(4000.0, 2309.0) * (1.0 / P2(4000.0, 2309.0).length());
    // A thousand millimetres out along the wall's direction, 7 mm off it.
    let cursor = start + along * 1000.0 + P2(-along.1, along.0) * 7.0;

    let found = service.find_alignments(cursor, Some(start), 80.0);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(matches!(found[0].axis, AlignmentAxis::Inferred { of: Inference::Parallel, .. }), "{found:?}");
    assert!(found[0].axis.direction().cross(along).abs() < 1e-9, "the wall's own direction");
    assert_eq!(found[0].reference_point, start, "through the point being drawn from");
    assert!(found[0].snapped_point.dist(cursor) <= 80.0, "on the guide");
    assert!((found[0].snapped_point - start).cross(along).abs() < 1e-3, "the snapped point is on it");
}

/// Square to the line beside it, the same guide turned by ninety degrees.
#[test]
fn a_line_borrows_the_direction_square_to_the_wall_beside_it() {
    let (s, level) = beside_a_slanted_wall();
    let config = AlignmentConfig::default();
    let service = AlignmentGuideService::from_model(&s.model, level, config);
    let start = P2(0.0, 2000.0);
    let along = P2(4000.0, 2309.0) * (1.0 / P2(4000.0, 2309.0).length());
    let square = P2(-along.1, along.0);
    let cursor = start + square * 1000.0 + along * 7.0;

    let found = service.find_alignments(cursor, Some(start), 80.0);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(matches!(found[0].axis, AlignmentAxis::Inferred { of: Inference::Perpendicular, .. }), "{found:?}");
    assert!(found[0].snapped_point.dist(cursor) <= 80.0);
    assert!((found[0].snapped_point - start).dot(along).abs() < 1e-3, "square to the wall, through the start");
}

/// A borrowed direction and an axis guide crossing: the point is where they meet, as Plasticity's
/// `Intersection, Parallel` locks both degrees of freedom at once.
#[test]
fn a_borrowed_direction_crosses_an_axis_guide_where_the_two_meet() {
    let mut s = Session::new();
    s.script(r#"wall {"points": [[0, 0], [4000, 2309]]}"#).unwrap();
    s.script(r#"wall {"points": [[1000, 6000], [1000, 7000]]}"#).unwrap();
    let level = s.model.levels()[0].0;
    let config = AlignmentConfig::default();
    let service = AlignmentGuideService::from_model(&s.model, level, config);
    let start = P2(0.0, 2000.0);
    // Near the vertical wall's end (x = 1000) and near the slanted wall's parallel through `start`.
    let cursor = P2(1005.0, 2580.0);

    let found = service.find_alignments(cursor, Some(start), 80.0);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].axis, AlignmentAxis::X);
    assert!(matches!(found[1].axis, AlignmentAxis::Inferred { of: Inference::Parallel, .. }), "{found:?}");
    assert_eq!(found[0].snapped_point, found[1].snapped_point, "one point, both guides");
    assert!((found[0].snapped_point.0 - 1000.0).abs() < 1e-3, "on the vertical guide");
    assert!((found[0].snapped_point.1 - 2577.35).abs() < 0.1, "and on the borrowed one");
}

/// A detail line is something to line up with, as a wall is: its ends and the direction it runs.
#[test]
fn a_detail_line_is_something_to_line_up_with() {
    let mut s = Session::new();
    s.script(r#"detail_line {"points": [[0, 0], [4000, 2309]]}"#).unwrap();
    let level = s.model.levels()[0].0;
    let config = AlignmentConfig::default();
    let service = AlignmentGuideService::from_model(&s.model, level, config);

    // Its far end's x, as a vertical guide.
    let found = service.find_alignments(P2(4005.0, 1000.0), None, 80.0);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].axis, AlignmentAxis::X);
    assert!((found[0].snapped_point.0 - 4000.0).abs() < 1e-3);

    // And its direction, borrowed for a line drawn from elsewhere.
    let start = P2(0.0, 3000.0);
    let along = P2(4000.0, 2309.0) * (1.0 / P2(4000.0, 2309.0).length());
    let cursor = start + along * 1000.0 + P2(-along.1, along.0) * 7.0;
    let found = service.find_alignments(cursor, Some(start), 80.0);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(matches!(found[0].axis, AlignmentAxis::Inferred { of: Inference::Parallel, .. }), "{found:?}");
}

/// Every direction is within tolerance of a cursor still on its start point, so none is borrowed.
#[test]
fn a_guide_is_not_borrowed_at_the_point_it_starts_from() {
    let (s, level) = beside_a_slanted_wall();
    let config = AlignmentConfig::default();
    let service = AlignmentGuideService::from_model(&s.model, level, config);
    let start = P2(1234.0, 2000.0);

    assert!(service.find_alignments(start, Some(start), 80.0).is_empty(), "on the start point");
    assert!(service.find_alignments(start + P2(5.0, 0.0), Some(start), 80.0).is_empty(), "a hair off it");
}

/// A crossing further from the cursor than half again the tolerance is no point it is choosing:
/// two guides a few degrees apart would otherwise meet far away and fling it there.
#[test]
fn a_crossing_too_far_from_the_cursor_is_not_taken() {
    let mut s = Session::new();
    s.script(r#"wall {"points": [[0, 0], [0, 100]]}"#).unwrap();
    s.script(r#"wall {"points": [[1000, 0], [1174, 985]]}"#).unwrap();
    let level = s.model.levels()[0].0;
    let config = AlignmentConfig::default();
    let service = AlignmentGuideService::from_model(&s.model, level, config);
    // The vertical guide is x = 0; the borrowed one crosses it at (0, -567). The cursor is on the
    // first and 24 mm off the second, 136 mm from where they meet: inside 2 × tolerance, past 1.5.
    let start = P2(100.0, 0.0);
    let found = service.find_alignments(P2(0.0, -431.0), Some(start), 80.0);

    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].axis, AlignmentAxis::X);
    assert_eq!(found[0].snapped_point, P2(0.0, -431.0), "the cursor's own point, not the far crossing");
}

/// A direction a wall does not run in is not borrowed: no jump onto a line the cursor is nowhere near.
#[test]
fn a_direction_no_line_runs_in_is_not_borrowed() {
    let (s, level) = beside_a_slanted_wall();
    let config = AlignmentConfig::default();
    let service = AlignmentGuideService::from_model(&s.model, level, config);
    let start = P2(0.0, 2000.0);
    let sixty = 60.0_f64.to_radians();
    let cursor = start + P2(sixty.cos(), sixty.sin()) * 1000.0;

    assert!(service.find_alignments(cursor, Some(start), 80.0).is_empty());
}

/// Nothing the drawing never touched gives a guide: the local context never walks the model.
#[test]
fn a_model_of_other_walls_casts_nothing() {
    let mut s = Session::new();
    s.script(r#"wall {"points": [[0, 0], [9000, 9000]]}"#).unwrap();
    let service = AlignmentGuideService::from_context(&GuideContext::default(), AlignmentConfig::default());
    let found = service.find_alignments(P2(2000.0, 8000.0), Some(P2(0.0, 0.0)), 80.0);
    assert!(found.is_empty(), "{found:?}");
}

/// An alignment says which wall it lines up with, so the window can say why a point snapped.
#[test]
fn an_alignment_names_the_wall_it_lines_up_with() {
    let mut s = Session::new();
    s.script(r#"wall {"points": [[0, 0], [5000, 0]]}"#).unwrap();
    let wall = s.model.elements.iter().find(|(_, e)| e.category() == "wall").map(|(id, _)| *id).unwrap();
    let level = s.model.levels()[0].0;
    let config = AlignmentConfig { enabled: true, endpoints: true, midpoints: true, faces: true, intersections: true };
    let service = AlignmentGuideService::from_model(&s.model, level, config);
    let found = service.find_alignments(P2(5005.0, 3000.0), Some(P2(0.0, 3000.0)), 50.0);
    assert!(found.first().is_some_and(|a| a.wall_id == Some(wall)), "{found:?}");
}
