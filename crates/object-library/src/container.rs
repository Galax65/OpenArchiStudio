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
    size: u64,
    prefix: &str,
    index: &mut Catalog,
    budget: &mut Budget,
    cancelled: &dyn Fn() -> bool,
) -> Result<()> {
    let header = read_at(r, 0, 44)?;
    if &header[..4] != b"GLCF" || header[8..10] != [0, 1] || &header[24..28] != b"MAIN" || u64::from(be(&header, 40)?) + 24 != size {
        return Err("unsupported LCF header or size".into());
    }
    let mut stack = vec![Folder { path: prefix.to_string(), end: size, remaining: be(&header, 36)? }];
    let mut pos = 44;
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
                if path.to_ascii_lowercase().ends_with(".gsm") {
                    let length = end - offset;
                    if length == u64::from(be(&block, 44)?) {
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
                pos = end;
            }
            _ => return Err(format!("unknown LCF record at {pos}")),
        }
    }
    Ok(())
}
