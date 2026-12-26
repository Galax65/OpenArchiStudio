//! Object work on a populated project. Run once per size in a fresh process.
//! Pass an optional new .arch path to reuse the same placements in the desktop benchmark.
//! Times exclude fixture generation, screen rendering and filesystem I/O.
use openarchistudio_core::{
    engine::Session,
    model::{Element, Model},
    project_file,
};
use serde_json::json;
use std::{collections::BTreeMap, hint::black_box, time::Instant};

fn measure<T>(runs: usize, mut operation: impl FnMut(usize) -> Result<T, String>) -> Result<f64, String> {
    let mut samples = Vec::with_capacity(runs);
    for i in 0..runs {
        let start = Instant::now();
        black_box(operation(i)?);
        samples.push(start.elapsed());
    }
    samples.sort_unstable();
    Ok(samples[(runs * 95).div_ceil(100) - 1].as_secs_f64() * 1000.)
}

fn main() -> Result<(), String> {
    // As the program that ships works, without the tests' twins.
    openarchistudio_core::oracles::let_go();
    let mut args = std::env::args_os().skip(1);
    let count = args
        .next()
        .and_then(|v| v.into_string().ok())
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| matches!(n, 1 | 100 | 10000))
        .ok_or("usage: object_performance 1|100|10000 [project.arch]")?;
    let output = args.next().map(std::path::PathBuf::from);
    if args.next().is_some() || output.as_ref().is_some_and(|p| p.extension().is_none_or(|e| !e.eq_ignore_ascii_case("arch"))) {
        return Err("expected one new .arch project path".into());
    }
    let start = Instant::now();
    let mut s = Session::new();
    let first_session = start.elapsed().as_secs_f64() * 1000.;
    let warm_session = measure(20, |_| Ok(Session::new()))?;
    let result = s.execute("object_place", &json!({"object":"oas.studio-table","at":[0,0]}))?;
    let first = result["id"].as_u64().ok_or("missing object")?;
    let mut ids = vec![first];
    let mut seed = s.model.elements.get(first).ok_or("missing placement")?.clone();
    let m = s.model_mut();
    for i in 1..count {
        let Element::Component(c) = &mut seed else { return Err("unexpected placement".into()) };
        c.at.0 = (i % 100) as f64 * 3000.;
        c.at.1 = (i / 100) as f64 * 2000.;
        ids.push(m.insert(seed.clone()));
    }
    let bytes = project_file::pack(&m.to_archive_json()?, 6)?;
    if let Some(path) = output {
        use std::io::Write;
        std::fs::File::create_new(&path).and_then(|mut file| file.write_all(&bytes)).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let open = |_| {
        let text = project_file::unpack(bytes.clone(), 512 << 20)?;
        let (m, skipped) = Model::read(&text)?;
        if !skipped.is_empty() || m.elements.get(first).is_none() {
            return Err("incomplete project".to_string());
        }
        Ok(m)
    };
    let first_open = measure(1, open)?;
    let warm_open = measure(20, open)?;
    let search = measure(100, |i| {
        let query = black_box(["стол", "table", "shelf", "окно"][i % 4]);
        Ok(s.model
            .objects
            .iter()
            .filter(|(k, f)| f.matches_name(k, query) || f.types.keys().any(|name| name.to_lowercase().contains(query)))
            .count())
    })?;
    let object = &s.model.objects["Studio Table"];
    let preview = measure(100, |i| {
        let values = object.values("1400 × 700", &BTreeMap::from([("Width".to_string(), json!(1400 + i))]))?;
        object.pieces(&values)
    })?;
    let replace = measure(20, |i| {
        let variant = if i % 2 == 0 { "1800 × 800" } else { "1400 × 700" };
        s.execute("object_replace", &json!({"ids":[first],"object":"oas.studio-table","variant":variant,"apply":true}))
    })?;
    let batch =
        measure(1, |_| s.execute("object_replace", &json!({"ids":ids,"object":"oas.studio-table","variant":"1800 × 800","apply":true})))?;
    println!(
        "{}",
        json!({"placements":count,"arch_bytes":bytes.len(),"session_first_ms":first_session,
        "session_p95_ms":warm_session,"open_first_ms":first_open,"open_p95_ms":warm_open,
        "search_p95_ms":search,"preview_p95_ms":preview,"replace_one_p95_ms":replace,"replace_all_ms":batch})
    );
    Ok(())
}
