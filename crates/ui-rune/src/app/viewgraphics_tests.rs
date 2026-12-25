//! Wireframe, Hidden Line, Shaded, Hide Element and Hide Category through the app with no window.

use std::time::{Duration, Instant};

use openarchistudio_core::model::Element;

use crate::app::App;
use crate::keys::Target;
use crate::views::ViewKind;

fn desktop(app: &mut App, label: &'static str) {
    app.run_target(Target::Desktop(label));
}

fn walls(app: &App) -> Vec<u64> {
    app.session.model.elements.iter().filter_map(|(id, e)| matches!(e, Element::Wall(_)).then_some(*id)).collect()
}

fn drawn_walls(app: &App, ids: &[u64]) -> usize {
    app.drawing.as_ref().map_or(0, |d| d.owners.iter().flatten().filter(|o| ids.contains(o)).count())
}

/// Waits for a picture newer than `revision` of the 3D view.
fn wait_after(app: &mut App, revision: u64) {
    let deadline = Instant::now() + Duration::from_secs(120);
    while app.orbit.revision <= revision || app.orbit.frame.is_none() {
        app.poll_views();
        assert!(Instant::now() < deadline, "the 3D view did not answer");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn hide_element_hides_the_selected_one_in_the_plan_and_hide_category_its_whole_category() {
    let mut app = App::sample();
    let all = walls(&app);
    let first = all[0];
    assert!(drawn_walls(&app, &[first]) > 0, "the wall is drawn to begin with");
    app.select(vec![first]);
    desktop(&mut app, "Hide Element");
    assert!(app.selection.is_empty(), "{:?}", app.message);
    assert_eq!(drawn_walls(&app, &[first]), 0, "hidden in this view");
    assert!(drawn_walls(&app, &all) > 0, "the other walls are still drawn");
    app.select(vec![all[1]]);
    desktop(&mut app, "Hide Category");
    assert_eq!(drawn_walls(&app, &all), 0, "every wall is hidden in this view");
    assert!(app.session.model.elements.get(first).is_some(), "hidden is not deleted");
}

#[test]
fn hiding_with_nothing_selected_or_in_a_schedule_says_so_and_changes_nothing() {
    let mut app = App::sample();
    let before = drawn_walls(&app, &walls(&app));
    desktop(&mut app, "Hide Element");
    assert!(app.message.is_some() && drawn_walls(&app, &walls(&app)) == before);
    assert!(app.open_view(ViewKind::Schedule("room")));
    app.message = None;
    desktop(&mut app, "Hide Category");
    assert!(app.message.as_deref().is_some_and(|m| m.contains("no graphics")), "{:?}", app.message);
}

#[test]
fn wireframe_and_shaded_set_the_visual_style_of_the_3d_view_and_the_picture_changes() {
    let mut app = App::sample();
    assert!(app.open_view(ViewKind::View3D(None)));
    wait_after(&mut app, 0);
    let shaded = app.orbit.frame.as_ref().map(|f| f.image.rgba.clone()).expect("a picture");
    let revision = app.orbit.revision;
    desktop(&mut app, "Wireframe");
    assert!(app.message.is_none(), "{:?}", app.message);
    wait_after(&mut app, revision);
    let wire = app.orbit.frame.as_ref().map(|f| f.image.rgba.clone()).expect("a picture");
    assert_ne!(wire, shaded, "a wireframe is not the shaded picture");
    let revision = app.orbit.revision;
    desktop(&mut app, "Shaded");
    wait_after(&mut app, revision);
    assert_ne!(app.orbit.frame.as_ref().map(|f| f.image.rgba.clone()), Some(wire), "Shaded is not the wireframe");
}

#[test]
fn a_visual_style_in_a_plan_says_the_3d_view_has_them() {
    let mut app = App::sample();
    desktop(&mut app, "Hidden Line");
    assert!(app.message.as_deref().is_some_and(|m| m.contains("3D view")), "{:?}", app.message);
}
