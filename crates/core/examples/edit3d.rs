//! What an edit costs the 3D view on the card, off the window: the scene, its mesh and its pick hierarchy, made whole and after
//! an element is moved. `edit3d FILE ELEMENT`: a line each on standard error. The project is only read.
use std::{sync::Arc, time::Instant};

use openarchistudio_core::{
    engine::Session,
    graphics::Look,
    view3d::{Scene, gpu::Mesh},
};
use serde_json::json;

fn main() -> Result<(), String> {
    // As the program that ships works, without the tests' twins.
    openarchistudio_core::oracles::let_go();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, element] = args.as_slice() else { return Err("usage: edit3d FILE ELEMENT".into()) };
    let element = element.parse::<u64>().map_err(|e| format!("{element}: {e}"))?;
    let ms = |start: Instant| start.elapsed().as_secs_f64() * 1000.0;
    let mut s = Session::new();
    s.execute("open", &json!({ "path": file }))?;
    let look = Look::of_3d(&s.model);
    let meshed = |what: &str, scene: &Scene| -> Result<Mesh, String> {
        let start = Instant::now();
        let mesh = Mesh::new(scene, &look)?;
        eprintln!("{what}: mesh {:.0} ms", ms(start));
        let start = Instant::now();
        mesh.prepare_picking_cancellable(&|| false);
        eprintln!("{what}: pick hierarchy {:.0} ms", ms(start));
        Ok(mesh)
    };
    let mut before = Arc::clone(&s.model);
    let start = Instant::now();
    let scene = Scene::for_look_cancellable(&before, &look, &|| false).ok_or("cancelled")?;
    eprintln!("whole: scene {:.0} ms, {} triangles", ms(start), scene.tris.len());
    let _mesh = meshed("whole", &scene)?;
    let mut scene = scene;
    for (what, by) in [("moved", 100), ("back", -100)] {
        s.execute("move", &json!({ "ids": [element], "by": [by, 0] }))?;
        let after = Arc::clone(&s.model);
        let start = Instant::now();
        let next = scene.update_for_look_cancellable(&before, &after, &look, &|| false).ok_or("cancelled")?;
        eprintln!("{what}: scene brought up to date {:.0} ms", ms(start));
        meshed(what, &next)?;
        (scene, before) = (next, after);
    }
    Ok(())
}
