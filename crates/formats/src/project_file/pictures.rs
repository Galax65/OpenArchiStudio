//! One stored ZIP member holds the original PNG/JPEG files in ID order.
//! Its bounded JSON index replaces the images map only in the container.
//! Lengths imply the offsets. No links to paths outside this document.
use super::*;
use crate::memory::Budget;
use crate::texture::{FinishTile, MAX_BYTES, Picture};
use std::collections::BTreeMap;
use std::ops::Range;

pub(super) const ENTRY_NAME: &str = "images.bin";
const INDEX_BYTES: usize = 16 << 20;
const MAX_FILES: usize = 1 << 16;
const INVALID: &str = "invalid project picture index";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    id: String,
    name: String,
    bytes: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tile: Option<FinishTile>,
}

impl File {
    fn picture(&self, image: &[u8]) -> Result<Picture, String> {
        match self.tile {
            Some(tile) => Ok(tile.picture().clone()),
            None => Picture::from_project(self.name.clone(), image.to_vec()),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    version: u8,
    #[serde(deserialize_with = "file_list")]
    files: Vec<File>,
}

// Enforce the count as we go. A small, invalid JSON entry must not make
// the parser materialize an arbitrarily large vector of file records.
fn file_list<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Vec<File>, D::Error> {
    struct Files;
    impl<'de> serde::de::Visitor<'de> for Files {
        type Value = Vec<File>;

        fn expecting(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
            out.write_str("a list of picture files in ID order")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut rows = Vec::<File>::new();
            while let Some(file) = seq.next_element::<File>()? {
                if rows.len() == MAX_FILES
                    || (file.bytes == 0) != file.tile.is_some()
                    || file.bytes > MAX_BYTES
                    || rows.last().is_some_and(|p| p.id >= file.id)
                {
                    return Err(serde::de::Error::custom(INVALID));
                }
                rows.push(file);
            }
            Ok(rows)
        }
    }
    de.deserialize_seq(Files)
}

/// Keep the ordinary single member for small images and unusually large
/// catalogs. Allow for escaping every byte of both names when sizing.
pub fn store_pictures(images: &BTreeMap<String, Picture>) -> bool {
    if images.len() > MAX_FILES {
        return false;
    }
    let mut index = 64usize;
    let mut sum = 0usize;
    for (id, picture) in images {
        index = index.saturating_add(64).saturating_add(id.len().saturating_add(picture.name().len()).saturating_mul(6));
        if picture.finish_tile().is_none() {
            sum = sum.saturating_add(picture.file().len());
        }
    }
    index <= INDEX_BYTES && sum > PIECE
}

/// Insert the index after materials, just where the serializer normally
/// writes the pictures, so text extraction reproduces the original bytes.
pub fn archive_pictures(mut text: String, images: &BTreeMap<String, Picture>) -> Result<Vec<u8>, String> {
    let at = top_level_key(&text, "materials").ok_or(INVALID)?;
    let mut preceding = serde_json::Deserializer::from_str(&text[at..]).into_iter::<serde::de::IgnoredAny>();
    preceding.next().ok_or(INVALID)?.map_err(|e| e.to_string())?;
    let at = at + preceding.byte_offset();
    let mut files = Vec::with_capacity(images.len());
    let mut data = Vec::with_capacity(images.len());
    for (id, picture) in images {
        let tile = picture.finish_tile();
        let bytes = if tile.is_some() { &[][..] } else { picture.file() };
        files.push(File { id: id.clone(), name: picture.name().into(), bytes: bytes.len(), tile });
        data.push(bytes);
    }
    let index = serde_json::to_string(&Index { version: 1, files }).map_err(|e| e.to_string())?;
    if images.is_empty() || images.len() > MAX_FILES || index.len() > INDEX_BYTES {
        return Err(INVALID.into());
    }
    text.insert_str(at, &format!(",\"images\":{index}"));
    compressed(text, &data)
}

/// Bound even an explicit extraction of the self-contained JSON. The
/// index's field names more than cover per-file Base64 padding.
pub(super) fn logical_size(entries: &[Entry]) -> Option<u64> {
    let text = entries.iter().find(|e| e.name == ENTRY)?.size;
    let files = entries.iter().find(|e| e.name == ENTRY_NAME).map_or(0, |e| e.size);
    text.checked_add(files.div_ceil(3) * 4)
}

// Our two-member container emits complete local headers. Check both
// copies of the sizes and names before accepting a binary attachment.
fn local(entry: &Entry, bytes: &[u8]) -> Result<Range<usize>, String> {
    let range = entry.range(bytes)?;
    let at = usize::try_from(entry.local).map_err(|_| DAMAGED)?;
    if !matches!(u16_at(bytes, at + 6), Some(0 | 0x800))
        || u16_at(bytes, at + 8) != Some(usize::from(entry.method))
        || u32_at(bytes, at + 14) != Some(entry.crc)
        || u32_at(bytes, at + 18).map(u64::from) != Some(entry.packed)
        || u32_at(bytes, at + 22).map(u64::from) != Some(entry.size)
        || u16_at(bytes, at + 26) != Some(entry.name.len())
        || bytes.get(at + 30..at + 30 + entry.name.len()) != Some(entry.name.as_bytes())
    {
        return Err(DAMAGED.into());
    }
    Ok(range)
}

pub(super) fn members(bytes: &[u8], most: u64) -> Result<(String, Option<Range<usize>>), String> {
    let entries = entries(bytes)?;
    let Some(files) = entries.iter().find(|e| e.name == ENTRY_NAME) else {
        return unpack_text(bytes, &entries, most).map(|text| (text, None));
    };
    let project = entries.iter().find(|e| e.name == ENTRY).ok_or(DAMAGED)?;
    if entries.len() != 2 || files.method != 0 || files.size == 0 || files.size + project.size > most {
        return Err("invalid or oversized project picture member".into());
    }
    let range = local(files, bytes)?;
    let main = local(project, bytes)?;
    if project.local < range.end as u64 && files.local < main.end as u64 {
        return Err(DAMAGED.into());
    }
    let mut crc = Crc::new();
    crc.update(&bytes[range.clone()]);
    if crc.sum() != files.crc {
        return Err("the project pictures don't match their checksum".into());
    }
    Ok((unpack_text(bytes, &entries, most - files.size)?, Some(range)))
}

/// Release the ZIP allocation when the image section has been read.
/// No individual picture or undo record retains the entire archive.
pub struct PictureFiles {
    zip: Vec<u8>,
    range: Range<usize>,
}

/// Plain files and archives without the binary member take the ordinary path.
pub fn unpack_parts(bytes: Vec<u8>, most: u64) -> Result<(String, Option<PictureFiles>), String> {
    if !is_zip(&bytes) {
        return unpack(bytes, most).map(|text| (text, None));
    }
    let (text, files) = members(&bytes, most)?;
    Ok((text, files.map(|range| PictureFiles { zip: bytes, range })))
}

fn index(text: &str, bytes: usize) -> Result<Index, String> {
    if text.len() > INDEX_BYTES {
        return Err(INVALID.into());
    }
    let value: Index = serde_json::from_str(text).map_err(|e| format!("{INVALID}: {e}"))?;
    if value.version != 1 || value.files.is_empty() {
        return Err(INVALID.into());
    }
    let mut left = bytes;
    for file in &value.files {
        left = left.checked_sub(file.bytes).ok_or(INVALID)?;
    }
    if left != 0 {
        return Err(INVALID.into());
    }
    Ok(value)
}

// A 16 MP JPEG can need about 12 bytes/pixel including working
// buffers. Leave room for two decoders, two files (32 MiB each) and
// overhead. This is a scheduling threshold, never a replacement for
// the project's live meter and the decoders' own size limits.
fn spare_decoder(budget: &Budget) -> bool {
    budget.left().is_some_and(|room| room >= 512 << 20)
}

/// Two jobs at most. A sibling Rayon task can be reading the object
/// definitions. Claim the next ID under the lock, never decode under it.
/// If headroom shrinks the first worker drains the remainder alone.
fn read_pair<'a>(files: impl Iterator<Item = (File, &'a [u8])> + Send, budget: &Budget) -> Result<BTreeMap<String, Picture>, String> {
    let queue = std::sync::Mutex::new(Some(files));
    let pending = || queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let work = |extra: bool| {
        let mut done = BTreeMap::new();
        while !extra || spare_decoder(budget) {
            let item = pending().as_mut().and_then(Iterator::next);
            let Some((file, image)) = item else { break };
            let decoded = budget.check().and_then(|()| file.picture(image));
            match decoded {
                Ok(picture) => {
                    done.insert(file.id, picture);
                }
                Err(reason) => {
                    *pending() = None;
                    return Err((file.id, reason));
                }
            }
        }
        Ok(done)
    };
    let (first, second) = rayon::join(|| work(false), || work(true));
    budget.check()?;
    match (first, second) {
        (Ok(mut a), Ok(mut b)) => {
            a.append(&mut b);
            Ok(a)
        }
        // The index validated strict ID order before the first dispatch.
        (Err(a), Err(b)) => Err(a.min(b).1),
        (Err(e), _) | (_, Err(e)) => Err(e.1),
    }
}

impl PictureFiles {
    pub fn estimated_json_bytes(&self) -> usize {
        self.range.len().div_ceil(3).saturating_mul(4)
    }

    pub fn read(self, text: &str, budget: &Budget) -> Result<BTreeMap<String, Picture>, String> {
        budget.check()?;
        let mut data = &self.zip[self.range];
        let files = index(text, data.len())?.files;
        let paired = files.len() > 1 && data.len() >= 8 << 20 && rayon::current_num_threads() > 2 && spare_decoder(budget);
        let jobs = files.into_iter().map(move |file| {
            let (image, rest) = data.split_at(file.bytes);
            data = rest;
            (file, image)
        });
        if paired {
            return read_pair(jobs, budget);
        }
        let mut result = BTreeMap::new();
        for (file, image) in jobs {
            budget.check()?;
            let picture = file.picture(image)?;
            result.insert(file.id, picture);
        }
        budget.check()?;
        Ok(result)
    }
}

/// Explicit text extraction for tools. The normal open never has to
/// reconstruct the Base64 data, parse it back, or build an image DOM.
pub(super) fn restore(text: &str, mut data: &[u8], most: u64) -> Result<String, String> {
    // Require exactly one top-level field, even when keys are escaped.
    // Borrow its span to preserve every other byte of the original JSON.
    #[derive(Deserialize)]
    struct Section<'a> {
        #[serde(borrow)]
        images: &'a serde_json::value::RawValue,
    }
    if !text.trim_start().starts_with('{') {
        return Err(INVALID.into());
    }
    let section: Section<'_> = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let raw = section.images.get();
    let start = raw.as_ptr().addr().checked_sub(text.as_ptr().addr()).ok_or(INVALID)?;
    let end = start.checked_add(raw.len()).ok_or(INVALID)?;
    if text.get(start..end) != Some(raw) {
        return Err(INVALID.into());
    }
    let index = index(raw, data.len())?;
    let mut out = String::new();
    let reserve = text.len().checked_add(data.len().div_ceil(3).checked_mul(4).ok_or(INVALID)?).ok_or(INVALID)?;
    out.try_reserve_exact(reserve.min(usize::try_from(most).unwrap_or(usize::MAX))).map_err(|e| e.to_string())?;
    out.push_str(&text[..start]);
    out.push('{');
    for (i, file) in index.files.into_iter().enumerate() {
        let (image, rest) = data.split_at(file.bytes);
        let id = serde_json::to_string(&file.id).map_err(|e| e.to_string())?;
        let name = serde_json::to_string(&file.name).map_err(|e| e.to_string())?;
        if i != 0 {
            out.push(',');
        }
        out.push_str(&id);
        if let Some(tile) = file.tile {
            out.push(':');
            out.push_str(&serde_json::to_string(tile.picture()).map_err(|e| e.to_string())?);
            if out.len() as u64 + 1 + (text.len() - end) as u64 > most {
                return Err("the project pictures exceed the text extraction limit".into());
            }
            continue;
        }
        out.push_str(":{\"name\":");
        out.push_str(&name);
        out.push_str(",\"png\":\"");
        if out.len() as u64 + 4 * (file.bytes as u64).div_ceil(3) + 3 + (text.len() - end) as u64 > most {
            return Err("the project pictures exceed the text extraction limit".into());
        }
        out.push_str(&crate::commands::base64(image));
        out.push_str("\"}");
        data = rest;
    }
    out.push('}');
    out.push_str(&text[end..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_picture_members_preserve_original_files_and_plain_text() {
        let png = tiny_skia::Pixmap::new(4, 3).unwrap().encode_png().unwrap();
        let jpg = include_bytes!("../../testdata/gradient.jpg");
        let images = BTreeMap::from([
            ("a:)".to_owned(), Picture::from_file("A, \"name\"", png).unwrap()),
            ("β\\b".to_owned(), Picture::from_file("Étage", jpg.to_vec()).unwrap()),
        ]);
        assert!(!store_pictures(&images));
        let text = r#"{"materials":{"ink":{"images":[]}},"objects":{}}"#;
        let plain = text.replace("\"objects\":", &format!("\"images\":{},\"objects\":", serde_json::to_string(&images).unwrap()));
        let mut archive = archive_pictures(text.into(), &images).unwrap();
        let max = inflated_size(&archive).unwrap();
        assert!(max >= plain.len() as u64);
        assert_eq!(unpack_zip(&archive, plain.len() as u64).unwrap(), plain);
        assert!(unpack_zip(&archive, plain.len() as u64 - 1).is_err());
        let (compact, files) = unpack_parts(archive.clone(), max).unwrap();
        assert!(!compact.contains("\"png\""));
        let start = top_level_key(&compact, "images").unwrap();
        let mut de = serde_json::Deserializer::from_str(&compact[start..]).into_iter::<&serde_json::value::RawValue>();
        let catalog = de.next().unwrap().unwrap().get();
        let files = files.unwrap();
        let bytes = &files.zip[files.range.clone()];
        let extra = format!(r#"{}, "im\u0061ges":{{}}}}"#, &compact[..compact.len() - 1]);
        assert!(restore(&extra, bytes, u64::MAX).is_err());
        let spaced = |s: &str| s.replace("\"images\":", "\"images\" : ");
        assert_eq!(restore(&spaced(&compact), bytes, u64::MAX).unwrap(), spaced(&plain));
        let pos = files.range.start;
        assert_eq!(files.read(catalog, &Budget::none()).unwrap(), images);
        assert!(unpack_parts(archive.clone(), 1).is_err());
        for entry in entries(&archive).unwrap() {
            for field in [6, 8, 14, 18, 22, 30] {
                let mut damaged = archive.clone();
                damaged[entry.local as usize + field] ^= 1;
                assert!(unpack_parts(damaged, max).is_err());
            }
        }
        archive[pos] ^= 1;
        assert!(unpack_parts(archive, max).is_err());
    }

    #[test]
    fn project_picture_members_pair_keeps_order_and_finishes_when_room_shrinks() {
        use crate::memory::{MARGIN, Meter};
        use std::sync::atomic::{AtomicUsize, Ordering};
        static USED: AtomicUsize = AtomicUsize::new(0);
        let meter = Meter { used: || USED.load(Ordering::Relaxed), free: || Some(MARGIN + (512 << 20)) };
        let budget = Budget::with(&meter, 0, 1).unwrap().unwrap();
        assert!(!spare_decoder(&Budget::none()));
        assert!(spare_decoder(&budget));
        let jpg = include_bytes!("../../testdata/gradient.jpg").as_slice();
        let data = [("a", jpg), ("b", jpg), ("c", jpg), ("d", jpg)];
        let job = |(id, bytes): (&str, &'static [u8])| (File { id: id.into(), name: id.into(), bytes: bytes.len(), tile: None }, bytes);
        let images = read_pair(data.into_iter().map(job).inspect(|_| USED.store(1, Ordering::Relaxed)), &budget).unwrap();
        assert!(!spare_decoder(&budget));
        assert_eq!(images.len(), 4);
        for (id, image) in images {
            assert_eq!(image.name(), id);
            assert_eq!(image.file(), jpg);
        }
        USED.store(0, Ordering::Relaxed);
        let corrupt = [("a", jpg), ("b", b"broken".as_slice()), ("c", b"torn".as_slice())];
        let error = read_pair(corrupt.into_iter().map(job), &budget).unwrap_err();
        assert!(error.contains("picture `b`"), "{error}");
        let progress = std::sync::Arc::new(crate::progress::Progress::new());
        progress.cancel();
        let stopped = budget.watched(Some(progress));
        assert_eq!(read_pair(data.into_iter().map(job), &stopped).unwrap_err(), stopped.check().unwrap_err());
    }

    #[test]
    fn project_picture_members_reject_duplicates_truncation_oversize_and_foreign_formats() {
        let raw = r#"{"version":1,"files":[{"id":"a","name":"A","bytes":4},{"id":"b","name":"A","bytes":6}]}"#;
        assert!(index(raw, 10).is_ok());
        assert!(index(raw, 9).is_err());
        assert!(index(raw, 11).is_err());
        for malformed in [
            raw.replace("\"b\"", "\"a\""),
            raw.replace("\"a\"", "\"z\""),
            raw.replace(":1,", ":2,"),
            raw.replace(":4}", ":0}"),
            raw.replace(":4}", ":4294967295}"),
            raw.replace("\"id\"", "\"uri\""),
        ] {
            assert!(index(&malformed, 10).is_err(), "{malformed}");
        }
        let files = PictureFiles { zip: vec![0; 10], range: 0..10 };
        assert!(files.read(raw, &Budget::none()).is_err());
    }
}
