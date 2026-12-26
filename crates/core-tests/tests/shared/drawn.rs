//! What a drawing shows, for the tests of several programs: each takes this file in as a module.
#![allow(dead_code, unused_imports)]

use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::render;
use openarchistudio_core::render::Drawing;
use openarchistudio_core::render::Prim;
use openarchistudio_core::render::Rgb;
pub(crate) use openarchistudio_core::testing::house::{house, run};
use serde_json::json;

pub(crate) fn plan(s: &Session, level: u64) -> Drawing {
    render::plan(&s.model, level, 1600, 1000)
}

/// The primitives `id` owns.
pub(crate) fn owned(d: &Drawing, id: u64) -> Vec<&Prim> {
    d.prims.iter().zip(&d.owners).filter(|(_, o)| **o == Some(id)).flat_map(|(p, _)| p.paint()).collect()
}

/// Pen, colour and dash of the lines `id` owns: `u8::MAX` for a line no pen draws (lettering's).
/// Each line element `id` draws: its pen, its colour and its dashes, px of a sheet's drawing (on the paper, whatever the zoom).
pub(crate) fn lines(d: &Drawing, id: u64) -> Vec<(u8, Rgb, Option<Vec<f32>>)> {
    let paper = |x: &f32| (x / d.paper() * 100.0).round() / 100.0;
    (d.paint_prims().map(|(i, p)| ((p, &d.owners[i]), &d.pens[i])))
        .filter_map(|((p, o), pen)| match p {
            Prim::Line { color, dash, .. } if *o == Some(id) => {
                Some((pen.map_or(u8::MAX, |p| p.0), *color, dash.as_ref().map(|v| v.iter().map(paper).collect())))
            }
            _ => None,
        })
        .collect()
}

/// How many primitives of `d` have a point within `r` px of model point `at`: what is drawn there.
pub(crate) fn drawn_near(d: &Drawing, at: P2, r: f32) -> usize {
    let (x, y) = d.view.px(at);
    let near = |p: &(f32, f32)| (p.0 - x).hypot(p.1 - y) <= r;
    d.paint_prims()
        .map(|(_, p)| p)
        .filter(|p| match p {
            Prim::Fill { rings, .. } => rings.iter().flatten().any(near),
            Prim::Line { pts, .. } => pts.iter().any(near),
            Prim::Image { .. } | Prim::Text { .. } => false,
        })
        .count()
}

pub(crate) fn pixel(d: &Drawing, p: P2) -> Rgb {
    let pm = tiny_skia::Pixmap::decode_png(&render::png(d).unwrap()).unwrap();
    let (x, y) = d.view.px(p);
    let c = pm.pixel(x as u32, y as u32).unwrap();
    Rgb(c.red(), c.green(), c.blue())
}

pub(crate) const RED: Rgb = Rgb(200, 0, 0);

pub(crate) const PAPER: Rgb = render::PAPER;

pub(crate) fn picture(s: &mut Session, view: &str, name: &str) -> tiny_skia::Pixmap {
    let path = std::env::temp_dir().join(format!("openarchistudio-gfx-{}-{name}.png", std::process::id()));
    run(s, "render", json!({"view": view, "width": 240, "height": 180, "path": path.to_str().unwrap()}));
    let pm = tiny_skia::Pixmap::load_png(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    pm
}

pub(crate) fn painted(pm: &tiny_skia::Pixmap, keep: impl Fn(u8, u8, u8) -> bool) -> usize {
    pm.pixels().iter().filter(|c| keep(c.red(), c.green(), c.blue())).count()
}
