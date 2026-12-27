//! What a plan of a project costs: drawn whole, zoomed, and again after an edit, as the canvas asks for it.
//! `plan_probe FILE LEVEL ELEMENT`: times on standard error, one line each. The project is only read.
use std::{sync::Arc, time::Instant};

use openarchistudio_core::{engine::Session, render};
use serde_json::json;

fn main() -> Result<(), String> {
    // As the program that ships works, without the tests' twins.
    openarchistudio_core::oracles::let_go();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, level, element] = args.as_slice() else { return Err("usage: plan_probe FILE LEVEL ELEMENT".into()) };
    let id = |s: &String| s.parse::<u64>().map_err(|e| format!("{s}: {e}"));
    let (level, element) = (id(level)?, id(element)?);
    let mut last = Instant::now();
    let mut say = |what: &str| {
        eprintln!("== {what}: {:.0} ms", last.elapsed().as_secs_f64() * 1000.0);
        last = Instant::now();
    };
    let mut s = Session::new();
    s.execute("open", &json!({ "path": file }))?;
    say("open");
    let fit = render::plan_fit(&s.model, level, 1400, 900, false);
    say("fit");
    let (d, kept) = render::draw_near_kept(&Arc::clone(&s.model), level, fit, false, None);
    say(&format!("plan whole, {} primitives", d.prims.len()));
    let near = render::View { scale: fit.scale * 4.0, ..fit };
    let (d, _) = render::draw_near_kept(&Arc::clone(&s.model), level, near, false, None);
    say(&format!("plan zoomed 4x, {} primitives", d.prims.len()));
    let mut kept = Some(kept);
    for i in 0..3 {
        s.execute("move", &json!({ "ids": [element], "by": [100, 0] }))?;
        say(&format!("move {i}"));
        let (d, k) = render::draw_near_kept(&Arc::clone(&s.model), level, fit, false, kept.take());
        kept = Some(k);
        say(&format!("plan after move {i}, {} primitives", d.prims.len()));
    }
    Ok(())
}
