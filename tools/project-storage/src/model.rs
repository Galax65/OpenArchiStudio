//! Load a complete model through the normal application API and save it again.
//! Only the native variants have a dedicated application path. Other formats
//! adapt their records to and from the model's canonical archive JSON.
use super::*;
use openarchistudio_model::{memory::Budget, model::Model, project_file};
use std::fs;

fn save_json(mode: &str, text: String, path: &Path) {
    let bytes = match mode {
        "json" => text.into_bytes(),
        "native" => project_file::archive(text).unwrap(),
        "deflate" => project_file::pack(text, 6).unwrap(),
        _ => {
            let size = text.len();
            let rows = split(text.as_bytes());
            drop(text);
            return stores::save(mode, &rows, size, path);
        }
    };
    fs::write(path, bytes).unwrap();
}
fn read_json(mode: &str, path: &Path, size: usize) -> String {
    match mode {
        "json" => fs::read_to_string(path).unwrap(),
        "native" | "deflate" | "pictures" => project_file::unpack(fs::read(path).unwrap(), 1 << 30).unwrap(),
        _ => String::from_utf8(original(&stores::load(mode, path), size)).unwrap(),
    }
}
pub(super) fn measure(source: &str, mode: &str, cycles: usize) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input");
    let source_bytes = fs::metadata(source).unwrap().len();
    let expected = || project_file::unpack(fs::read(source).unwrap(), 1 << 30).unwrap();
    let raw = expected();
    let size = raw.len();
    if let Some(reference) = std::env::var_os("OAS_BENCH_REFERENCE") {
        let control = project_file::read_to_string(reference).unwrap();
        assert!(raw == control, "JSON differs from the original");
    }
    if mode == "pictures" {
        fs::copy(source, &input).unwrap();
        assert!(project_file::unpack_parts(fs::read(&input).unwrap(), 1 << 30).unwrap().1.is_some());
        drop(raw);
    } else {
        save_json(mode, raw, &input);
    }
    let bytes = fs::metadata(&input).unwrap().len();
    let budget = Budget::none();
    let mut times = Vec::new();
    let mut out = input.clone();
    for i in 0..cycles {
        out = dir.path().join(i.to_string());
        let tick = Instant::now();
        let (text, files) = if mode == "pictures" {
            project_file::unpack_parts(fs::read(&input).unwrap(), 1 << 30).unwrap()
        } else {
            (read_json(mode, &input, size), None)
        };
        let unpack = tick.elapsed().as_secs_f64() * 1000.;
        let (mut model, warnings) = Model::read_document(&text, files, &budget).unwrap();
        drop(text);
        model.adopt_materials();
        assert!(warnings.is_empty(), "{} parts left out", warnings.len());
        let parsed = tick.elapsed().as_secs_f64() * 1000.;
        model.resolve();
        model.sync_library();
        assert!(model.repair_line_patterns().is_empty());
        model.settle_hosts(None);
        model.settle_work_planes();
        let resolved = tick.elapsed().as_secs_f64() * 1000.;
        model.check_with_progress(None).unwrap();
        let read = tick.elapsed().as_secs_f64() * 1000.;
        let tick = Instant::now();
        if mode == "pictures" {
            fs::write(&out, model.to_project_archive().unwrap()).unwrap();
        } else {
            save_json(mode, model.to_archive_json().unwrap(), &out);
        }
        let write = tick.elapsed().as_secs_f64() * 1000.;
        times.push([write, read, unpack, parsed - unpack, resolved - parsed, read - resolved]);
        drop(model);
        if i + 1 < cycles {
            fs::remove_file(&out).unwrap();
        }
    }
    let raw = read_json(mode, &out, size);
    assert!(raw == expected(), "saved model differs from input");
    println!(
        "{}",
        json!({"mode":mode,"source_bytes":source_bytes,"bytes":bytes,"saved_bytes":fs::metadata(&out).unwrap().len(),"json_bytes":size,"ms":times,"exact":true})
    );
}
