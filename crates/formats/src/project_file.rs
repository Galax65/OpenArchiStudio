//! A project is compact JSON in a standard ZIP entry (`project.json`).
//! Large projects use Zstandard (method 93). The editor can keep large
//! PNG/JPEG collections in a stored member. Plain JSON is self-contained.
//!
//! DEFLATE (method 8) streams may have an optional `pieces.json` index.
//! Each piece is compressed independently and sync flushed except the last,
//! so one inflater can read the complete stream without the index. A reader
//! can also inflate disjoint bounded pieces and combine their checksums.
//!
//! A file is hostile: what an entry says it inflates to is held to what the caller allows before anything is inflated, and
//! inflating stops at that size whatever the entry said.

use flate2::Compress;
use flate2::Compression;
use flate2::Crc;
use flate2::FlushCompress;
use flate2::Status;
use rayon::prelude::*;
use serde::Deserialize;
use serde::Serialize;
use std::io::Read;
use std::io::Write;

mod pictures;
pub use pictures::{PictureFiles, archive_pictures, store_pictures, unpack_parts};

const ZSTANDARD: u16 = 93;

/// The entry the project's JSON is in.
pub const ENTRY: &str = "project.json";

/// The entry that says where each piece of it starts.
const PIECES: &str = "pieces.json";

/// How much of the JSON each piece deflates: big enough that cutting it costs nothing in size, small enough that a project of
/// a few megabytes still uses every core.
const PIECE: usize = 1 << 20;

/// The most pieces a file may say it has: 2^16 MiB of JSON.
const MAX_PIECES: usize = 1 << 16;

/// What the start of a zip's local file header is.
const LOCAL: &[u8; 4] = b"PK\x03\x04";

/// Whether `bytes` are a zip, as a project file in its container is.
pub fn is_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(LOCAL)
}

/// The pieces of a deflated entry, in order: how many bytes each takes in the entry, and how many it inflates to.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pieces {
    #[serde(deserialize_with = "piece_lengths")]
    packed: Vec<u64>,
    #[serde(deserialize_with = "piece_lengths")]
    raw: Vec<u64>,
}

/// Check the count while decoding. A rejected hint falls back to the
/// ordinary inflater without first allocating an arbitrary array of u64s.
fn piece_lengths<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Vec<u64>, D::Error> {
    struct Lengths;
    impl<'de> serde::de::Visitor<'de> for Lengths {
        type Value = Vec<u64>;

        fn expecting(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
            out.write_str("a list of piece lengths")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut lengths = Vec::new();
            while let Some(n) = seq.next_element::<u64>()? {
                if lengths.len() == MAX_PIECES {
                    return Err(serde::de::Error::custom("too many pieces"));
                }
                lengths.push(n);
            }
            Ok(lengths)
        }
    }
    de.deserialize_seq(Lengths)
}

/// Choose the ZIP method by the size of the JSON. Small projects fit one
/// DEFLATE block. For large ones the Zstandard workers produce a single
/// ordinary frame, so other ZIP readers need no OpenArchiStudio index.
pub fn archive(json: impl AsRef<str>) -> Result<Vec<u8>, String> {
    compressed(json, &[])
}

fn compressed(json: impl AsRef<str>, pictures: &[&[u8]]) -> Result<Vec<u8>, String> {
    let data = json.as_ref().as_bytes();
    if data.len() <= PIECE && pictures.is_empty() {
        return pack(json, 6);
    }
    let size = data.len() as u64;
    if size >= u64::from(u32::MAX) {
        return Err(format!("a project's JSON of {size} bytes is past what a zip of this OpenArchiStudio holds (4 GiB)"));
    }
    // Reserve room once. The codec writes its result after the local header,
    // without first building a second archive-sized compressed buffer.
    let header = 30 + ENTRY.len();
    let mut packed = Vec::new();
    let bound = zstd::zstd_safe::compress_bound(data.len());
    let mut spare = header + 46 + ENTRY.len() + 22;
    let mut file_crc = Crc::new();
    let mut files = 0usize;
    if !pictures.is_empty() {
        for file in pictures {
            files = files.checked_add(file.len()).ok_or(DAMAGED)?;
        }
        if files >= u32::MAX as usize {
            return Err("the pictures exceed this ZIP's 4 GiB limit".into());
        }
        spare = spare.checked_add(30 + 46 + 2 * pictures::ENTRY_NAME.len()).and_then(|n| n.checked_add(files)).ok_or(DAMAGED)?;
    }
    packed.try_reserve_exact(bound.checked_add(spare).ok_or(DAMAGED)?).map_err(|e| e.to_string())?;
    packed.resize(header, 0);
    let mut crc = Crc::new();
    let (result, ()) = rayon::join(
        || -> std::io::Result<()> {
            let mut writer = zstd::stream::Encoder::new(&mut packed, 1)?;
            writer.set_pledged_src_size(Some(size))?;
            let workers = (data.len() / (4 * PIECE)).min(rayon::current_num_threads().saturating_sub(1)).min(4);
            if workers > 1 {
                writer.multithread(workers as u32)?;
            }
            writer.write_all(data)?;
            writer.finish()?;
            Ok(())
        },
        || {
            crc.update(data);
            for file in pictures {
                file_crc.update(file);
            }
        },
    );
    result.map_err(|e| format!("the project couldn't be compressed: {e}"))?;
    drop(json);
    let payload = packed.len() - header;
    let mut zip = Zip::default();
    zip.header(ENTRY, ZSTANDARD, payload as u64, crc.sum(), size)?;
    packed[..header].copy_from_slice(&zip.out);
    zip.out = packed;
    if !pictures.is_empty() {
        zip.add_slices(pictures::ENTRY_NAME, 0, pictures, file_crc.sum(), files as u64)?;
    }
    zip.finish()
}

/// `json` in a project file's container: deflated on every core at `level` (0 to 9).
/// Pass an owned string to release its allocation before assembling the zip.
pub fn pack(json: impl AsRef<str>, level: u32) -> Result<Vec<u8>, String> {
    let data = json.as_ref().as_bytes();
    let size = data.len() as u64;
    if data.len() as u64 >= u64::from(u32::MAX) {
        return Err(format!("a project's JSON of {} bytes is past what a zip of this OpenArchiStudio holds (4 GiB)", data.len()));
    }
    let chunks: Vec<&[u8]> = if data.is_empty() { vec![data] } else { data.chunks(PIECE).collect() };
    let last = chunks.len() - 1;
    let deflated: Vec<(Vec<u8>, Crc)> = chunks
        .par_iter()
        .enumerate()
        .map(|(i, chunk)| {
            let mut crc = Crc::new();
            crc.update(chunk);
            (deflate(chunk, level, i == last), crc)
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|(d, crc)| d.map(|d| (d, crc)))
        .collect::<Result<_, _>>()?;
    let mut crc = Crc::new();
    for (_, c) in &deflated {
        crc.combine(c);
    }
    let pieces =
        Pieces { packed: deflated.iter().map(|(d, _)| d.len() as u64).collect(), raw: chunks.iter().map(|c| c.len() as u64).collect() };
    drop(json);
    let index = serde_json::to_vec(&pieces).map_err(|e| e.to_string())?;
    let mut index_crc = Crc::new();
    index_crc.update(&index);
    // Account for both local headers, both central headers and the end record.
    // Otherwise appending even the tiny index can double the archive allocation.
    let headers = 2 * (30 + 46 + ENTRY.len() + PIECES.len()) + 22;
    let length = pieces.packed.iter().sum::<u64>() + (headers + index.len()) as u64;
    let capacity = u32::try_from(length).map_err(|_| "a project file of 4 GiB or more is past what this OpenArchiStudio writes")?;
    let mut zip = Zip::default();
    zip.out.try_reserve_exact(capacity as usize).map_err(|e| e.to_string())?;
    let slices: Vec<_> = deflated.iter().map(|(bytes, _)| bytes.as_slice()).collect();
    zip.add_slices(ENTRY, 8, &slices, crc.sum(), size)?;
    zip.add(PIECES, 0, &index, index_crc.sum(), index.len() as u64)?;
    zip.finish()
}

/// `chunk` deflated by a compressor of its own: ended with a sync flush, so the next piece follows it, or, the `last`, finished.
fn deflate(chunk: &[u8], level: u32, last: bool) -> Result<Vec<u8>, String> {
    let mut c = Compress::new(Compression::new(level.min(9)), false);
    let mut out = Vec::with_capacity(chunk.len() / 4 + 64);
    let flush = if last { FlushCompress::Finish } else { FlushCompress::Sync };
    loop {
        let before = c.total_in() as usize;
        out.reserve(chunk.len() / 8 + 1024);
        let status = c.compress_vec(&chunk[before.min(chunk.len())..], &mut out, flush).map_err(|e| e.to_string())?;
        let done = c.total_in() as usize >= chunk.len();
        match status {
            Status::StreamEnd => return Ok(out),
            // A sync flush has emptied its output when it leaves room in the buffer.
            Status::Ok | Status::BufError if done && !last && out.len() < out.capacity() => return Ok(out),
            Status::Ok | Status::BufError => {}
        }
    }
}

/// What the project in zip `bytes` says it inflates to: none when they aren't a zip holding one.
pub fn inflated_size(bytes: &[u8]) -> Option<u64> {
    pictures::logical_size(&entries(bytes).ok()?)
}

/// The JSON of a project file's `bytes`: inflated from its container, held to `most` bytes; or the bytes as they are, when they
/// aren't a zip (a file from before the container, or written plain).
pub fn unpack(bytes: Vec<u8>, most: u64) -> Result<String, String> {
    if !is_zip(&bytes) {
        return String::from_utf8(bytes).map_err(|e| format!("it isn't text: {e}"));
    }
    unpack_zip(&bytes, most)
}

/// Read an already borrowed zip without copying it, e.g. a central snapshot.
pub fn unpack_zip(bytes: &[u8], most: u64) -> Result<String, String> {
    let (text, files) = pictures::members(bytes, most)?;
    match files {
        None => Ok(text),
        Some(range) => pictures::restore(&text, &bytes[range], most),
    }
}

fn unpack_text(bytes: &[u8], entries: &[Entry], most: u64) -> Result<String, String> {
    let Some(entry) = entries.iter().find(|e| e.name == ENTRY) else {
        return Err(format!("it is a zip without a `{ENTRY}`: not an OpenArchiStudio project"));
    };
    if entry.size > most {
        return Err(format!("its project inflates to {} bytes, past the {most} it may take here", entry.size));
    }
    let data = entry.data(bytes)?;
    let mut checksum = None;
    let raw = match entry.method {
        0 => data.to_vec(),
        ZSTANDARD => unzstd(data, entry.size)?,
        8 => {
            let pieces = entries.iter().find(|e| e.name == PIECES && e.method == 0).and_then(|e| {
                let d = e.data(bytes).ok()?;
                let mut crc = Crc::new();
                crc.update(d);
                if crc.sum() != e.crc {
                    return None;
                }
                let p: Pieces = serde_json::from_slice(d).ok()?;
                p.fits(data.len() as u64, entry.size).then_some(p)
            });
            match pieces {
                Some(p) => {
                    let (raw, sum) = inflate_pieces(data, &p)?;
                    checksum = Some(sum);
                    raw
                }
                None => inflate(data, entry.size.min(most))?,
            }
        }
        m => return Err(format!("its project is compressed in a way this OpenArchiStudio doesn't read (zip method {m})")),
    };
    if raw.len() as u64 != entry.size {
        return Err(format!("its project inflates to {} bytes where the zip says {}: the file is damaged", raw.len(), entry.size));
    }
    let sum = checksum.unwrap_or_else(|| {
        let mut crc = Crc::new();
        crc.update(&raw);
        crc.sum()
    });
    if sum != entry.crc {
        return Err("its project doesn't match its checksum: the file is damaged".into());
    }
    String::from_utf8(raw).map_err(|e| format!("its project isn't text: {e}"))
}

impl Pieces {
    /// Whether these pieces are the whole of an entry of `packed` bytes inflating to `raw`.
    fn fits(&self, packed: u64, raw: u64) -> bool {
        let sum = |v: &[u64]| v.iter().try_fold(0u64, |a, b| a.checked_add(*b));
        self.packed.len() == self.raw.len()
            && !self.packed.is_empty()
            && self.packed.len() <= MAX_PIECES
            && sum(&self.packed) == Some(packed)
            && sum(&self.raw) == Some(raw)
            && self.raw.iter().all(|r| *r <= PIECE as u64)
    }
}

/// A ZIP entry is a single frame. Validate both the frame and the ZIP
/// length. A claim of several GiB in a tiny archive must not reserve it all.
fn unzstd(data: &[u8], size: u64) -> Result<Vec<u8>, String> {
    let stated = zstd::zstd_safe::get_frame_content_size(data).map_err(|_| DAMAGED)?;
    if stated.is_some_and(|n| n != size) || zstd::zstd_safe::find_frame_compressed_size(data) != Ok(data.len()) {
        return Err(DAMAGED.into());
    }
    let likely = (data.len() as u64).saturating_mul(16).min(size).min(1 << 28);
    let mut out = Vec::new();
    out.try_reserve_exact(likely as usize).map_err(|e| e.to_string())?;
    let mut reader = zstd::stream::Decoder::with_buffer(data).map_err(|e| e.to_string())?.single_frame();
    // Bound the codec's own history too, independently of claimed output.
    reader.window_log_max(23).map_err(|e| e.to_string())?;
    reader.by_ref().take(size.saturating_add(1)).read_to_end(&mut out).map_err(|e| format!("it can't be decompressed: {e}"))?;
    if out.len() as u64 != size || !reader.finish().is_empty() {
        return Err(DAMAGED.into());
    }
    Ok(out)
}

/// `data`, raw deflate, inflated to at most `most` bytes.
fn inflate(data: &[u8], most: u64) -> Result<Vec<u8>, String> {
    // As much as JSON usually inflates to from this much, not what a hostile header says: the rest grows as it comes.
    let likely = (data.len() as u64).saturating_mul(16).min(most).min(1 << 28);
    let mut out = Vec::new();
    out.try_reserve_exact(usize::try_from(likely).unwrap_or(0)).map_err(|e| e.to_string())?;
    let limit = usize::try_from(most.saturating_add(1)).unwrap_or(usize::MAX);
    let mut decoder = flate2::Decompress::new(false);
    loop {
        let start = out.len();
        let end = start.saturating_add(128 * 1024).min(limit);
        out.try_reserve(end - start).map_err(|e| e.to_string())?;
        out.resize(end, 0);
        let at = decoder.total_in() as usize;
        let status = decoder
            .decompress(&data[at..], &mut out[start..], flate2::FlushDecompress::None)
            .map_err(|e| format!("it can't be inflated: {e}"))?;
        let read = decoder.total_in() as usize;
        out.truncate(decoder.total_out() as usize);
        if out.len() as u64 > most {
            return Err("a zip entry inflates to more than it says".into());
        }
        if status == Status::StreamEnd {
            return if read == data.len() { Ok(out) } else { Err(DAMAGED.into()) };
        }
        if at == read && out.len() == start {
            return Err(DAMAGED.into());
        }
    }
}

/// Inflate directly into disjoint regions of the final allocation. Reserve no
/// more up front than the single-stream reader would. Grow and initialise the
/// output in batches: an untrusted index alone must not allocate its full size.
fn inflate_pieces(data: &[u8], p: &Pieces) -> Result<(Vec<u8>, u32), String> {
    let total = usize::try_from(p.raw.iter().sum::<u64>()).map_err(|_| DAMAGED)?;
    let mut out = Vec::new();
    let likely = data.len().saturating_mul(16).min(total).min(1 << 28);
    out.try_reserve_exact(likely).map_err(|e| e.to_string())?;
    let mut at = 0usize;
    let mut crc = Crc::new();
    let batch = rayon::current_num_threads().saturating_mul(2).clamp(8, 64);
    for (group, (packed, raw)) in p.packed.chunks(batch).zip(p.raw.chunks(batch)).enumerate() {
        let start = out.len();
        let end = start + raw.iter().sum::<u64>() as usize;
        if end > out.capacity() {
            let capacity = end.max(out.capacity().saturating_mul(2)).min(total);
            out.try_reserve_exact(capacity - start).map_err(|e| e.to_string())?;
        }
        out.resize(end, 0);
        let mut rest = &mut out[start..];
        let mut slots = Vec::with_capacity(raw.len());
        for (&bytes, &length) in packed.iter().zip(raw) {
            let next = at + bytes as usize;
            let (slot, tail) = rest.split_at_mut(length as usize);
            slots.push((data.get(at..next).ok_or("its pieces lie past its end")?, slot));
            rest = tail;
            at = next;
        }
        let checks = slots
            .into_par_iter()
            .enumerate()
            .map(|(i, (slice, slot))| inflate_piece(slice, slot, group * batch + i + 1 == p.raw.len()))
            .collect::<Result<Vec<_>, _>>()?;
        for check in checks {
            crc.combine(&check);
        }
    }
    Ok((out, crc.sum()))
}

fn inflate_piece(slice: &[u8], slot: &mut [u8], last: bool) -> Result<Crc, String> {
    // At a sync flush the empty stored block ends with LEN=0 and NLEN=0xffff.
    // The output length and CRC alone cannot detect a truncated flush marker.
    if !last && !slice.ends_with(&[0, 0, 0xff, 0xff]) {
        return Err(DAMAGED.into());
    }
    let mut decoder = flate2::Decompress::new(false);
    loop {
        let (i, o) = (decoder.total_in() as usize, decoder.total_out() as usize);
        // The last output byte need not consume a trailing sync flush.
        // Leave one byte for detecting excess output, even for an empty piece.
        let mut extra = [0];
        let dest = if o == slot.len() { &mut extra[..] } else { &mut slot[o..] };
        let status =
            decoder.decompress(&slice[i..], dest, flate2::FlushDecompress::Sync).map_err(|e| format!("it can't be inflated: {e}"))?;
        let (read, written) = (decoder.total_in() as usize, decoder.total_out() as usize);
        if written > slot.len() {
            return Err("a piece inflates to more than it says".into());
        }
        // All pieces belong to one stream. Only its last piece may end
        // the stream, and an unfinished sync flush cannot stand in for it.
        if status == Status::StreamEnd && !last {
            return Err("the deflate stream ends before its last piece".into());
        }
        if read == slice.len() && written == slot.len() && (status == Status::StreamEnd || !last && o == slot.len()) {
            break;
        }
        if last && read == slice.len() && written == slot.len() && (i, o) == (read, written) {
            return Err("the last piece has no end of the deflate stream".into());
        }
        if status == Status::StreamEnd || (i, o) == (read, written) {
            return Err("a piece ends before it inflates to what it says".into());
        }
    }
    let mut crc = Crc::new();
    crc.update(slot);
    Ok(crc)
}

/// Files in one zip, each `(name, bytes, deflate)`: deflated where asked (a PNG is deflated already, and stored as it is). What
/// a `.oasassets` holds (`assets_file.rs`).
pub fn zip_files(files: &[(&str, &[u8], bool)]) -> Result<Vec<u8>, String> {
    if files.len() > MAX_ENTRIES {
        return Err(format!("a zip of this OpenArchiStudio holds up to {MAX_ENTRIES} files, not {}", files.len()));
    }
    let mut zip = Zip::default();
    for (name, data, deflated) in files {
        let mut crc = Crc::new();
        crc.update(data);
        if *deflated {
            zip.add(name, 8, &deflate(data, 6, true)?, crc.sum(), data.len() as u64)?;
        } else {
            zip.add(name, 0, data, crc.sum(), data.len() as u64)?;
        }
    }
    zip.finish()
}

/// The files of zip `bytes`, each inflated and checked against its checksum, `most` bytes in all.
pub fn unzip_files(bytes: &[u8], most: u64) -> Result<Vec<(String, Vec<u8>)>, String> {
    if !is_zip(bytes) {
        return Err("it isn't a zip".into());
    }
    let mut left = most;
    let mut out = Vec::new();
    for e in entries(bytes)? {
        if e.size > left {
            return Err(format!("its files inflate past the {most} bytes they may take here"));
        }
        let data = e.data(bytes)?;
        let raw = match e.method {
            0 => data.to_vec(),
            8 => inflate(data, e.size)?,
            ZSTANDARD => unzstd(data, e.size)?,
            m => return Err(format!("`{}` is compressed in a way this OpenArchiStudio doesn't read (zip method {m})", e.name)),
        };
        let mut crc = Crc::new();
        crc.update(&raw);
        if raw.len() as u64 != e.size || crc.sum() != e.crc {
            return Err(format!("`{}` doesn't match its checksum: the file is damaged", e.name));
        }
        left -= e.size;
        out.push((e.name, raw));
    }
    Ok(out)
}

/// The most files a zip is read for.
pub const MAX_ENTRIES: usize = 64;

/// A zip's entry, as its central directory lists it.
pub struct Entry {
    name: String,
    method: u16,
    crc: u32,
    packed: u64,
    size: u64,
    local: u64,
}

impl Entry {
    /// Its bytes in the zip, as they are stored.
    fn data<'a>(&self, b: &'a [u8]) -> Result<&'a [u8], String> {
        Ok(&b[self.range(b)?])
    }

    fn range(&self, b: &[u8]) -> Result<std::ops::Range<usize>, String> {
        // A stored member is copied verbatim. Check the real copy length
        // against the declared size before either project or asset reads.
        if self.method == 0 && self.packed != self.size {
            return Err(format!("a stored entry has {} bytes where the zip says {}: the file is damaged", self.packed, self.size));
        }
        let local = usize::try_from(self.local).map_err(|_| DAMAGED)?;
        if b.get(local..local.saturating_add(4)) != Some(LOCAL.as_slice()) {
            return Err(DAMAGED.into());
        }
        let start = local + 30 + u16_at(b, local + 26).ok_or(DAMAGED)? + u16_at(b, local + 28).ok_or(DAMAGED)?;
        let len = usize::try_from(self.packed).map_err(|_| DAMAGED)?;
        let end = start.checked_add(len).filter(|n| *n <= b.len()).ok_or(DAMAGED)?;
        Ok(start..end)
    }
}

const DAMAGED: &str = "it is a damaged zip";

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The entries the central directory of zip `b` lists.
fn entries(b: &[u8]) -> Result<Vec<Entry>, String> {
    // The end of the central directory: 22 bytes, and a comment of at most 65,535 after them.
    let from = b.len().saturating_sub(22 + 65_535);
    let end = (from..b.len().saturating_sub(21)).rev().find(|&i| b.get(i..i + 4) == Some(b"PK\x05\x06")).ok_or(DAMAGED)?;
    let count = u16_at(b, end + 10).ok_or(DAMAGED)?;
    let mut at = u32_at(b, end + 16).ok_or(DAMAGED)? as usize;
    let mut out = Vec::with_capacity(count.min(MAX_ENTRIES));
    for _ in 0..count.min(MAX_ENTRIES) {
        if b.get(at..at + 4) != Some(b"PK\x01\x02") {
            return Err(DAMAGED.into());
        }
        let method = u16_at(b, at + 10).ok_or(DAMAGED)? as u16;
        let crc = u32_at(b, at + 16).ok_or(DAMAGED)?;
        let packed = u64::from(u32_at(b, at + 20).ok_or(DAMAGED)?);
        let size = u64::from(u32_at(b, at + 24).ok_or(DAMAGED)?);
        let (name_len, extra, comment) =
            (u16_at(b, at + 28).ok_or(DAMAGED)?, u16_at(b, at + 30).ok_or(DAMAGED)?, u16_at(b, at + 32).ok_or(DAMAGED)?);
        let local = u64::from(u32_at(b, at + 42).ok_or(DAMAGED)?);
        let name = String::from_utf8_lossy(b.get(at + 46..at + 46 + name_len).ok_or(DAMAGED)?).into_owned();
        out.push(Entry { name, method, crc, packed, size, local });
        at += 46 + name_len + extra + comment;
    }
    Ok(out)
}

/// A zip being written: its entries' bytes, and their central directory.
#[derive(Default)]
struct Zip {
    out: Vec<u8>,
    central: Vec<u8>,
    count: u16,
}

impl Zip {
    /// An entry `name` of `data`, stored as `method` (0 stored, 8 deflated) with the checksum and size of what it holds.
    fn add(&mut self, name: &str, method: u16, data: &[u8], crc: u32, size: u64) -> Result<(), String> {
        self.add_slices(name, method, &[data], crc, size)
    }

    fn add_slices(&mut self, name: &str, method: u16, data: &[&[u8]], crc: u32, size: u64) -> Result<(), String> {
        self.header(name, method, data.iter().map(|d| d.len() as u64).sum(), crc, size)?;
        for slice in data {
            self.out.extend_from_slice(slice);
        }
        Ok(())
    }

    fn header(&mut self, name: &str, method: u16, packed: u64, crc: u32, size: u64) -> Result<(), String> {
        let too_big = || "a project file of 4 GiB or more is past what this OpenArchiStudio writes".to_string();
        let offset = u32::try_from(self.out.len()).map_err(|_| too_big())?;
        let packed = u32::try_from(packed).map_err(|_| too_big())?;
        let version = if method == ZSTANDARD { 63u16 } else { 20 };
        let size = u32::try_from(size).map_err(|_| too_big())?;
        let header = |central: bool| {
            let mut h = Vec::with_capacity(46 + name.len());
            h.extend(if central { 0x0201_4b50u32 } else { 0x0403_4b50 }.to_le_bytes());
            if central {
                h.extend(version.to_le_bytes()); // made by
            }
            h.extend(version.to_le_bytes()); // version needed
            h.extend(0x0800u16.to_le_bytes()); // the name is UTF-8
            h.extend(method.to_le_bytes());
            h.extend([0u8; 4]); // time and date: none
            h.extend(crc.to_le_bytes());
            h.extend(packed.to_le_bytes());
            h.extend(size.to_le_bytes());
            h.extend((name.len() as u16).to_le_bytes());
            h.extend(0u16.to_le_bytes()); // extra
            if central {
                h.extend([0u8; 6]); // comment length, disk, internal attributes
                h.extend(0u32.to_le_bytes()); // external attributes
                h.extend(offset.to_le_bytes());
            }
            h.extend(name.as_bytes());
            h
        };
        self.out.extend(header(false));
        self.central.extend(header(true));
        self.count += 1;
        Ok(())
    }

    fn finish(mut self) -> Result<Vec<u8>, String> {
        let at = u32::try_from(self.out.len()).map_err(|_| "a project file of 4 GiB or more is past what this OpenArchiStudio writes")?;
        let len = self.central.len() as u32;
        if u64::from(at) + u64::from(len) + 22 >= u64::from(u32::MAX) {
            return Err("a project file of 4 GiB or more is past what this OpenArchiStudio writes".into());
        }
        self.out.append(&mut self.central);
        self.out.extend(0x0605_4b50u32.to_le_bytes());
        self.out.extend([0u8; 4]); // disks
        self.out.extend(self.count.to_le_bytes());
        self.out.extend(self.count.to_le_bytes());
        self.out.extend(len.to_le_bytes());
        self.out.extend(at.to_le_bytes());
        self.out.extend(0u16.to_le_bytes()); // comment
        Ok(self.out)
    }
}

/// Where the value of key `key` of the object `json` is begins: its own key, not one of an object inside it, nor text in a string.
pub fn top_level_key(json: &str, key: &str) -> Option<usize> {
    let b = json.as_bytes();
    let quoted = format!("\"{key}\":");
    let (mut depth, mut i, mut in_string) = (0i32, 0usize, false);
    while i < b.len() {
        let c = b[i];
        if in_string {
            match c {
                b'\\' => i += 1,
                b'"' => in_string = false,
                _ => {}
            }
        } else {
            match c {
                b'"' if depth == 1 && json[i..].starts_with(&quoted) => return Some(i + quoted.len()),
                b'"' => in_string = true,
                b'{' | b'[' => depth += 1,
                b'}' | b']' => depth -= 1,
                _ => {}
            }
        }
        i += 1;
    }
    None
}

/// The JSON of the project file at `path`, zipped or not: what a test or a tool that reads a saved project as text reads.
pub fn read_to_string(path: impl AsRef<std::path::Path>) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    unpack(bytes, u64::MAX).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// `bytes` written to `path` in the way [`crate::autosave::atomic_write`] writes text: a file beside it first, then moved over it.
pub fn write(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| format!("{}: {e}", path.display()))?;
    tmp.write_all(bytes).and_then(|()| tmp.as_file().sync_all()).map_err(|e| format!("{}: {e}", path.display()))?;
    tmp.persist(path).map_err(|e| format!("{}: {}", path.display(), e.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(n: usize) -> String {
        (0..n).map(|i| format!("{{\"id\":{i},\"name\":\"wall {}\"}},", i % 97)).collect()
    }

    #[test]
    fn a_packed_project_unpacks_to_its_json_in_pieces_and_whole_and_any_inflater_reads_it() {
        for n in [0, 1, 1000, 200_000] {
            let json = text(n);
            let packed = pack(&json, 6).unwrap();
            assert!(is_zip(&packed));
            if n > 1000 {
                assert!(packed.len() * 5 < json.len(), "{} of {}", packed.len(), json.len());
            }
            assert_eq!(unpack(packed.clone(), u64::MAX).unwrap(), json, "{n}");
            // One stream, which an inflater that knows nothing of the pieces reads.
            let entries = entries(&packed).unwrap();
            let e = entries.iter().find(|e| e.name == ENTRY).unwrap();
            assert_eq!(inflate(e.data(&packed).unwrap(), u64::MAX).unwrap(), json.as_bytes(), "{n} whole");
        }
    }

    #[test]
    fn a_file_that_isnt_a_zip_is_its_own_json_and_a_damaged_or_hostile_zip_is_an_error_not_a_crash() {
        assert_eq!(unpack(b"{\"format\": 20}".to_vec(), 10).unwrap(), "{\"format\": 20}");
        let json = text(50_000);
        let packed = pack(&json, 1).unwrap();
        // More than the caller allows, whatever it inflates to.
        assert!(unpack(packed.clone(), 1000).unwrap_err().contains("past the 1000"));
        // Every byte flipped in turn somewhere in the first and last kilobytes, and every length cut off: an error or the JSON.
        for i in (0..packed.len()).step_by(97).chain(packed.len().saturating_sub(1024)..packed.len()) {
            let mut bad = packed.clone();
            bad[i] ^= 0x5a;
            if let Ok(t) = unpack(bad, u64::MAX) {
                assert_eq!(t, json, "byte {i}");
            }
        }
        for cut in (0..packed.len()).step_by(4099) {
            let _ = unpack(packed[..cut].to_vec(), u64::MAX);
        }
        assert!(unpack(b"PK\x03\x04".to_vec(), 100).is_err());
    }

    #[test]
    fn zip_buffers_choose_one_zstandard_frame_for_large_projects() {
        let json = "街".repeat(4 * PIECE);
        let packed = archive(&json).unwrap();
        let es = entries(&packed).unwrap();
        assert_eq!(es.len(), 1);
        assert_eq!(es[0].method, ZSTANDARD);
        let frame = es[0].data(&packed).unwrap();
        assert_eq!(zstd::zstd_safe::find_frame_compressed_size(frame), Ok(frame.len()));
        // Read with a standalone decoder, outside the project reader.
        assert_eq!(zstd::stream::decode_all(frame).unwrap(), json.as_bytes());
        let size = json.len() as u64;
        assert_eq!(inflated_size(&packed), Some(size));
        assert_eq!(unpack_zip(&packed, size).unwrap(), json);
        assert_eq!(unzip_files(&packed, size).unwrap(), [(ENTRY.to_owned(), json.as_bytes().to_vec())]);
        assert!(unpack_zip(&packed, size - 1).is_err());
        let small = archive("{}").unwrap();
        assert_eq!(entries(&small).unwrap()[0].method, 8);
        assert_eq!(unpack(small, 2).unwrap(), "{}");
    }

    #[test]
    fn zip_buffers_bound_zstandard_and_reject_bad_frames_and_bad_crc() {
        let data = b"[1,2]";
        let frame = zstd::stream::encode_all(&data[..], 1).unwrap();
        assert_eq!(unzstd(&frame, 5).unwrap(), data);
        for size in [0, 4, 6, 1 << 32] {
            assert!(unzstd(&frame, size).is_err());
        }
        assert!(unzstd(&frame[..frame.len() - 1], 5).is_err());
        assert!(unzstd(&frame.repeat(2), 10).is_err());
        let mut zip = Zip::default();
        zip.add(ENTRY, ZSTANDARD, &frame, 0, 5).unwrap();
        assert!(unpack(zip.finish().unwrap(), 5).unwrap_err().contains("checksum"));
    }

    #[test]
    fn zip_buffers_bound_both_index_arrays_during_deserialization() {
        let many = vec![0u64; MAX_PIECES + 1];
        for invalid in [Pieces { packed: many.clone(), raw: vec![] }, Pieces { packed: vec![], raw: many }] {
            let bytes = serde_json::to_vec(&invalid).unwrap();
            let problem = serde_json::from_slice::<Pieces>(&bytes).unwrap_err();
            assert!(problem.to_string().contains("too many pieces"));
        }
    }

    #[test]
    fn zip_buffers_reject_stored_size_mismatches_before_exposing_the_data() {
        let mut zip = Zip::default();
        zip.add(ENTRY, 0, b"actual bytes", 0, 1).unwrap();
        let bytes = zip.finish().unwrap();
        assert!(entries(&bytes).unwrap()[0].data(&bytes).is_err());
        assert!(unpack_zip(&bytes, 1).unwrap_err().contains("stored entry"));
        assert!(unzip_files(&bytes, 1).unwrap_err().contains("stored entry"));
    }

    #[test]
    fn zip_buffers_require_one_complete_stream_even_if_the_byte_counts_match() {
        let unfinished = deflate(b"XY", 6, false).unwrap();
        let p = Pieces { packed: vec![unfinished.len() as u64], raw: vec![2] };
        assert!(inflate_pieces(&unfinished, &p).is_err());
        let complete = deflate(b"XY", 6, true).unwrap();
        let p = Pieces { packed: vec![complete.len() as u64; 2], raw: vec![2; 2] };
        assert!(inflate_pieces(&complete.repeat(2), &p).is_err());
    }

    #[test]
    fn zip_buffers_reject_truncated_sync_and_trailing_bytes() {
        let mut first = deflate(b"XY", 6, false).unwrap();
        let last = deflate(b"Z", 6, true).unwrap();
        first.pop();
        let p = Pieces { packed: vec![first.len() as u64, last.len() as u64], raw: vec![2, 1] };
        first.extend_from_slice(&last);
        assert!(inflate_pieces(&first, &p).is_err());
        assert_eq!(inflate(&last, 1).unwrap(), b"Z");
        assert!(inflate(&last[..last.len() - 1], 1).is_err());
        assert!(inflate(&[last, vec![1]].concat(), 1).is_err());
    }

    #[test]
    fn zip_buffers_keep_one_deflate_stream_and_leave_no_archive_sized_spare_capacity() {
        let text = format!("{}字{}", "a".repeat(PIECE - 1), "b".repeat(200));
        for level in [0, 6] {
            let bytes = pack(&text, level).unwrap();
            let parts =
                text.as_bytes().chunks(PIECE).enumerate().map(|(i, part)| deflate(part, level, i == 1).unwrap()).collect::<Vec<_>>();
            let entries = entries(&bytes).unwrap();
            assert_eq!(entries[0].data(&bytes).unwrap(), parts.concat());
            assert_eq!(unpack(bytes.clone(), text.len() as u64).unwrap(), text);
            assert!(bytes.capacity() < bytes.len() + 1024, "{} bytes for {}", bytes.capacity(), bytes.len());
        }
    }

    #[test]
    fn zip_buffers_check_each_declared_length_even_at_the_end_of_the_stream() {
        let data = deflate(b"XY", 6, true).unwrap();
        for wrong in [0, 1, 3] {
            let p = Pieces { packed: vec![data.len() as u64], raw: vec![wrong] };
            assert!(inflate_pieces(&data, &p).is_err(), "claimed {wrong}");
        }
    }

    #[test]
    fn zip_buffers_accept_uneven_pieces_across_batches_and_check_the_combined_crc() {
        let mut pieces = Pieces::default();
        let mut text = String::new();
        let mut data = Vec::new();
        for i in 0..79 {
            let part = "abc".repeat(i % 9);
            let d = deflate(part.as_bytes(), 6, i == 78).unwrap();
            pieces.raw.push(part.len() as u64);
            pieces.packed.push(d.len() as u64);
            text.push_str(&part);
            data.extend(d);
        }
        let index = serde_json::to_vec(&pieces).unwrap();
        let archive = |crc| {
            let mut zip = Zip::default();
            zip.add(ENTRY, 8, &data, crc, text.len() as u64).unwrap();
            let mut c = Crc::new();
            c.update(&index);
            zip.add(PIECES, 0, &index, c.sum(), index.len() as u64).unwrap();
            zip.finish().unwrap()
        };
        let mut crc = Crc::new();
        crc.update(text.as_bytes());
        assert_eq!(unpack(archive(crc.sum()), text.len() as u64).unwrap(), text);
        assert!(unpack(archive(crc.sum() ^ 1), text.len() as u64).unwrap_err().contains("checksum"));
    }

    #[test]
    fn pieces_that_dont_add_up_are_inflated_whole() {
        let json = text(80_000);
        let packed = pack(&json, 6).unwrap();
        // The index says one piece too few: the entry is inflated in one go, and is still the JSON.
        let entries = entries(&packed).unwrap();
        let e = entries.iter().find(|e| e.name == ENTRY).unwrap();
        let p: Pieces = serde_json::from_slice(entries.iter().find(|e| e.name == PIECES).unwrap().data(&packed).unwrap()).unwrap();
        assert!(p.fits(e.packed, e.size) && p.packed.len() > 1);
        let fewer = Pieces { packed: p.packed[1..].to_vec(), raw: p.raw[1..].to_vec() };
        assert!(!fewer.fits(e.packed, e.size));
    }
}
