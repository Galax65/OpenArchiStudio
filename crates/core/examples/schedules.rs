//! What a project's schedules cost: each made whole, and again after an element is moved, as a view of it asks.
//! `schedules FILE ELEMENT`: a line each on standard error, slowest first. The project is only read.
use std::{sync::Arc, time::Instant};

use openarchistudio_core::{engine::Session, model::Element, schedule};
use serde_json::json;

fn main() -> Result<(), String> {
    // As the program that ships works, without the tests' twins.
    openarchistudio_core::oracles::let_go();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, element] = args.as_slice() else { return Err("usage: schedules FILE ELEMENT".into()) };
    let element = element.parse::<u64>().map_err(|e| format!("{element}: {e}"))?;
    let ms = |start: Instant| start.elapsed().as_secs_f64() * 1000.0;
    let mut s = Session::new();
    let start = Instant::now();
    s.execute("open", &json!({ "path": file }))?;
    eprintln!("open: {:.0} ms", ms(start));
    let asked: Vec<_> =
        s.model.elements.iter().filter_map(|(id, e)| if let Element::Schedule(sc) = e { Some((*id, sc.clone())) } else { None }).collect();
    // What every table asks of the model first isn't one schedule's cost.
    s.model.lookup();
    let tables = |s: &Session| -> Vec<(f64, usize)> {
        let m = Arc::clone(&s.model);
        asked
            .iter()
            .map(|(id, sc)| {
                let start = Instant::now();
                let rows = schedule::table_kept(&m, Some(*id), sc).map_or(0, |t| t.rows.len());
                (ms(start), rows)
            })
            .collect()
    };
    let mut runs = vec![tables(&s)];
    for by in [100, -100] {
        s.execute("move", &json!({ "ids": [element], "by": [by, 0] }))?;
        runs.push(tables(&s));
    }
    let mut lines: Vec<_> = asked.iter().enumerate().collect();
    lines.sort_by(|a, b| runs[0][b.0].0.total_cmp(&runs[0][a.0].0));
    eprintln!("{:>10} {:>10} {:>10} {:>7}  schedule", "whole ms", "moved ms", "back ms", "rows");
    for (i, (id, sc)) in lines {
        eprintln!("{:>10.1} {:>10.1} {:>10.1} {:>7}  {id} {} ({})", runs[0][i].0, runs[1][i].0, runs[2][i].0, runs[0][i].1, sc.name, sc.of);
    }
    for (what, run) in ["whole", "moved", "back"].iter().zip(&runs) {
        eprintln!("{what}: {:.0} ms in all", run.iter().map(|(t, _)| t).sum::<f64>());
    }
    Ok(())
}
