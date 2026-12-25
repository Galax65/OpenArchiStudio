//! Temporary Hide, Isolate, Reset and Reveal through the app with no window: what a view draws changes,
//! the project does not.

use std::sync::Arc;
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

fn drawn(app: &App, ids: &[u64]) -> usize {
    app.drawing.as_ref().map_or(0, |d| d.owners.iter().flatten().filter(|o| ids.contains(o)).count())
}

/// Everything the plan draws that has an owner.
fn drawn_all(app: &App) -> usize {
    app.drawing.as_ref().map_or(0, |d| d.owners.iter().flatten().count())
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

fn rgba(app: &App) -> Vec<u8> {
    app.orbit.frame.as_ref().map(|f| f.image.rgba.clone()).expect("a picture")
}

#[test]
fn hide_element_hides_the_selected_wall_for_now_and_reset_brings_it_back_and_the_project_is_never_touched() {
    let mut app = App::sample();
    let (all, model) = (walls(&app), Arc::clone(&app.session.model));
    let first = all[0];
    assert!(drawn(&app, &[first]) > 0 && !app.tempview_active());
    app.select(vec![first]);
    desktop(&mut app, "Temporary Hide Element");
    assert!(app.selection.is_empty(), "the selection goes with it: {:?}", app.message);
    assert_eq!(drawn(&app, &[first]), 0, "hidden in this view");
    assert!(drawn(&app, &all[1..]) > 0, "the other walls are still drawn");
    assert!(app.tempview_active());
    assert!(Arc::ptr_eq(&app.session.model, &model), "no command ran: nothing is the project's, saved or undone");
    desktop(&mut app, "Reset Temporary Hide/Isolate");
    assert!(drawn(&app, &[first]) > 0 && !app.tempview_active(), "reset: it is back");
}

#[test]
fn hide_category_hides_the_whole_category_and_the_isolates_leave_the_rest_out() {
    let mut app = App::sample();
    let all = walls(&app);
    let everything = drawn_all(&app);
    app.select(vec![all[0]]);
    desktop(&mut app, "Temporary Hide Category");
    assert_eq!(drawn(&app, &all), 0, "every wall goes with the category");
    desktop(&mut app, "Reset Temporary Hide/Isolate");

    app.select(vec![all[0]]);
    desktop(&mut app, "Temporary Isolate Element");
    assert!(drawn(&app, &[all[0]]) > 0, "what was isolated stays");
    assert_eq!(drawn(&app, &all[1..]), 0, "the other walls go");
    desktop(&mut app, "Reset Temporary Hide/Isolate");

    app.select(vec![all[0]]);
    desktop(&mut app, "Temporary Isolate Category");
    assert!(drawn(&app, &all) > 0, "the walls stay");
    assert!(drawn_all(&app) < everything, "and the rest of what the plan draws goes");
    desktop(&mut app, "Reset Temporary Hide/Isolate");
    assert_eq!(drawn_all(&app), everything, "all of it is back");
}

#[test]
fn reveal_draws_what_the_view_hides_for_good_and_again_hides_it() {
    let mut app = App::sample();
    let first = walls(&app)[0];
    app.select(vec![first]);
    desktop(&mut app, "Hide Element");
    assert_eq!(drawn(&app, &[first]), 0, "hidden for good");
    desktop(&mut app, "Reveal Hidden Elements");
    assert!(drawn(&app, &[first]) > 0 && app.tempview_active(), "revealed");
    desktop(&mut app, "Reveal Hidden Elements");
    assert!(drawn(&app, &[first]) == 0 && !app.tempview_active(), "hidden again, and the view is as the project says");
}

#[test]
fn with_nothing_selected_or_in_a_schedule_it_says_so_and_changes_nothing() {
    let mut app = App::sample();
    let before = drawn_all(&app);
    for label in ["Temporary Hide Element", "Temporary Hide Category", "Temporary Isolate Element", "Temporary Isolate Category"] {
        app.message = None;
        desktop(&mut app, label);
        assert!(app.message.as_deref().is_some_and(|m| m.contains("select")), "{label}: {:?}", app.message);
    }
    assert!(!app.tempview_active() && drawn_all(&app) == before);
    assert!(app.open_view(ViewKind::Schedule("room")));
    app.message = None;
    desktop(&mut app, "Reveal Hidden Elements");
    assert!(app.message.as_deref().is_some_and(|m| m.contains("no graphics")), "{:?}", app.message);
    assert!(!app.tempview_active());
}

#[test]
fn what_a_view_hides_for_now_is_that_views_and_is_kept_while_another_is_shown() {
    let mut app = App::sample();
    let (level, first) = (app.level.expect("a level"), walls(&app)[0]);
    app.select(vec![first]);
    desktop(&mut app, "Temporary Hide Element");
    assert!(app.open_view(ViewKind::View3D(None)));
    assert!(!app.tempview_active(), "the 3D view is as the project says");
    assert!(app.open_view(ViewKind::Plan(level)));
    assert!(app.tempview_active() && drawn(&app, &[first]) == 0, "the plan still hides it when it is shown again");
}

#[test]
fn the_3d_view_is_drawn_from_what_it_hides_for_now() {
    let mut app = App::sample();
    let first = walls(&app)[0];
    assert!(app.open_view(ViewKind::View3D(None)));
    wait_after(&mut app, 0);
    app.select(vec![first]);
    let revision = app.orbit.revision;
    wait_after(&mut app, revision);
    let selected = rgba(&app);
    let revision = app.orbit.revision;
    // The category, so what goes is a great part of the picture wherever the camera stands, not one wall it may not see.
    desktop(&mut app, "Temporary Hide Category");
    wait_after(&mut app, revision);
    assert_ne!(rgba(&app), selected, "the walls are out of the picture");
    let drawn_from = |app: &App| app.orbit.frame.as_ref().map(|f| std::sync::Arc::ptr_eq(&f.request.model, &app.session.model));
    assert_eq!(drawn_from(&app), Some(false), "it is made from the copy of the model, not the project's");
    let hidden = rgba(&app);
    let revision = app.orbit.revision;
    desktop(&mut app, "Reset Temporary Hide/Isolate");
    wait_after(&mut app, revision);
    assert_ne!(rgba(&app), hidden, "and back in it");
    assert_eq!(drawn_from(&app), Some(true), "from the project's own model again");
}

#[test]
fn a_project_that_replaces_this_one_starts_with_nothing_hidden_for_now() {
    let mut app = App::sample();
    let first = walls(&app)[0];
    app.select(vec![first]);
    desktop(&mut app, "Temporary Hide Element");
    assert!(app.tempview_active() && drawn(&app, &[first]) == 0);
    assert!(app.start_sample(), "{:?}", app.message);
    assert!(!app.tempview_active(), "the ids begin again at 100000 in every project");
    assert!(drawn(&app, &[walls(&app)[0]]) > 0, "the new project's walls are all drawn");
}

#[test]
fn opening_a_project_draws_it_once_and_without_what_the_last_one_hid_for_now() {
    let dir = std::env::temp_dir().join(format!("openarchistudio-rune-open-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let file = dir.join("house.arch");
    let mut app = App::sample();
    assert!(app.save_as(file.clone()), "{:?}", app.message);
    let first = walls(&app)[0];
    app.select(vec![first]);
    desktop(&mut app, "Temporary Hide Element");
    assert!(app.tempview_active() && drawn(&app, &[first]) == 0);
    let before = app.revision;
    assert!(app.open_path(file), "{:?}", app.message);
    assert_eq!(app.revision, before + 1, "drawn once, after what the old project hid for now was forgotten");
    assert!(!app.tempview_active() && drawn(&app, &[walls(&app)[0]]) > 0, "all of the new project's walls are drawn");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn hide_element_and_hide_category_hide_a_selected_camera_as_they_hide_a_wall() {
    let mut app = App::sample();
    assert!(app.run("camera", &serde_json::json!({"eye": [2000, 2000, 1600], "target": [5000, 3000, 1200]})), "{:?}", app.message);
    let camera = app.session.model.elements.iter().find_map(|(id, e)| matches!(e, Element::View3D(v) if v.camera.is_some()).then_some(*id));
    let camera = camera.expect("a camera");
    assert!(drawn(&app, &[camera]) > 0, "its mark is on the plan");
    for label in ["Temporary Hide Element", "Temporary Hide Category"] {
        app.select(vec![camera]);
        desktop(&mut app, label);
        assert_eq!(drawn(&app, &[camera]), 0, "{label}: hidden for now: {:?}", app.message);
        desktop(&mut app, "Reset Temporary Hide/Isolate");
        assert!(drawn(&app, &[camera]) > 0, "{label}: reset, it is back");
    }
}
