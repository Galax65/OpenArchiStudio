//! Timed editing operations on the synthetic office tower and a survey.
//! An optional native project replaces the tower for the selection and copy steps.
use openarchistudio_core::{
    clipboard,
    engine::Session,
    geom::P2,
    graphics::Look,
    model::Element,
    triangulation,
    view3d::{AZIMUTH, ELEVATION, Scene, Tri},
};
use serde_json::json;
use std::{hint::black_box, time::Instant};

fn measure<T>(name: &str, count: usize, mut run: impl FnMut(usize) -> T) -> T {
    let mut samples = Vec::new();
    let mut one = |i| {
        let start = Instant::now();
        let value = black_box(run(i));
        samples.push(start.elapsed().as_secs_f64() * 1000.);
        value
    };
    for i in 0..count - 1 {
        one(i);
    }
    let result = one(count - 1);
    samples.sort_by(f64::total_cmp);
    println!("{name} median_ms={:.4} p95_ms={:.4} n={count}", samples[count / 2], samples[(count * 95).div_ceil(100) - 1]);
    result
}

fn main() -> Result<(), String> {
    openarchistudio_core::oracles::let_go();
    let mut s = Session::new();
    let path = std::env::args().nth(1);
    if let Some(ref path) = path {
        s.execute("open", &json!({"path":path}))?;
    } else {
        s.execute("highrise", &json!({"storeys":20}))?;
    }
    let m = &s.model;
    let _ = m.lookup();
    let id = m.elements.iter().find_map(|(&id, e)| matches!(e, Element::Wall(w) if w.arc==0.).then_some(id)).ok_or("no straight wall")?;
    let sheets: Vec<_> = m.elements.iter().filter_map(|(&id, e)| matches!(e, Element::Sheet(_)).then_some(id)).take(4).collect();
    println!("elements={} wall={id} sheets={sheets:?}", m.elements.len());
    let sides = measure("dimensions", 51, |_| m.wall_clearances(id));
    println!("distances={:?}", sides.map(|s| s.map(|x| x.distance)));
    let copied = measure("copy", 7, |_| clipboard::copy(m, &[id], None))?;
    println!("copied={} bytes={}", copied.count, copied.text.len());
    let look = Look::of_3d(m);
    let scene = if path.is_some() {
        Scene::for_look_cancellable(m, &look, &|| false).ok_or("no scene")?
    } else {
        // Scramble the order in a single large mesh without moving its vertices.
        let triangles = (0..65536)
            .map(|i| {
                let k = (i * 7919) % 65536;
                let (x, y) = ((k % 256) as f64 * 100., (k / 256) as f64 * 100.);
                Tri { owner: id, p: [[x, y, 0.], [x + 99., y, 0.], [x, y + 99., 0.]], ..Default::default() }
            })
            .collect();
        Scene::bare(triangles)
    };
    let cam = scene.fit(AZIMUTH, ELEVATION, 1200, 800);
    measure("index", 1, |_| scene.ready_for_picks());
    let mut hits = 0;
    measure("pick", 101, |i| {
        let hit = scene.hit(&cam, (450. + i as f64 * 3., 400. + (i % 13) as f64), &look);
        hits += usize::from(hit.is_some());
        hit
    });
    println!("triangles={} hits={hits}", scene.tris.len());
    if path.is_some() {
        return Ok(());
    }
    let boundary = [P2(0., 0.), P2(90000., 0.), P2(90000., 90000.), P2(0., 90000.)];
    let points: Vec<_> = (0..6400).map(|i| P2(1000. + (i % 80) as f64 * 1000., 1000. + (i / 80) as f64 * 1000.)).collect();
    let mesh = measure("grid", 5, |_| triangulation::constrained(&boundary, &[], &points, &[]))?;
    println!("grid_triangles={}", mesh.triangles.len());
    let survey: Vec<_> = (0..1936)
        .map(|i| {
            let x = 1000. + (i % 44) as f64 * 1000. + (i * 37 % 381) as f64;
            let y = 1000. + (i / 44) as f64 * 1000. + (i * 71 % 347) as f64;
            [x, y, (1500. * (x / 17000.).sin() + 1200. * (y / 23000.).cos()).round()]
        })
        .collect();
    let mut ground = Session::new();
    let id = ground.execute("toposolid", &json!({"boundary":[[0,0],[46000,0],[46000,46000],[0,46000]],"points":survey}))?["id"]
        .as_u64()
        .ok_or("ground")?;
    let m = &ground.model;
    let f = m.shapeable(id)?;
    let from = f.shape.points[990].at;
    let _ = m.shape_creases(&f);
    let lines = measure("drag", 13, |i| {
        let mut held = f.clone();
        held.shape = f.shape.moved(from, P2(from.0 + 25. + i as f64 * 7., from.1 + 50.));
        m.preview_creases(&f, &held)
    });
    println!("preview_lines={}", lines.len());
    Ok(())
}
