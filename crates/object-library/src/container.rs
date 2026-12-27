//! GLCF version 1 (observed AC27). All record lengths and UTF-16 names here
//! are big endian, independently of the byte order of the embedded library part.
use super::*;

fn be(bytes: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_be_bytes(array(bytes, at)?))
}

fn name(field: &[u8]) -> Result<String> {
    let count = be(field, 8)? as usize;
    if count == 0 || count > MAX_PATH || 12 + count * 2 != field.len() {
        return Err("invalid LCF name length".into());
    }
    let units = field[12..].as_chunks::<2>().0.iter().map(|p| u16::from_be_bytes([p[0], p[1]])).collect::<Vec<_>>();
    let name = String::from_utf16(&units).map_err(|_| "invalid UTF-16 in LCF")?;
    if name == "." || name == ".." || name.contains(['/', '\\', '\0', ':']) {
        return Err("unsafe LCF path".into());
    }
    Ok(name)
}

struct Folder {
    path: String,
    end: u64,
    remaining: u32,
}

pub(super) fn catalogue(
    r: &mut (impl Read + Seek),
    range: std::ops::Range<u64>,
    prefix: &str,
    index: &mut Catalog,
    budget: &mut Budget,
    cancelled: &dyn Fn() -> bool,
) -> Result<()> {
    walk(r, range, prefix, budget, cancelled, |r, path, offset, length, stored, budget| {
        if path.to_ascii_lowercase().ends_with(".gsm") {
            if length == stored {
                index.add(r, path, offset, length, budget)?;
            } else {
                budget.take(path.len())?;
                index.entries.push(Entry {
                    source: PathBuf::new(),
                    embedded: None,
                    path,
                    offset,
                    length,
                    part: None,
                    error: Some("compressed or inconsistent library part".into()),
                });
            }
        } else {
            index.resources += 1;
        }
        Ok(())
    })
}

type Key = (String, String);
type Pictures = BTreeMap<String, Vec<u8>>;

/// The pictures named in `names`, and the parts a project places, translated with the parameters of each placement. Project
/// strings are never paths. Discard all pending entries if a container boundary is invalid.
pub fn library_assets(
    paths: &[PathBuf],
    names: &BTreeSet<String>,
    tables: &placed::Tables,
    project: &[(u128, String, &[u8])],
    partial: &mut dyn FnMut(u128, &str),
    cancelled: &dyn Fn() -> bool,
) -> Result<(Pictures, BTreeMap<Key, Vec<placed::Placed>>)> {
    let mut budget = Budget { bytes: MAX_INPUT, refs: 0, items: 0, exhausted: false };
    let mut found = BTreeMap::new();
    for path in paths {
        if found.len() == names.len() || budget.exhausted {
            break;
        }
        if cancelled() {
            return Err("cancelled".into());
        }
        let Ok(file) = File::open(path) else { continue };
        let Ok(meta) = file.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let mut r = BufReader::new(file);
        let mut pending = BTreeMap::new();
        let range = if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("libpack")) {
            let Ok(range) = libpack::library_range(&mut r, meta.len(), &mut budget, cancelled) else { continue };
            range
        } else {
            0..meta.len()
        };
        let ok = walk(&mut r, range, "", &mut budget, cancelled, |r, path, offset, length, stored, budget| {
            let leaf = path.rsplit('/').next().unwrap_or_default();
            let Some((base, ext)) = leaf.rsplit_once('.') else { return Ok(()) };
            if !matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "bmp" | "tif" | "tiff") {
                return Ok(());
            }
            let key = base.to_lowercase();
            if !names.contains(&key)
                || found.contains_key(&key)
                || pending.contains_key(&key)
                || stored == 0
                || stored > length
                || length - stored > 128
                || stored > MAX_INPUT as u64
            {
                return Ok(());
            }
            // Picture records may carry a short ASCII MIME prefix.
            let prefix = length - stored;
            if prefix != 0 && !read_at(r, offset, prefix as usize)?.starts_with(b"image/") {
                return Ok(());
            }
            budget.take(stored as usize)?;
            pending.insert(key, read_at(r, offset + prefix, stored as usize)?);
            Ok(())
        });
        if ok.is_ok() {
            found.extend(pending);
        }
    }
    if cancelled() {
        return Err("cancelled".into());
    }
    Ok((found, placed::placed_parts(paths, tables, project, partial, cancelled)?))
}

pub(super) fn walk<R: Read + Seek>(
    r: &mut R,
    range: std::ops::Range<u64>,
    prefix: &str,
    budget: &mut Budget,
    cancelled: &dyn Fn() -> bool,
    mut file: impl FnMut(&mut R, String, u64, u64, u64, &mut Budget) -> Result<()>,
) -> Result<()> {
    let size = range.end.checked_sub(range.start).filter(|n| *n >= 44).ok_or("truncated LCF header")?;
    let header = read_at(r, range.start, 44)?;
    if &header[..4] != b"GLCF" || header[8..10] != [0, 1] || &header[24..28] != b"MAIN" || u64::from(be(&header, 40)?) + 24 != size {
        return Err("unsupported LCF header or size".into());
    }
    let mut stack = vec![Folder { path: prefix.to_string(), end: range.end, remaining: be(&header, 36)? }];
    let mut pos = range.start + 44;
    while let Some(parent) = stack.last_mut() {
        if cancelled() {
            return Err("cancelled".into());
        }
        if parent.remaining == 0 {
            if pos != parent.end {
                return Err(format!("invalid LCF directory boundary at {pos}"));
            }
            stack.pop();
            continue;
        }
        parent.remaining -= 1;
        budget.items += 1;
        budget.take(0)?;
        if pos + 32 > parent.end {
            return Err("truncated LCF record".into());
        }
        let record = read_at(r, pos, 32)?;
        let end = pos + u64::from(be(&record, 16)?);
        let meta = be(&record, 24)? as usize;
        let names = be(&record, 28)? as usize;
        if !matches!(meta, 28 | 56)
            || !(12..=MAX_PATH * 2 + 12).contains(&names)
            || end > parent.end
            || pos + 20 + (meta + names) as u64 > end
        {
            return Err(format!("unsupported LCF record at {pos}"));
        }
        let block = read_at(r, pos + 20, meta + names)?;
        let local = name(&block[meta..])?;
        let path = if parent.path.is_empty() { local } else { format!("{}/{local}", parent.path) };
        if path.len() > MAX_PATH {
            return Err("LCF path too long".into());
        }
        let offset = pos + 20 + (meta + names) as u64;
        match &record[..4] {
            b"FLDR" if meta == 28 => {
                if stack.len() >= 64 {
                    return Err("LCF folder nesting limit".into());
                }
                stack.push(Folder { path, end, remaining: be(&record, 12)? });
                pos = offset;
            }
            b"FILE" if meta == 56 => {
                file(r, path, offset, end - offset, u64::from(be(&block, 44)?), budget)?;
                pos = end;
            }
            _ => return Err(format!("unknown LCF record at {pos}")),
        }
    }
    Ok(())
}
