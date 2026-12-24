//! Native converter. Streams per-entry results so bulk conversions stay bounded.
use openarchistudio_objects::{convert, inspect_all};
use std::collections::BTreeMap;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "oas summary|inspect <sources...> | convert|coverage [--scale 100] [--role 2d|3d] [--size A=1200] [--only NAME] <sources...> | sources | live [port]";

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [cmd, paths @ ..] = args.as_slice() else {
        return Err(USAGE.into());
    };
    if cmd == "--help" || cmd == "-h" {
        println!("{USAGE}");
        return Ok(());
    }
    if cmd == "sources" || cmd == "live" {
        if (cmd == "sources" && !paths.is_empty()) || paths.len() > 1 {
            return Err("oas sources | oas live [port]".into());
        }
        let port = if cmd == "live" {
            Some(match paths.first() {
                Some(p) => p.to_string_lossy().parse::<u16>().map_err(|_| "invalid port")?,
                None => 19723,
            })
        } else {
            None
        };
        let reply = openarchistudio_objects::discover(port)?;
        println!("{reply}");
        return Ok(());
    }
    let mut settings = serde_json::json!({});
    let mut paths = paths;
    let mut only = Vec::new();
    while let [flag, value, rest @ ..] = paths {
        if flag == "--scale" {
            settings["scale"] = value.to_string_lossy().parse::<u32>().map_err(|_| "expected a scale denominator")?.into();
        } else if flag == "--role" {
            settings["role"] = value.to_string_lossy().into_owned().into();
        } else if flag == "--size" {
            let pair = value.to_string_lossy();
            let (key, n) = pair.split_once('=').ok_or("expected --size A=1200")?;
            settings["sizes_mm"][key] = n.parse::<f64>().map_err(|_| "expected a size in mm")?.into();
        } else if flag == "--only" {
            only.push(value.to_string_lossy().to_lowercase());
        } else {
            break;
        }
        paths = rest;
    }
    if paths.is_empty() {
        return Err("select at least one source".into());
    }
    let list = paths.iter().map(Path::new).collect::<Vec<_>>();
    let mut catalog = inspect_all(&list, &|| false)?;
    catalog.configure(&settings)?;
    let mut out = BufWriter::new(std::io::stdout().lock());
    if cmd == "summary" {
        serde_json::to_writer(&mut out, &catalog.summary())
    } else if cmd == "inspect" {
        serde_json::to_writer(&mut out, &catalog)
    } else if cmd == "convert" || cmd == "coverage" {
        let mut totals = BTreeMap::new();
        // Macros of the chosen parts are found among all the sources.
        let chosen =
            |path: &str| only.is_empty() || Path::new(path).file_stem().is_some_and(|s| only.contains(&s.to_string_lossy().to_lowercase()));
        for entry in catalog.entries.iter().filter(|e| chosen(&e.path)) {
            let item = convert(&catalog, entry);
            *totals.entry(item.status).or_insert(0_usize) += 1;
            if cmd == "convert" {
                serde_json::to_writer(&mut out, &item).map_err(|e| e.to_string())?;
                writeln!(out).map_err(|e| e.to_string())?;
            }
        }
        if cmd == "coverage" { serde_json::to_writer(&mut out, &totals) } else { Ok(()) }
    } else {
        return Err("expected summary, inspect, coverage or convert".into());
    }
    .map_err(|e| e.to_string())?;
    writeln!(out).and_then(|_| out.flush()).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
