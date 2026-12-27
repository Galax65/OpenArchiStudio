//! Exact storage comparison. The input is a real .arch, never modified.
use arrow_array::{Array, BinaryArray, RecordBatch, StringArray, UInt8Array, UInt64Array};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use openarchistudio_model::project_file as native;
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::{json, value::RawValue as Raw};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
mod model;
mod stores;

// Root fragments stay verbatim. Each variable-length table keeps its order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Row {
    kind: u8,
    id: u64,
    key: String,
    guid: String,
    class: String,
    data: Vec<u8>,
    extra: Vec<u8>,
}
const ROOT: u8 = 0;
const IMAGE: u8 = 1;
const OBJECT: u8 = 2;
const ELEMENT: u8 = 3;

#[derive(Deserialize)]
struct Sections<'a> {
    #[serde(borrow)]
    images: Option<&'a Raw>,
    #[serde(borrow)]
    objects: Option<&'a Raw>,
    #[serde(borrow)]
    elements: &'a Raw,
}
#[derive(Deserialize)]
struct Item<'a> {
    guid: &'a str,
    category: &'a str,
}
#[derive(Deserialize)]
struct Pic<'a> {
    png: &'a str,
}

fn item(kind: u8, key: String, v: &[u8]) -> Row {
    let mut row = Row { kind, ..Default::default() };
    match kind {
        ROOT => row.data = v.to_vec(),
        OBJECT => {
            row.key = key;
            row.data = v.to_vec();
        }
        IMAGE => {
            let p: Pic = serde_json::from_slice(v).unwrap();
            let at = p.png.as_ptr() as usize - v.as_ptr() as usize;
            row.key = key;
            row.extra.extend(&v[..at]);
            row.extra.push(0);
            row.extra.extend(&v[at + p.png.len()..]);
            row.data = B64.decode(p.png).unwrap();
        }
        ELEMENT => {
            let it: Item = serde_json::from_slice(v).unwrap();
            row.id = key.parse().unwrap();
            row.guid = it.guid.into();
            row.class = it.category.into();
            let prefix = format!("{{\"guid\":\"{}\",\"category\":\"{}\"", it.guid, it.category);
            row.data = v.strip_prefix(prefix.as_bytes()).expect("unexpected element header").to_vec();
        }
        _ => unreachable!(),
    }
    row
}
struct Members;
impl<'de> serde::de::Visitor<'de> for Members {
    type Value = Vec<(String, &'de Raw)>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("object map")
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut input: A) -> Result<Self::Value, A::Error> {
        let mut rows = Vec::new();
        while let Some(kv) = input.next_entry()? {
            rows.push(kv);
        }
        Ok(rows)
    }
}
fn split(raw: &[u8]) -> Vec<Row> {
    use serde::de::Deserializer;
    let s: Sections = serde_json::from_slice(raw).unwrap();
    let mut blocks = vec![(ELEMENT, s.elements)];
    if let Some(images) = s.images {
        blocks.push((IMAGE, images));
    }
    if let Some(objects) = s.objects {
        blocks.push((OBJECT, objects));
    }
    blocks.sort_by_key(|(_, v)| v.get().as_ptr() as usize);
    let mut rows = Vec::new();
    let mut pos = 0;
    for (kind, block) in blocks {
        let at = block.get().as_ptr() as usize - raw.as_ptr() as usize;
        rows.push(item(ROOT, String::new(), &raw[pos..at + 1]));
        let fields = (&mut serde_json::Deserializer::from_str(block.get())).deserialize_map(Members).unwrap();
        let mut group: Vec<_> = fields.into_par_iter().map(|(key, v)| item(kind, key, v.get().as_bytes())).collect();
        rows.append(&mut group);
        pos = at + block.get().len() - 1;
    }
    rows.push(item(ROOT, String::new(), &raw[pos..]));
    rows
}
fn value(r: &Row, b: &mut Vec<u8>) {
    match r.kind {
        IMAGE => {
            let mut pieces = r.extra.splitn(2, |v| *v == 0);
            b.extend(pieces.next().unwrap());
            let start = b.len();
            b.resize(start + r.data.len().div_ceil(3) * 4, 0);
            B64.encode_slice(&r.data, &mut b[start..]).unwrap();
            b.extend(pieces.next().unwrap());
        }
        ELEMENT => {
            write!(b, "{{\"guid\":\"{}\",\"category\":\"{}\"", r.guid, r.class).unwrap();
            b.extend(&r.data);
        }
        _ => b.extend(&r.data),
    }
}
fn original(rows: &[Row], size: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(size);
    let mut comma = false;
    for r in rows {
        if r.kind == ROOT {
            out.extend(&r.data);
            comma = false;
            continue;
        }
        if comma {
            out.push(b',');
        }
        comma = true;
        if r.kind == ELEMENT {
            write!(&mut out, "\"{}\"", r.id).unwrap();
        } else {
            serde_json::to_writer(&mut out, &r.key).unwrap();
        }
        out.push(b':');
        value(r, &mut out);
    }
    out
}
fn batch(r: &[Row], skip: bool) -> RecordBatch {
    let mut cols: Vec<(&str, Arc<dyn Array>)> = vec![
        ("section", Arc::new(UInt8Array::from_iter_values(r.iter().map(|x| x.kind)))),
        ("id", Arc::new(UInt64Array::from_iter_values(r.iter().map(|x| x.id)))),
        ("name", Arc::new(StringArray::from_iter_values(r.iter().map(|x| &x.key)))),
        ("guid", Arc::new(StringArray::from_iter_values(r.iter().map(|x| &x.guid)))),
        ("category", Arc::new(StringArray::from_iter_values(r.iter().map(|x| &x.class)))),
        ("metadata", Arc::new(BinaryArray::from_iter_values(r.iter().map(|x| &x.extra)))),
    ];
    cols.push((
        "payload",
        Arc::new(BinaryArray::from_iter_values(r.iter().map(|x| if skip && x.kind == IMAGE { &[][..] } else { x.data.as_slice() }))),
    ));
    RecordBatch::try_from_iter(cols).unwrap()
}
fn restore(b: RecordBatch) -> Vec<Row> {
    fn col<A: Array + 'static>(b: &RecordBatch, i: usize) -> &A {
        b.column(i).as_any().downcast_ref().unwrap()
    }
    let (a, t) = (col::<UInt8Array>(&b, 0), col::<UInt64Array>(&b, 1));
    let (k, g, c) = (col::<StringArray>(&b, 2), col::<StringArray>(&b, 3), col::<StringArray>(&b, 4));
    let (e, d) = (col::<BinaryArray>(&b, 5), col::<BinaryArray>(&b, 6));
    (0..b.num_rows())
        .map(|i| Row {
            kind: a.value(i),
            id: t.value(i),
            key: k.value(i).to_owned(),
            guid: g.value(i).to_owned(),
            class: c.value(i).to_owned(),
            data: d.value(i).into(),
            extra: e.value(i).into(),
        })
        .collect()
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    const METHODS: &[&str] = &[
        "native",
        "arrow",
        "parquet-snappy",
        "jsonl-zstd",
        "sqlite",
        "arrow-zstd",
        "separate",
        "parquet-zstd",
        "jsonl",
        "parquet",
        "json",
        "deflate",
        "arrow-lz4",
        "parquet-lz4",
        "sqlite-zstd",
        "arrow-split",
        "binary-split",
    ];
    let full = args.get(3).is_some_and(|s| s == "model");
    if !(args.len() == 3 || args.len() == 4 && full) || !(METHODS.contains(&args[1].as_str()) || full && args[1] == "pictures") {
        eprintln!(
            "Usage: openarchistudio-storage-bench INPUT.arch METHOD RUNS [model]\nMethods: {}\nWith model only: pictures",
            METHODS.join(" ")
        );
        std::process::exit(2);
    }
    let mode = &args[1];
    let runs: usize = args[2].parse().ok().filter(|n: &usize| *n > 0).expect("RUNS must be a positive integer");
    rayon::ThreadPoolBuilder::new().num_threads(8).build_global().unwrap();
    if full {
        return model::measure(&args[0], mode, runs);
    }
    let source = std::fs::read(&args[0]).unwrap();
    let source_bytes = source.len();
    let raw = native::unpack(source, 1 << 30).unwrap();
    let size = raw.len();
    let rows = split(raw.as_bytes());
    let by_kind = (0..=3).map(|id| rows.iter().filter(|r| r.kind == id).map(|r| r.data.len()).sum::<usize>()).collect::<Vec<_>>();
    let counts = (1..=3).map(|id| rows.iter().filter(|r| r.kind == id).count()).collect::<Vec<_>>();
    drop(raw);
    let dir = tempfile::tempdir().unwrap();
    let mut times = Vec::new();
    let mut bytes = 0;
    for i in 0..runs {
        let path = dir.path().join(i.to_string());
        let tick = Instant::now();
        stores::save(mode, &rows, size, &path);
        let write = tick.elapsed().as_secs_f64() * 1000.;
        bytes = std::fs::metadata(&path).unwrap().len();
        let tick = Instant::now();
        let back = stores::load(mode, &path);
        let read = tick.elapsed().as_secs_f64() * 1000.;
        assert!(rows == back, "{}: {} rows vs {}", mode, rows.len(), back.len());
        times.push([write, read]);
        std::fs::remove_file(&path).unwrap();
        if i + 1 == runs {
            drop(rows);
            let raw = native::unpack(std::fs::read(&args[0]).unwrap(), 1 << 30).unwrap();
            assert!(original(&back, size) == raw.as_bytes(), "JSON does not match");
            break;
        }
    }
    println!(
        "{}",
        json!({"mode":mode,"source_bytes":source_bytes,"bytes":bytes,"counts":counts,"payload_bytes":by_kind,"json_bytes":size,"ms":times,"exact":true})
    );
}
