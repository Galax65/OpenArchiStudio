use super::*;
use arrow_ipc::{
    CompressionType,
    reader::FileReader,
    writer::{FileWriter, IpcWriteOptions},
};
use parquet::{
    arrow::{ArrowWriter, arrow_reader::ParquetRecordBatchReaderBuilder},
    basic::{Compression, ZstdLevel},
    file::properties::WriterProperties,
};
use rusqlite::{Connection, params};

fn line_format(rows: &[Row], size: usize) -> Vec<u8> {
    let mut buf = Vec::with_capacity(size + size / 25);
    for r in rows {
        write!(&mut buf, "[{},", r.kind).unwrap();
        if r.kind == ELEMENT {
            write!(&mut buf, "\"{}\"", r.id).unwrap();
        } else {
            serde_json::to_writer(&mut buf, &r.key).unwrap();
        }
        buf.push(b',');
        if r.kind == ROOT {
            serde_json::to_writer(&mut buf, std::str::from_utf8(&r.data).unwrap()).unwrap();
        } else {
            value(r, &mut buf);
        }
        buf.extend(b"]\n");
    }
    buf
}
fn from_lines(buf: &[u8]) -> Vec<Row> {
    let mut rows = Vec::new();
    for line in buf.split(|x| *x == 10).filter(|v| !v.is_empty()) {
        let (kind, key, v): (u8, String, &Raw) = serde_json::from_slice(line).unwrap();
        if kind == ROOT {
            rows.push(item(kind, key, serde_json::from_str::<String>(v.get()).unwrap().as_bytes()));
        } else {
            rows.push(item(kind, key, v.get().as_bytes()));
        }
    }
    rows
}
fn sqlite_read(path: &Path) -> Vec<Row> {
    let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut q = db.prepare("SELECT * FROM item ORDER BY rowid").unwrap();
    q.query_map([], |r| {
        Ok(Row { kind: r.get(0)?, id: r.get(1)?, key: r.get(2)?, guid: r.get(3)?, class: r.get(4)?, data: r.get(5)?, extra: r.get(6)? })
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}
fn separated(rows: &[Row], size: usize) -> Vec<u8> {
    let mut png = Vec::with_capacity(size / 2);
    let mut b = Vec::with_capacity(size / 2);
    let mut comma = false;
    for r in rows {
        if r.kind == ROOT {
            b.extend(&r.data);
            comma = false;
            continue;
        }
        if comma {
            b.push(b',');
        }
        comma = true;
        if r.kind == ELEMENT {
            write!(&mut b, "\"{}\"", r.id).unwrap();
        } else {
            serde_json::to_writer(&mut b, &r.key).unwrap();
        }
        b.push(b':');
        if r.kind == IMAGE {
            let mut pieces = r.extra.splitn(2, |v| *v == 0);
            b.extend(pieces.next().unwrap());
            b.extend(pieces.next().unwrap());
            png.extend((r.data.len() as u64).to_le_bytes());
            png.extend(&r.data);
        } else {
            value(r, &mut b);
        }
    }
    let smaller = zstd::bulk::compress(&b, 1).unwrap();
    native::zip_files(&[("project.json.zst", &smaller, false), ("images.bin", &png, false)]).unwrap()
}
fn unpack_separate(bytes: &[u8]) -> Vec<Row> {
    let files = native::unzip_files(bytes, 1 << 30).unwrap();
    let mut out = split(&zstd::bulk::decompress(&files[0].1, 1 << 30).unwrap());
    let mut buf = files[1].1.as_slice();
    for r in &mut out {
        if r.kind != IMAGE {
            continue;
        }
        let n = u64::from_le_bytes(buf[..8].try_into().unwrap()) as usize;
        r.data = buf[8..8 + n].to_vec();
        buf = &buf[8 + n..];
    }
    assert!(buf.is_empty());
    out
}

fn sqlite_write(rows: &[Row], path: &Path, compress: bool) {
    let mut db = Connection::open(path).unwrap();
    db.execute_batch("PRAGMA journal_mode=MEMORY; PRAGMA synchronous=OFF; PRAGMA temp_store=MEMORY; CREATE TABLE item(section INTEGER,id INTEGER,k TEXT,guid TEXT,category TEXT,payload BLOB,extra BLOB);").unwrap();
    let tx = db.transaction().unwrap();
    {
        let mut z = compress.then(|| zstd::bulk::Compressor::new(1).unwrap());
        let mut q = tx.prepare("INSERT INTO item VALUES(?,?,?,?,?,?,?)").unwrap();
        for r in rows {
            let compressed;
            let data = if !compress || r.kind == IMAGE {
                &r.data
            } else {
                compressed = z.as_mut().unwrap().compress(&r.data).unwrap();
                &compressed
            };
            q.execute(params![r.kind, r.id, r.key, r.guid, r.class, data, r.extra]).unwrap();
        }
    }
    tx.execute_batch("CREATE INDEX item_guid ON item(guid) WHERE section=3").unwrap();
    tx.commit().unwrap();
}
fn sql_back(path: &Path) -> Vec<Row> {
    let mut rows = sqlite_read(path);
    rows.par_iter_mut().filter(|r| r.kind != IMAGE).for_each_init(
        || zstd::bulk::Decompressor::new().unwrap(),
        |z, r| {
            let size = zstd::zstd_safe::get_frame_content_size(&r.data).unwrap().unwrap() as usize;
            r.data = z.decompress(&r.data, size).unwrap();
        },
    );
    rows
}
fn frames(rows: &[Row]) -> Vec<u8> {
    let mut b = Vec::with_capacity(rows.iter().filter(|r| r.kind != IMAGE).map(|r| r.data.len()).sum::<usize>() + rows.len() * 89);
    for r in rows {
        b.push(r.kind);
        b.extend(r.id.to_le_bytes());
        for v in [r.key.as_bytes(), r.guid.as_bytes(), r.class.as_bytes(), &r.extra, if r.kind == IMAGE { &[] } else { r.data.as_slice() }]
        {
            b.extend((v.len() as u32).to_le_bytes());
            b.extend(v);
        }
    }
    b
}
fn unframes(mut b: &[u8]) -> Vec<Row> {
    fn take<'a>(b: &mut &'a [u8]) -> &'a [u8] {
        let n = u32::from_le_bytes(b.split_off(..4).unwrap().try_into().unwrap()) as usize;
        b.split_off(..n).unwrap()
    }
    let mut a = Vec::new();
    while !b.is_empty() {
        let kind = b[0];
        let id = u64::from_le_bytes(b[1..9].try_into().unwrap());
        b = &b[9..];
        a.push(Row {
            kind,
            id,
            key: String::from_utf8(take(&mut b).to_vec()).unwrap(),
            guid: String::from_utf8(take(&mut b).to_vec()).unwrap(),
            class: String::from_utf8(take(&mut b).to_vec()).unwrap(),
            extra: take(&mut b).to_vec(),
            data: take(&mut b).to_vec(),
        });
    }
    a
}
fn hybrid(mode: &str, rows: &[Row]) -> Vec<u8> {
    let (meta, img) = rayon::join(
        || {
            let payload = if mode == "arrow-split" {
                let b = batch(rows, true);
                let mut out = Vec::new();
                let mut w = FileWriter::try_new(&mut out, &b.schema()).unwrap();
                w.write(&b).unwrap();
                w.finish().unwrap();
                drop(w);
                out
            } else {
                frames(rows)
            };
            zstd::bulk::compress(&payload, 1).unwrap()
        },
        || {
            let mut png = Vec::with_capacity(rows.iter().filter(|r| r.kind == IMAGE).map(|r| 8 + r.data.len()).sum());
            for r in rows.iter().filter(|r| r.kind == IMAGE) {
                png.extend((r.data.len() as u64).to_le_bytes());
                png.extend(&r.data);
            }
            png
        },
    );
    native::zip_files(&[("model.zst", &meta, false), ("images.bin", &img, false)]).unwrap()
}
fn hybrid_read(mode: &str, bytes: &[u8]) -> Vec<Row> {
    let files = native::unzip_files(bytes, 1 << 30).unwrap();
    let m = zstd::bulk::decompress(&files[0].1, 1 << 30).unwrap();
    let mut out = if mode == "arrow-split" {
        FileReader::try_new(std::io::Cursor::new(m), None).unwrap().flat_map(|b| restore(b.unwrap())).collect()
    } else {
        unframes(&m)
    };
    let mut buf = files[1].1.as_slice();
    for r in out.iter_mut().filter(|r| r.kind == IMAGE) {
        let n = u64::from_le_bytes(buf[..8].try_into().unwrap()) as usize;
        r.data = buf[8..8 + n].to_vec();
        buf = &buf[8 + n..];
    }
    assert!(buf.is_empty());
    out
}

pub(super) fn save(mode: &str, rows: &[Row], size: usize, path: &Path) {
    match mode {
        "sqlite" | "sqlite-zstd" => return sqlite_write(rows, path, mode == "sqlite-zstd"),
        "arrow" | "arrow-zstd" | "arrow-lz4" => {
            let b = batch(rows, false);
            let compression = match mode {
                "arrow-lz4" => Some(CompressionType::LZ4_FRAME),
                "arrow-zstd" => Some(CompressionType::ZSTD),
                _ => None,
            };
            let options = IpcWriteOptions::default().try_with_compression(compression).unwrap();
            let mut w = FileWriter::try_new_with_options(std::fs::File::create(path).unwrap(), &b.schema(), options).unwrap();
            w.write(&b).unwrap();
            w.finish().unwrap();
            return;
        }
        "parquet" | "parquet-lz4" | "parquet-snappy" | "parquet-zstd" => {
            let b = batch(rows, false);
            let compression = match mode {
                "parquet" => Compression::UNCOMPRESSED,
                "parquet-snappy" => Compression::SNAPPY,
                "parquet-lz4" => Compression::LZ4_RAW,
                _ => Compression::ZSTD(ZstdLevel::try_new(1).unwrap()),
            };
            let props = WriterProperties::builder()
                .set_compression(compression)
                .set_column_dictionary_enabled("payload".into(), false)
                .set_column_dictionary_enabled("metadata".into(), false)
                .set_statistics_enabled(parquet::file::properties::EnabledStatistics::None)
                .build();
            let mut w = ArrowWriter::try_new(std::fs::File::create(path).unwrap(), b.schema(), Some(props)).unwrap();
            w.write(&b).unwrap();
            w.close().unwrap();
            return;
        }
        _ => (),
    }
    let bytes = match mode {
        "json" => original(rows, size),
        "jsonl" => line_format(rows, size),
        "jsonl-zstd" => native::archive(String::from_utf8(line_format(rows, size)).unwrap()).unwrap(),
        "native" => native::archive(String::from_utf8(original(rows, size)).unwrap()).unwrap(),
        "deflate" => native::pack(String::from_utf8(original(rows, size)).unwrap(), 6).unwrap(),
        "arrow-split" | "binary-split" => hybrid(mode, rows),
        "separate" => separated(rows, size),
        _ => panic!("unknown mode"),
    };
    std::fs::write(path, bytes).unwrap();
}
pub(super) fn load(mode: &str, path: &Path) -> Vec<Row> {
    match mode {
        "sqlite-zstd" => sql_back(path),
        "arrow-split" | "binary-split" => hybrid_read(mode, &std::fs::read(path).unwrap()),
        "sqlite" => sqlite_read(path),
        "arrow" | "arrow-zstd" | "arrow-lz4" => {
            FileReader::try_new(std::fs::File::open(path).unwrap(), None).unwrap().flat_map(|b| restore(b.unwrap())).collect()
        }
        "parquet" | "parquet-lz4" | "parquet-snappy" | "parquet-zstd" => {
            ParquetRecordBatchReaderBuilder::try_new(std::fs::File::open(path).unwrap())
                .unwrap()
                .with_batch_size(1024)
                .build()
                .unwrap()
                .flat_map(|b| restore(b.unwrap()))
                .collect()
        }
        "json" => split(&std::fs::read(path).unwrap()),
        "jsonl" => from_lines(&std::fs::read(path).unwrap()),
        "jsonl-zstd" => from_lines(native::unpack(std::fs::read(path).unwrap(), 1 << 30).unwrap().as_bytes()),
        "separate" => unpack_separate(&std::fs::read(path).unwrap()),
        _ => split(native::unpack(std::fs::read(path).unwrap(), 1 << 30).unwrap().as_bytes()),
    }
}
