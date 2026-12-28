//! What editing the ground costs, off the window: a survey of so many points made, one of them raised and moved, and what the
//! window asks of its shape while the cursor moves. `terrain [POINTS]`: a line each on standard error.
use std::time::Instant;

use openarchistudio_core::{
    engine::Session,
    geom::P2,
    view3d::{AZIMUTH, ELEVATION, Scene, ShapePicks},
};
use serde_json::json;

fn main() -> Result<(), String> {
    // As the program that ships works, without the tests' twins.
    openarchistudio_core::oracles::let_go();
    let points: usize = std::env::args().nth(1).map_or(Ok(1900), |n| n.parse().map_err(|e| format!("{n}: {e}")))?;
    let side = (points as f64).sqrt().ceil() as usize;
    let (mut made, mut survey) = (Vec::new(), Vec::new());
    for i in 0..side {
        for j in 0..side {
            // Off the grid, as a surveyor walks, on ground that rolls.
            let (x, y) = (1000.0 + i as f64 * 1000.0 + (j * 37 % 400) as f64, 1000.0 + j as f64 * 1000.0 + (i * 53 % 400) as f64);
            let z = 1500.0 * (x / 17_000.0).sin() + 1200.0 * (y / 23_000.0).cos();
            made.push(json!({"at": [x, y], "z": z.round()}));
            survey.push(json!([x, y, z.round()]));
        }
    }
    let wide = (side + 2) as f64 * 1000.0;
    let mut s = Session::new();
    let mut timed = |what: &str, f: &mut dyn FnMut(&mut Session) -> Result<(), String>| {
        let start = Instant::now();
        f(&mut s)?;
        eprintln!("{what}: {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
        Ok::<(), String>(())
    };
    let mut id = 0;
    timed(&format!("a ground of {} points made", made.len()), &mut |s| {
        let outline = json!([[0, 0], [wide, 0], [wide, wide], [0, wide]]);
        id = s.execute("toposolid", &json!({"boundary": outline, "points": survey}))?["id"].as_u64().ok_or("no id")?;
        Ok(())
    })?;
    let mut before = None;
    let mut scene = None;
    timed("its 3D scene", &mut |s| {
        before = Some(std::sync::Arc::clone(&s.model));
        scene = Some(Scene::new(&s.model));
        Ok(())
    })?;
    timed("its contours", &mut |s| s.execute("contours", &json!({"id": id})).map(|_| ()))?;
    for (what, by) in [("a point raised", 100.0), ("the point lowered", 0.0)] {
        if let Some(p) = made.get_mut(points / 2) {
            p["z"] = json!(by);
        }
        timed(what, &mut |s| s.execute("edit_shape", &json!({"id": id, "points": made})).map(|_| ()))?;
        timed("  the scene brought up to date", &mut |s| {
            let (Some(from), Some(last)) = (&before, &scene) else { return Err("no scene".into()) };
            let next = last.update(from, &s.model);
            (before, scene) = (Some(std::sync::Arc::clone(&s.model)), Some(next));
            Ok(())
        })?;
    }
    let cam = scene.as_ref().ok_or("no scene")?.fit(AZIMUTH, ELEVATION, 1200, 800);
    let mut picks = ShapePicks::default();
    timed("after an edit: what can be picked and marked", &mut |s| {
        picks = ShapePicks::of(&s.model, &s.model.shapeable(id)?);
        Ok(())
    })?;
    timed("a frame: the point under the cursor in 3D", &mut |_| {
        std::hint::black_box(picks.in_3d(&cam, (600.0, 400.0), 1.0));
        Ok(())
    })?;
    timed("a frame: the point under the cursor in a plan", &mut |_| {
        std::hint::black_box(picks.in_plan(P2(wide / 2.0, wide / 2.0), 50.0));
        Ok(())
    })?;
    timed("a frame: one height written", &mut |s| {
        let f = s.model.shapeable(id)?;
        std::hint::black_box(s.model.shape_tops(&f)(P2(wide / 2.0, wide / 2.0)));
        Ok(())
    })?;
    Ok(())
}
