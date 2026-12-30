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
    globals: &mut placed::ModelGlobals<'_>,
    project: &[(u128, String, &[u8])],
    partial: &mut dyn FnMut(u128, &str),
    cancelled: &dyn Fn() -> bool,
) -> Result<(Pictures, BTreeMap<Key, Vec<placed::Placed>>)> {
    let mut found = pictures(paths, names, false, cancelled)?;
    let mut tiles = Pictures::new();
    let placed = placed::with_assets(paths, tables, globals, project, partial, cancelled, Some(&mut tiles))?;
    for (name, data) in tiles {
        // NUL is excluded from a library path. Do not mix these with
        // page fills or surfaces resolved by the original reader.
        found.insert(format!("\0tile:{name}"), data);
    }
    Ok((found, placed))
}

pub(super) fn tile_pictures<'a>(
    catalog: &Catalog,
    paths: &[PathBuf],
    rows: impl Iterator<Item = &'a serde_json::Value>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Pictures> {
    let wanted = tile_names(rows);
    if (1..=64).contains(&wanted.len()) { selected(catalog, paths, &wanted, cancelled) } else { Ok(Pictures::new()) }
}

fn selected(catalog: &Catalog, paths: &[PathBuf], wanted: &BTreeSet<String>, cancelled: &dyn Fn() -> bool) -> Result<Pictures> {
    let external = wanted.iter().filter(|name| !name.starts_with('\0')).cloned().collect::<BTreeSet<_>>();
    let mut found = if external.is_empty() { Pictures::new() } else { pictures(paths, &external, true, cancelled)? };
    let mut left = (16usize << 20).saturating_sub(found.values().map(Vec::len).sum());
    for key in wanted.iter().filter(|name| name.starts_with("\0gsm:")) {
        if cancelled() {
            return Err("cancelled".into());
        }
        let Some(id) = key.rsplit_once(':').and_then(|(_, n)| n.parse().ok()) else { continue };
        let mut sources = catalog
            .entries
            .iter()
            .filter(|entry| entry.part.as_ref().is_some_and(|p| p.pictures.contains_key(&id) && source::picture_key(p, id) == *key));
        if let Some(owner) = sources.next()
            && sources.next().is_none()
            && let Some(data) = source::picture(owner, id, left)
        {
            left -= data.len();
            found.insert(key.clone(), data);
        }
    }
    Ok(found)
}

/// Picture names used by surface choices. More than 64 means the whole batch is over budget.
pub fn tile_names<'a>(rows: impl Iterator<Item = &'a serde_json::Value>) -> BTreeSet<String> {
    let mut wanted = BTreeSet::new();
    'rows: for row in rows {
        for group in row["surface_tiles"].as_array().into_iter().flatten() {
            for tile in group["tiles"].as_array().into_iter().flatten() {
                if let Some(name) = tile["file"].as_str() {
                    wanted.insert(name.to_owned());
                    if wanted.len() > 64 {
                        break 'rows;
                    }
                }
            }
        }
    }
    wanted
}

/// A streaming library build cannot retain thousands of definitions while it
/// waits for picture names. Remember both hits and misses across batches.
#[derive(Default)]
pub(super) struct StreamPictures {
    checked: BTreeSet<String>,
    found: Pictures,
    bytes: usize,
}

impl StreamPictures {
    pub(super) fn for_part(
        &mut self,
        catalog: &Catalog,
        paths: &[PathBuf],
        features: &serde_json::Value,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Pictures> {
        let wanted = tile_names(std::iter::once(features));
        if wanted.is_empty() || wanted.len() > 64 {
            return Ok(Pictures::new());
        }
        let missing: BTreeSet<_> = wanted.difference(&self.checked).cloned().collect();
        if !missing.is_empty() && self.checked.len() + missing.len() <= 64 && self.bytes < 16 << 20 {
            let tiles = selected(catalog, paths, &missing, cancelled)?;
            self.checked.extend(missing);
            for (name, data) in tiles {
                if self.bytes + data.len() <= 16 << 20 {
                    self.bytes += data.len();
                    self.found.insert(name, data);
                }
            }
        }
        Ok(wanted.into_iter().filter_map(|name| Some((name.clone(), self.found.get(&name)?.clone()))).collect())
    }
}

fn pictures(paths: &[PathBuf], names: &BTreeSet<String>, unique_tile: bool, cancelled: &dyn Fn() -> bool) -> Result<Pictures> {
    read_pictures(paths, names, unique_tile, cancelled, |path| {
        let file = File::open(path).ok()?;
        let meta = file.metadata().ok()?;
        meta.is_file().then(|| (BufReader::new(file), meta.len()))
    })
}

fn read_pictures<R: Read + Seek>(
    paths: &[PathBuf],
    names: &BTreeSet<String>,
    unique_tile: bool,
    cancelled: &dyn Fn() -> bool,
    open: impl Fn(&Path) -> Option<(R, u64)>,
) -> Result<Pictures> {
    let mut budget = Budget { bytes: MAX_INPUT, refs: 0, items: 0, exhausted: false };
    let mut inspected = 0;
    let mut matches = BTreeSet::new();
    let mut ambiguous = BTreeSet::new();
    let mut limit = 16usize << 20;
    let mut found = BTreeMap::new();
    for path in paths {
        if (!unique_tile && found.len() == names.len()) || budget.exhausted {
            break;
        }
        if cancelled() {
            return Err("cancelled".into());
        }
        let Some((mut r, len)) = open(path) else { continue };
        let mut pending = BTreeMap::new();
        let range = if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("libpack")) {
            let Ok(range) = libpack::library_range(&mut r, len, &mut budget, cancelled) else { continue };
            range
        } else {
            0..len
        };
        let ok = walk(&mut r, range, "", &mut budget, cancelled, |r, path, offset, length, stored, budget| {
            let leaf = path.rsplit('/').next().unwrap_or_default();
            let Some((base, ext)) = leaf.rsplit_once('.') else { return Ok(()) };
            if !matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "bmp" | "tif" | "tiff") {
                return Ok(());
            }
            let key = base.to_lowercase();
            if unique_tile && names.contains(&key) {
                if !matches.insert(key.clone()) {
                    ambiguous.insert(key);
                    return Ok(());
                }
                if !matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png") {
                    return Ok(());
                }
            }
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
            if unique_tile {
                let Some(next) = limit.checked_sub(stored as usize) else {
                    budget.exhausted = true;
                    return Err("tile budget exceeded".into());
                };
                limit = next;
            }
            pending.insert(key, read_at(r, offset + prefix, stored as usize)?);
            Ok(())
        });
        if ok.is_ok() {
            inspected += 1;
            found.extend(pending);
        }
    }
    if cancelled() {
        return Err("cancelled".into());
    }
    if unique_tile {
        // A missing or malformed container could hold a second match.
        if budget.exhausted || inspected != paths.len() {
            found.clear();
        }
        found.retain(|name, data| {
            !ambiguous.contains(name) && (data.starts_with(b"\xff\xd8\xff") || data.starts_with(b"\x89PNG\r\n\x1a\n"))
        });
    }
    Ok(found)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_picture_uses_section_identifiers_and_rechecks_embedded_payloads() {
        let mut gsm = vec![0_u8; 128 + 16 * 4];
        gsm[..2].copy_from_slice(b"WW");
        gsm[36] = 4;
        gsm[48..52].copy_from_slice(b"DAEH");
        gsm[52] = 128;
        gsm[56] = 64;
        for (i, id) in [17_u32, 4, 17, 0].into_iter().enumerate() {
            let tag = if id == 0 { b"FFIG" } else { b"PLDG" };
            let at = gsm.len() as u32;
            let row = &mut gsm[128 + i * 16..144 + i * 16];
            row[..4].copy_from_slice(tag);
            row[4..8].copy_from_slice(&at.to_le_bytes());
            row[8] = 35;
            row[12..].copy_from_slice(&id.to_le_bytes());
            gsm.extend(tag);
            gsm.extend(b"WW\x13\0");
            gsm.extend(35_u32.to_le_bytes());
            gsm.extend(id.to_le_bytes());
            gsm.extend(b"image/png\0\x89PNG\r\n\x1a\n");
            gsm.push(i as u8);
        }
        let mut budget = Budget { bytes: MAX_INPUT, refs: 0, items: 0, exhausted: false };
        let part = binary::part(&mut std::io::Cursor::new(&gsm), 0, gsm.len() as u64, &mut budget, None).unwrap();
        let read = |file: &[u8], id, bytes| {
            let entry = Entry { embedded: Some(Embedded::Project(file)), part: Some(part.clone()), ..Entry::default() };
            source::picture(&entry, id, bytes)
        };
        assert_eq!(read(&gsm, 4, 9).unwrap().last(), Some(&1));
        assert_eq!(read(&gsm, 0, 9).unwrap().last(), Some(&3));
        assert!(read(&gsm, 17, 9).is_none());
        assert!(read(&gsm, 4, 8).is_none());
        gsm[128 + 64 + 35 + 12] = 3;
        assert!(read(&gsm, 4, 9).is_none());
    }

    #[test]
    fn part_picture_needs_a_unique_match_in_a_complete_catalogue() {
        use std::io::Cursor;
        let jpeg = include_bytes!("../../formats/testdata/gradient.jpg");
        let name = "Cloth.jpg";
        let mut file = vec![0; 44 + 20 + 56 + 12];
        file[..4].copy_from_slice(b"GLCF");
        file[9] = 1;
        file[24..28].copy_from_slice(b"MAIN");
        file[39] = 1;
        file[44..48].copy_from_slice(b"FILE");
        file[44 + 27] = 56;
        file[44 + 31] = (12 + 2 * name.len()) as u8;
        file[108..112].copy_from_slice(&(jpeg.len() as u32).to_be_bytes());
        file[131] = name.len() as u8;
        file.extend(name.encode_utf16().flat_map(u16::to_be_bytes));
        file.extend(jpeg);
        let size = file.len() as u32;
        file[40..44].copy_from_slice(&(size - 24).to_be_bytes());
        file[60..64].copy_from_slice(&(size - 44).to_be_bytes());
        let scan = |paths: &[PathBuf], strict| {
            read_pictures(paths, &BTreeSet::from(["cloth".into()]), strict, &|| false, |path| {
                let data = match path.to_str()? {
                    "missing" => return None,
                    "corrupt" => &file[..43],
                    _ => &file[..],
                };
                Some((Cursor::new(data), data.len() as u64))
            })
            .unwrap()
        };
        assert_eq!(scan(&["a".into()], true)["cloth"], jpeg.as_slice());
        for other in ["missing", "corrupt", "b"] {
            let both = ["a".into(), other.into()];
            assert!(scan(&both, true).is_empty());
            assert_eq!(scan(&both, false)["cloth"], jpeg.as_slice());
        }
    }
}
