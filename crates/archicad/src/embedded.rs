//! AC27 embedded library records. Treat every path component as data.
//! Only a requested picture may be decoded. Library scripts are never run.
use super::{Data, Result, require};

pub(super) fn file<'a>(v: Data<'a>) -> Result<Option<(String, &'a [u8])>> {
    let count = v.int(69)?;
    require((1..=128).contains(&count), "library path depth")?;
    let mut pos = 73;
    let mut leaf = String::new();
    for i in 0..count {
        let n = v.int(pos + 2)?;
        require((6..=8198).contains(&n), "library name size")?;
        let component = Data(v.bytes(pos + 6, n)?);
        if i + 1 == count {
            leaf = component.text(2)?;
        }
        pos += 6 + n;
    }
    if v.int(pos + 4)? == 0 {
        return Ok(None);
    }
    require(v.int(pos + 4)? == 1 && v.byte(pos + 8)? == 1, "library file encoding")?;
    let n = v.int(pos + 13)?;
    let bytes = v.bytes(pos + 17, n)?;
    require(v.0.len() - pos - 17 - n == 40, "library file extent")?;
    Ok(Some((leaf, bytes)))
}

// The embedded library can carry little-endian baseline TIFF alongside
// PNG and JPEG. Support chunky RGB8 with one uncompressed strip. Reject
// other layouts instead of accidentally importing a thumbnail or EXIF.
fn tile(bytes: &[u8]) -> Result<Vec<u8>> {
    let v = Data(bytes);
    let at = v.int(4)?;
    let n = v.short(at)?;
    require(n <= 256, "TIFF directory")?;
    let entries = v.bytes(at + 2, n * 12)?;
    let read = |key| -> Result<Option<usize>> {
        for entry in entries.as_chunks::<12>().0.iter().map(|entry| Data(entry)) {
            if entry.short(0)? == key {
                let count = entry.int(4)?;
                if key == 258 && (count == 3 || count == 4) && entry.short(2)? == 3 {
                    let bits = v.bytes(entry.int(8)?, 2 * count)?;
                    require(bits.as_chunks().0.iter().all(|p| *p == [8, 0]), "TIFF sample size")?;
                    return Ok(Some(count));
                }
                require(count == 1, "TIFF multiple values")?;
                return match entry.short(2)? {
                    3 => entry.short(8).map(Some),
                    4 => entry.int(8).map(Some),
                    _ => Err("TIFF field type".into()),
                };
            }
        }
        Ok(None)
    };
    let field = |key| read(key)?.ok_or_else(|| format!("missing TIFF field {key}"));
    let (w, h, c) = (field(256)?, field(257)?, field(277)?);
    require(
        (1..=8192).contains(&w)
            && (1..=8192).contains(&h)
            && w * h <= 16_000_000
            && matches!(c, 3 | 4)
            && field(258)? == c
            && field(262)? == 2
            && read(259)?.unwrap_or(1) == 1
            && read(274)?.unwrap_or(1) == 1
            && read(284)?.unwrap_or(1) == 1
            && read(278)?.unwrap_or(h) >= h
            && field(279)? == w * h * c
            && (c == 3 || read(338)?.unwrap_or(0) == 0),
        "unsupported TIFF layout",
    )?;
    let strip = v.bytes(field(273)?, w * h * c)?;
    let mut pixmap = tiny_skia::Pixmap::new(w as u32, h as u32).ok_or("TIFF size")?;
    // ExtraSamples 0 is an unspecified channel, not alpha.
    for (out, pixel) in pixmap.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(strip.chunks_exact(c)) {
        out[..3].copy_from_slice(&pixel[..3]);
        out[3] = 255;
    }
    pixmap.encode_png().map_err(|e| e.to_string())
}

pub(super) fn picture(name: &str, bytes: &[u8], side: usize) -> Result<openarchistudio_core::texture::Picture> {
    let converted;
    let data = if bytes.starts_with(b"II*\0") {
        converted = tile(bytes)?;
        &converted[..]
    } else {
        bytes
    };
    openarchistudio_core::texture::Picture::import_within(name, data, side)
}
