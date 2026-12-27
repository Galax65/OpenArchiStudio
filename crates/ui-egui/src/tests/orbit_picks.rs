//! Picks near the pointer in the 3D view: what a pointer that only moves waits for. The behaviour and its first test are
//! BIMCraft's (MIT, commit 2578c5c18048), adapted to how this view picks: by an element's corner, else by what a pixel shows.
use super::*;
use std::sync::Arc;

#[test]
fn a_pointer_moving_over_a_big_model_never_makes_the_window_wait_for_what_picks_look_through() {
    let mut h = app(r#"wall {"points": [[0,0],[5000,0]]}"#);
    // Far off to the side, more triangles than the view looks through whole for a pick near the pointer.
    let many: Vec<[i32; 2]> = (0..450).map(|i| [100_000 + i * 2_000, 60_000 + i % 2 * 3_000]).collect();
    h.state_mut().session.execute("wall", &json!({"points": many})).unwrap();
    h.run();
    press(&mut h, "Default 3D View");
    h.run();
    let c = h.state().orbit.camera.unwrap();
    h.state_mut().orbit.camera = Some(openarchistudio_core::view3d::Camera {
        azimuth: -90.,
        elevation: 0.,
        target: [2500., 0., 1500.],
        scale: 0.1,
        lens: None,
        ..c
    });
    h.run();
    let wall = ids(&h, "wall")[0];
    let hover = crate::orbit::rgb(crate::style::canvas_pal().hover);
    // As after an edit: the scene is in the view, and the thread beside it has not made what picks look through yet.
    let model = Arc::clone(&h.state().session.model);
    let scene = Arc::new(openarchistudio_core::view3d::Scene::new(&model));
    assert!(!scene.picks_ready(), "a scene big enough to need it, just made");
    h.state_mut().orbit.scene = Some((model, Arc::clone(&scene)));
    // It asks for another frame until that is made: frames are counted here, not run until it is still.
    h.run_steps(3);
    h.hover_at(h.state().screen3([2500., 0., 1500.]));
    h.run_steps(3);
    let tints = h.state().orbit.tints_shown();
    assert!(tints.contains(&(wall, hover)), "what the pixel shows is lit meanwhile: {tints:?}");
    // Beside the wall's top corner, where the pixel shows the paper.
    let (_, top) = scene.boxes(&std::collections::HashSet::from([wall]))[&wall];
    let beside = h.state().screen3([top[0], 0., top[2]]) + vec2(4.0, -4.0);
    h.hover_at(beside);
    h.run_steps(3);
    assert!(!h.state().orbit.tints_shown().contains(&(wall, hover)));
    h.key_press(Key::Tab);
    h.run_steps(3);
    assert!(!scene.picks_ready(), "neither the pointer nor Tab made it");
    // Once it is made, the wall is lit by the corner near the pointer. A move lets go of what Tab went through.
    scene.ready_for_picks();
    h.hover_at(beside + vec2(60.0, -60.0));
    h.run();
    h.hover_at(beside);
    h.run();
    h.run();
    let tints = h.state().orbit.tints_shown();
    assert!(tints.contains(&(wall, hover)), "{tints:?}");
}
