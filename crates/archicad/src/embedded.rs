//! Embedded and archived library records. Treat every path component as data.
//! Pictures and library parts are read from their bounded payloads in memory.
use super::{Data, Result, require};

pub(super) fn file<'a>(v: Data<'a>) -> Result<Option<(String, &'a [u8])>> {
    if v.id(0)? == ARCHIVED {
        return archived(v);
    }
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

// Archive assets use a second class, with a MIME envelope instead of
// the component list. Keep the opaque byte order used by the ROF directory.
pub(super) const ARCHIVED: super::Id = 0x2cf8aa6f31c18b4fb1d99706144935dd;

fn archived<'a>(record: Data<'a>) -> Result<Option<(String, &'a [u8])>> {
    fn field<'a>(v: &mut Data<'a>) -> Result<String> {
        require(v.short(0)? == 1, "archive text encoding")?;
        let n = v.int(2)?;
        require(n <= 4096, "archive text length")?;
        let value = v.text(2)?;
        *v = Data(&v.0[6 + 2 * n..]);
        Ok(value)
    }

    // Only the declared frame belongs to the asset; never scan trailing
    // metadata for a magic number or interpret the name as a disk path.
    let frame = Data(record.bytes(39, record.int(35)?)?);
    require(frame.bytes(0, 5)? == [1, 0, 3, 0, 0], "archive asset version")?;
    let mut fields = Data(&frame.0[5..]);
    let leaf = field(&mut fields)?;
    let mime = field(&mut fields)?;
    if !matches!(mime.as_str(), "model/vnd.gs-gdl" | "gs/gdl" | "image/png" | "image/jpeg" | "image/tiff") {
        return Ok(None);
    }
    let (stem, ext) = leaf.rsplit_once('.').ok_or("archive asset extension")?;
    require(!leaf.contains(['/', '\\', ':']) && !leaf.chars().any(char::is_control) && !stem.trim().is_empty(), "archive asset name")?;
    let envelope = fields.bytes(0, 8)?;
    let n = fields.int(28)?;
    require(n > 0 && n == fields.0.len() - 32, "archive asset extent")?;
    let part = Data(&fields.0[32..]);
    let ext = ext.to_ascii_lowercase();
    if mime == "gs/gdl" {
        // Standalone library scripts are reported separately. The envelope
        // alone cannot distinguish them from binary parts.
        require(ext == "gdl" && envelope == b"\0\0\0\0CASG", "archive script envelope")?;
        return Ok(Some((leaf, part.0)));
    }
    if mime != "model/vnd.gs-gdl" {
        let valid = match (mime.as_str(), ext.as_str()) {
            ("image/png", "png") => part.0.starts_with(b"\x89PNG\r\n\x1a\n"),
            ("image/jpeg", "jpg" | "jpeg") => part.0.starts_with(b"\xff\xd8\xff"),
            ("image/tiff", "tif" | "tiff") => part.0.starts_with(b"II*\0"),
            _ => false,
        };
        require(envelope == [0; 8] && valid, "archive picture envelope")?;
        return Ok(Some((leaf, part.0)));
    }
    require(ext == "gsm" && n >= 128, "archive GSM name or size")?;
    require(matches!(envelope, b"MYSGCASG" | b"\0\0\0\0CASG"), "archive GSM envelope")?;
    require(
        matches!(part.bytes(0, 4)?, b"WW-\0" | b"WW.\0")
            && part.bytes(40, 3)? == b"MYS"
            && matches!(part.0[43], b'D' | b'G' | b'M' | b'R' | b'W')
            && (part.bytes(44, 4)? == b"CASG" || part.int(44)? == 0)
            && part.bytes(48, 4)? == b"DAEH"
            && part.int(52)? == 128
            && part.int(36)? > 0,
        "archive GSM header",
    )?;
    // The usual GSM reader checks the section table and data intervals.
    // The library catalog uses the part GUID and revision from these bytes,
    // never the archive object's id.
    Ok(Some((leaf, part.0)))
}

#[cfg(test)]
mod archive_tests {
    use super::*;

    fn framed(name: &str, mime: &str, envelope: &[u8; 8], payload: &[u8]) -> Vec<u8> {
        let mut bytes = ARCHIVED.to_be_bytes().to_vec();
        bytes.resize(39, 0);
        bytes.extend([1, 0, 3, 0, 0]);
        for s in [name, mime] {
            bytes.extend(1u16.to_le_bytes());
            bytes.extend((s.encode_utf16().count() as u32).to_le_bytes());
            bytes.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
        }
        bytes.extend(envelope);
        bytes.extend([0; 20]);
        bytes.extend((payload.len() as u32).to_le_bytes());
        bytes.extend(payload);
        let len = (bytes.len() - 39) as u32;
        bytes[35..39].copy_from_slice(&len.to_le_bytes());
        bytes
    }

    fn asset(name: &str, mime: &str) -> Vec<u8> {
        let mut part = [0; 160];
        part[..4].copy_from_slice(b"WW.\0");
        part[36] = 1;
        part[40..52].copy_from_slice(b"MYSMCASGDAEH");
        part[52] = 128;
        part[56] = 16;
        part[72..88].fill(11);
        part[88..104].fill(29);
        part[128..132].copy_from_slice(b"CSED");
        part[132] = 144;
        part[136] = 16;
        framed(name, mime, b"MYSGCASG", &part)
    }

    #[test]
    fn archive_gsm_uses_the_inner_type_when_the_outer_type_is_empty() {
        let source = asset("part.gsm", "model/vnd.gs-gdl");
        let mut part = source[source.len() - 160..].to_vec();
        part[2] = 45;
        part[40..44].copy_from_slice(b"MYSG");
        let frame = |part: &[u8]| framed("part.gsm", "model/vnd.gs-gdl", b"\0\0\0\0CASG", part);
        let record = frame(&part);
        assert_eq!(file(Data(&record)).unwrap().unwrap().1, part);
        part[40] = 0;
        assert!(file(Data(&frame(&part))).is_err());
        assert!(file(Data(&frame(b"plain text"))).is_err());
        assert!(file(Data(&framed("part.gsm", "model/vnd.gs-gdl", &[0; 8], &source[source.len() - 160..]))).is_err());
        let text = framed("plain.gdl", "gs/gdl", b"\0\0\0\0CASG", b"plain text");
        assert_eq!(file(Data(&text)).unwrap().unwrap().0, "plain.gdl");
        assert!(file(Data(&framed("plain.gsm", "gs/gdl", b"\0\0\0\0CASG", b"plain text"))).is_err());
    }

    #[test]
    fn archive_pictures_check_the_frame_name_type_and_payload_together() {
        let png = tiny_skia::Pixmap::new(2, 1).unwrap().encode_png().unwrap();
        for (name, mime, data) in [
            ("Panel.PNG", "image/png", &png[..]),
            ("finish.tif", "image/tiff", b"II*\0\x08\0\0\0"),
            ("finish.jpg", "image/jpeg", b"\xff\xd8\xff\xe0"),
        ] {
            let mut record = framed(name, mime, &[0; 8], data);
            record.extend([11; 40]);
            let (leaf, payload) = file(Data(&record)).unwrap().unwrap();
            assert_eq!(leaf, name);
            assert_eq!(payload, data);
            assert!(file(Data(&framed(name, mime, &[0; 8], b"other"))).is_err());
            assert!(file(Data(&framed(name, mime, b"MYSGCASG", data))).is_err());
        }
        let record = framed("Panel.PNG", "image/png", &[0; 8], &png);
        let (name, data) = file(Data(&record)).unwrap().unwrap();
        assert!(picture(&name, data, 32).is_ok());
        for name in ["../Panel.PNG", "Panel.gsm", "Panel.jpg", ".png"] {
            assert!(file(Data(&framed(name, "image/png", &[0; 8], &png))).is_err());
        }
    }

    #[test]
    fn archive_gsm_uses_only_declared_frame_and_preserves_part_ids() {
        let name = "Кронштейн 🧭.GSM";
        let mut record = asset(name, "model/vnd.gs-gdl");
        record.extend([0xff; 37]);
        assert_eq!(crate::rof::role(Data(&record).id(0).unwrap()), Some("library-entry"));
        let (leaf, gsm) = file(Data(&record)).unwrap().unwrap();
        assert_eq!(leaf, name);
        assert_eq!(gsm, &record[record.len() - 197..record.len() - 37]);
        assert_eq!(gsm[72..88], [11; 16]);
        assert_eq!(gsm[88..104], [29; 16]);
        assert!(file(Data(&asset(name, "application/octet-stream"))).unwrap().is_none());
    }

    #[test]
    fn archive_gsm_refuses_truncation_unsafe_names_and_wrong_framing() {
        for name in [".gsm", "D:abc.gsm", r"..\m.gsm", "path/f.gsm", "a\0b.gsm", "a.png"] {
            assert!(file(Data(&asset(name, "model/vnd.gs-gdl"))).is_err());
        }
        let bytes = asset("part.gsm", "model/vnd.gs-gdl");
        for end in 0..bytes.len() {
            assert!(file(Data(&bytes[..end])).is_err());
        }
        for at in [35, 39, 44, 46, 51, bytes.len() - 192, bytes.len() - 164, bytes.len() - 158] {
            let mut damaged = bytes.clone();
            damaged[at] = if at == 51 { 0xd8 } else { 0xff };
            assert!(file(Data(&damaged)).is_err(), "offset {at}");
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_gsm_keeps_the_leaf_and_exact_file_boundaries() {
        let mut record = vec![0; 69];
        record.extend(2u32.to_le_bytes());
        for name in ["Folder", "Полка.GSM"] {
            let words: Vec<_> = name.encode_utf16().collect();
            let count = words.len() as u32;
            record.extend([0; 2]);
            record.extend((6 + count * 2).to_le_bytes());
            record.extend([0; 2]);
            record.extend(count.to_le_bytes());
            record.extend(words.into_iter().flat_map(u16::to_le_bytes));
        }
        let start = record.len();
        record.extend([0; 4]);
        record.extend(1u32.to_le_bytes());
        record.push(1);
        record.extend([0; 4]);
        let payload = b"WW\0\x01\x02";
        record.extend((payload.len() as u32).to_le_bytes());
        record.extend_from_slice(payload);
        record.extend([0; 40]);
        let (leaf, bytes) = file(Data(&record)).unwrap().unwrap();
        assert_eq!(leaf, "Полка.GSM");
        assert_eq!(bytes, payload);
        assert!(file(Data(&record[..record.len() - 1])).is_err());
        record[start + 8] = 2;
        assert!(file(Data(&record)).is_err());
        record[start + 4] = 0;
        assert!(file(Data(&record)).unwrap().is_none());
    }
}
