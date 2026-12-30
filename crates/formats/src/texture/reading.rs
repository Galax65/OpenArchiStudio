//! A picture's file: what kind it is, its pixels, over white and the right way up, and what tells a whole file from a damaged one
//! without reading them.

use super::{Level, MAX_BYTES, MAX_PIXELS, MAX_PLACED_SIDE};
use flate2::Crc;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::options::DecoderOptions;

/// The pixels a WebP may have where the machine can't say what memory is free.
const UNMEASURED_PIXELS: u64 = 64_000_000;

/// A file brought in: its pixels as they lie in it; how the camera that took it was held (Exif's orientation, 1 upright); whether its
/// bytes can be what the project keeps; and whether it lost detail to be small already, so that a JPEG is fit to keep it.
pub(super) struct Brought {
    pub level: Level,
    pub turn: u16,
    pub as_it_came: bool,
    pub lossy: bool,
}

/// The pixels of a file the user brings in: a PNG, a JPEG or a WebP, larger than a project's own may be.
pub(super) fn bring(bytes: &[u8]) -> Result<Brought, String> {
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return webp(bytes);
    }
    let (level, turn) = decode_source(bytes, true)?;
    let reduced = png_size(bytes).is_some_and(|size| size != (level.w as u64, level.h as u64));
    Ok(Brought { level, turn, as_it_came: turn == 1 && !reduced, lossy: is_jpeg(bytes) })
}

/// A WebP's pixels over white, a moving one's first picture.
fn webp(bytes: &[u8]) -> Result<Brought, String> {
    let no = |e: image_webp::DecodingError| format!("it isn't a WebP OpenArchiStudio can read: {e}");
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).map_err(no)?;
    let (w, h) = decoder.dimensions();
    let count = u64::from(w) * u64::from(h);
    if count == 0 {
        return Err("it has no size".into());
    }
    // Its planes, its pixels with their clearness, the same as four bytes, and what is kept of them.
    if crate::memory::Budget::start(count, 13)?.is_none() && count > UNMEASURED_PIXELS {
        return Err(format!("it's {w} by {h} px; up to {UNMEASURED_PIXELS} pixels are read where free memory can't be measured"));
    }
    decoder.set_memory_limit(MAX_BYTES);
    let turn = decoder.exif_metadata().ok().flatten().map_or(1, |e| orientation(&e));
    let (lossy, clear) = (decoder.is_lossy(), decoder.has_alpha());
    let mut rgb = vec![0; decoder.output_buffer_size().ok_or("it's too large")?];
    decoder.read_image(&mut rgb).map_err(no)?;
    if clear {
        let white = |c: u8, a: u8| 255 - (((255 - u16::from(c)) * u16::from(a) + 127) / 255) as u8;
        rgb = rgb.as_chunks::<4>().0.iter().flat_map(|&[r, g, b, a]| [white(r, a), white(g, a), white(b, a)]).collect();
    }
    let (w, h) = (w as usize, h as usize);
    if rgb.len() != w * h * 3 {
        return Err("it isn't a WebP OpenArchiStudio can read".into());
    }
    Ok(Brought { level: Level::new(w, h, rgb, Vec::new()), turn, as_it_came: false, lossy })
}

/// What a file of a kind that isn't read is, so that the reason says what to do about it.
fn foreign(bytes: &[u8]) -> String {
    let brand = bytes.get(4..8).filter(|b| *b == b"ftyp").and_then(|_| bytes.get(8..12));
    let kind = match brand {
        Some(b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"mif1" | b"msf1") => "a HEIC photo",
        Some(b"avif" | b"avis") => "an AVIF picture",
        _ if bytes.starts_with(b"GIF8") => "a GIF picture",
        _ if bytes.starts_with(b"BM") => "a BMP picture",
        _ if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") => "a TIFF picture",
        _ => return "it's neither a PNG, a JPEG nor a WebP".into(),
    };
    format!("it's {kind}, which OpenArchiStudio can't read: save it as a JPEG or a PNG and bring that in")
}

/// `level` as a camera's `orientation` says to look at it (Exif's, 1 to 8): turned by quarters, mirrored or both.
pub(super) fn upright(level: Level, orientation: u16) -> Level {
    if !(2..=8).contains(&orientation) {
        return level;
    }
    let Level { w, h, rgb, mask } = level;
    let mut opacity = Vec::new();
    // From 5 on, its rows are the picture's columns.
    let (nw, nh) = if orientation >= 5 { (h, w) } else { (w, h) };
    let mut out = Vec::with_capacity(rgb.len());
    for y in 0..nh {
        for x in 0..nw {
            let (sx, sy) = match orientation {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            let at = (sy * w + sx) * 3;
            out.extend_from_slice(rgb.get(at..at + 3).unwrap_or(&[255; 3]));
            if let Some(mask) = &mask {
                opacity.push(mask.opacity[at / 3]);
            }
        }
    }
    Level::new(nw, nh, out, opacity)
}

/// The orientation Exif data gives (its first directory's tag 0x0112), from its TIFF header on; 1, upright, where it gives none.
fn orientation(exif: &[u8]) -> u16 {
    let exif = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
    let read = || -> Option<u16> {
        let big = match exif.get(..4)? {
            b"MM\0*" => true,
            b"II*\0" => false,
            _ => return None,
        };
        let two = |at: usize| {
            let b = <[u8; 2]>::try_from(exif.get(at..at.checked_add(2)?)?).ok()?;
            Some(if big { u16::from_be_bytes(b) } else { u16::from_le_bytes(b) })
        };
        let b = <[u8; 4]>::try_from(exif.get(4..8)?).ok()?;
        let first = usize::try_from(if big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) }).ok()?;
        (0..usize::from(two(first)?)).find_map(|i| {
            let entry = first.checked_add(2 + i * 12)?;
            // One number of two bytes, held where a longer value's place would be.
            (two(entry)? == 0x0112 && two(entry.checked_add(2)?)? == 3).then(|| two(entry.checked_add(8)?))?
        })
    };
    read().filter(|o| (1..=8).contains(o)).unwrap_or(1)
}

/// The width and height of a PNG or a JPEG a project keeps, read from its headers, where the file is whole: its pixels can wait
/// until they are shown. None for one that can't be told whole without reading them, which its reader then judges; an error
/// for what the reader would refuse too.
pub(super) fn whole(bytes: &[u8]) -> Result<Option<(usize, usize)>, String> {
    if bytes.len() > MAX_BYTES {
        return Err(format!("it's {} bytes; up to {MAX_BYTES}", bytes.len()));
    }
    if let Some((w, h)) = png_size(bytes) {
        too_big(w, h)?;
        let headers = png::Decoder::new(bytes).read_info().is_ok();
        return Ok((headers && png_chunks_hold(bytes)).then_some((w as usize, h as usize)));
    }
    if !is_jpeg(bytes) {
        return Ok(None);
    }
    let options = DecoderOptions::default().set_max_width(STORED_EDGE).set_max_height(STORED_EDGE);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    if decoder.decode_headers().is_err() {
        return Ok(None);
    }
    let Some((w, h)) = decoder.dimensions() else { return Ok(None) };
    too_big(w as u64, h as u64)?;
    let colour = decoder.output_buffer_size() == Some(w * h * 3);
    Ok((colour && jpeg_ends(bytes)).then_some((w, h)))
}

/// Whether each part of a PNG matches its checksum, from its header to its end, with pixels among them.
fn png_chunks_hold(bytes: &[u8]) -> bool {
    let mut rest = bytes.get(8..).unwrap_or_default();
    let mut pixels = false;
    while let Some((&[a, b, c, d, ref kind @ ..], tail)) = rest.split_first_chunk::<8>() {
        let length = u32::from_be_bytes([a, b, c, d]) as usize;
        let Some((body, tail)) = tail.split_at_checked(length) else { return false };
        let Some((sum, tail)) = tail.split_first_chunk::<4>() else { return false };
        let mut crc = Crc::new();
        crc.update(kind);
        crc.update(body);
        if crc.sum() != u32::from_be_bytes(*sum) {
            return false;
        }
        match kind {
            b"IDAT" => pixels |= length > 0,
            b"IEND" => return pixels,
            _ => {}
        }
        rest = tail;
    }
    false
}

/// Whether a JPEG's first scan is reached and an end of picture comes after it: one cut short has none, though the small copy a
/// camera keeps in its headers has its own.
fn jpeg_ends(bytes: &[u8]) -> bool {
    let mut at = 2;
    while let Some(&[0xFF, marker, a, b]) = bytes.get(at..at + 4) {
        match marker {
            0xFF => at += 1,
            0x01 | 0xD0..=0xD8 => at += 2,
            0xDA => return bytes.get(at..).is_some_and(|scan| scan.windows(2).rev().any(|m| m == [0xFF, 0xD9])),
            _ => at += 2 + usize::from(u16::from_be_bytes([a, b])),
        }
    }
    false
}

/// The longest side of a JPEG a project keeps.
const STORED_EDGE: usize = 8192;

/// Whether `bytes` are a JPEG's.
pub(super) fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8, 0xFF])
}

/// Whether `w` by `h` px is a size to take.
fn too_big(w: u64, h: u64) -> Result<(), String> {
    if w == 0 || h == 0 || w * h > MAX_PIXELS {
        return Err(format!("it's {w} by {h} px; a picture has up to {MAX_PIXELS} pixels"));
    }
    Ok(())
}

/// Read a large PNG directly into a reduced image. For normal scans only
/// one band of sums is live. Adam7 revisits rows, so it needs the reduced
/// grid, still independent of the total pixel count of the source.
fn reduce_png(bytes: &[u8], side: usize) -> Result<Level, String> {
    let bad = |e: png::DecodingError| format!("cannot read PNG: {e}");
    let mut decoder = png::Decoder::new(bytes);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let mut reader = decoder.read_info().map_err(bad)?;
    let (width, height) = reader.info().size();
    let (w, h) = (width as usize, height as usize);
    let (color, bits) = reader.output_color_type();
    let channels = color.samples();
    if w == 0 || h == 0 || bits != png::BitDepth::Eight || color == png::ColorType::Indexed {
        return Err("invalid PNG format".into());
    }
    // Even a single-bit image needs this many scanline bytes. A DEFLATE
    // length-distance pair emits at most 258 bytes per two bits.
    let samples = u64::from(width) * u64::from(height);
    if samples.div_ceil(8) > (bytes.len() as u64).saturating_mul(1032) {
        return Err(format!("it says it is {w} by {h} pixels, more than its data can hold"));
    }
    let interlaced = reader.info().interlaced;
    let mut step = 1usize;
    while w.max(h).div_ceil(step) > side || w.div_ceil(step) as u64 * h.div_ceil(step) as u64 > MAX_PIXELS {
        step *= 2;
    }
    let (cols, rows) = (w.div_ceil(step), h.div_ceil(step));
    let n = if interlaced { cols * rows } else { cols };
    let need = (n as u64 * 32 + (cols * rows) as u64 * 4).saturating_add(u64::from(width) * 32);
    let budget = crate::memory::Budget::start(need, 1)?;
    let mut sums = vec![[0u64; 4]; n];
    let mut opacity = Vec::with_capacity(cols * rows);
    let mut rgb = Vec::with_capacity(cols * rows * 3);
    let passes: &[(usize, usize, usize, usize)] = if interlaced {
        &[(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]
    } else {
        &[(0, 0, 1, 1)]
    };
    let mut flush = |rgb: &mut Vec<u8>, row: &mut [[u64; 4]], y: usize| {
        let dy = step.min(h - y * step);
        for (x, cell) in row.iter_mut().enumerate() {
            let count = step.min(w - x * step) as u64 * dy as u64;
            let alpha = cell[3];
            opacity.push(((alpha + count / 2) / count) as u8);
            rgb.extend(cell[..3].iter().map(|sum| ((sum + alpha / 2) / alpha.max(1)) as u8));
            *cell = [0; 4];
        }
    };
    for &(x0, y0, dx, dy) in passes {
        if x0 >= w {
            continue;
        }
        for y in (y0..h).step_by(dy) {
            if y % 256 == 0
                && let Some(budget) = &budget
            {
                budget.check()?;
            }
            let row = reader.next_row().map_err(bad)?.ok_or("incomplete PNG")?;
            if row.data().len() != (w - x0).div_ceil(dx) * channels {
                return Err("inconsistent PNG scanline".into());
            }
            let offset = if interlaced { y / step * cols } else { 0 };
            for (i, p) in row.data().chunks_exact(channels).enumerate() {
                let (r, g, b, a) = match *p {
                    [v] => (v, v, v, 255),
                    [v, a] => (v, v, v, a),
                    [r, g, b] => (r, g, b, 255),
                    [r, g, b, a] => (r, g, b, a),
                    _ => return Err("invalid PNG sample".into()),
                };
                let cell = &mut sums[offset + (x0 + i * dx) / step];
                for (sum, c) in cell.iter_mut().zip([r, g, b]) {
                    *sum += u64::from(c) * u64::from(a);
                }
                cell[3] += u64::from(a);
            }
            if !interlaced && ((y + 1) % step == 0 || y + 1 == h) {
                flush(&mut rgb, &mut sums, y / step);
            }
        }
    }
    if reader.next_row().map_err(bad)?.is_some() {
        return Err("unexpected PNG scanlines".into());
    }
    reader.finish().map_err(bad)?;
    if interlaced {
        for (y, row) in sums.chunks_exact_mut(cols).enumerate() {
            flush(&mut rgb, row, y);
        }
    }
    Ok(Level::new(cols, rows, rgb, opacity))
}

fn png_size(bytes: &[u8]) -> Option<(u64, u64)> {
    let size = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n")?.get(8..16)?;
    let word = |i: usize| u64::from(u32::from_be_bytes([size[i], size[i + 1], size[i + 2], size[i + 3]]));
    Some((word(0), word(4)))
}

/// The pixels of a PNG or a JPEG a project keeps, as RGB, as they lie in the file.
pub(super) fn decode(bytes: &[u8]) -> Result<Level, String> {
    decode_source(bytes, false).map(|(level, _)| level)
}

/// A PNG frame's layout, its pixels and its colour profile.
type PngFrame = (png::OutputInfo, Vec<u8>, Option<Vec<u8>>);

/// Read a bounded full-size PNG frame for the texture and print paths.
pub fn png_frame(bytes: &[u8], keep_profile: bool) -> Result<PngFrame, String> {
    let (w, h) = png_size(bytes).ok_or("it's cut short")?;
    too_big(w, h)?;
    let bad = |e: png::DecodingError| format!("it isn't a PNG OpenArchiStudio can read: {e}");
    let mut decoder = png::Decoder::new(bytes);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(!keep_profile);
    let mut reader = decoder.read_info().map_err(bad)?;
    let mut pixels = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut pixels).map_err(bad)?;
    if frame.bit_depth != png::BitDepth::Eight || frame.width as u64 != w || frame.height as u64 != h {
        return Err("invalid PNG frame".into());
    }
    let profile = reader.info().icc_profile.as_deref().map(<[u8]>::to_vec);
    Ok((frame, pixels, profile))
}

/// The pixels of a PNG or a JPEG, as RGB, and how the camera was held (1, upright). One `brought` in may be larger than what a
/// project keeps: a PNG is reduced as it is read, a JPEG read whole where the memory free allows it.
fn decode_source(bytes: &[u8], brought: bool) -> Result<(Level, u16), String> {
    if !brought && bytes.len() > MAX_BYTES {
        return Err(format!("it's {} bytes; up to {MAX_BYTES}", bytes.len()));
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let (w, h) = png_size(bytes).ok_or("it's cut short")?;
        if brought && (w * h > MAX_PIXELS || bytes.len() > MAX_BYTES) {
            return Ok((reduce_png(bytes, MAX_PLACED_SIDE)?, 1));
        }
        let (frame, pixels, _) = png_frame(bytes, false)?;
        let (w, h) = (w as usize, h as usize);
        // normalize_to_color8 expands palette and colour-key tRNS into an alpha channel.
        if frame.color_type == png::ColorType::Rgb {
            return Ok((Level::new(w, h, pixels, Vec::new()), 1));
        }
        let mut rgb = Vec::with_capacity(w * h * 3);
        let mut opacity = Vec::new();
        match frame.color_type {
            png::ColorType::Rgba => {
                for &[r, g, b, a] in pixels.as_chunks::<4>().0 {
                    rgb.extend_from_slice(&[r, g, b]);
                    opacity.push(a);
                }
            }
            png::ColorType::Grayscale => {
                for c in pixels {
                    rgb.extend_from_slice(&[c; 3]);
                }
            }
            png::ColorType::GrayscaleAlpha => {
                for &[c, a] in pixels.as_chunks::<2>().0 {
                    rgb.extend_from_slice(&[c; 3]);
                    opacity.push(a);
                }
            }
            _ => return Err("unsupported PNG colour".into()),
        }
        Ok((Level::new(w, h, rgb, opacity), 1))
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        let edge = if brought { 65535 } else { STORED_EDGE };
        let options = DecoderOptions::default().set_max_width(edge).set_max_height(edge);
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
        decoder.decode_headers().map_err(|e| format!("it isn't a JPEG OpenArchiStudio can read: {e:?}"))?;
        let (w, h) = decoder.dimensions().ok_or("it has no size")?;
        if brought && w as u64 * h as u64 > MAX_PIXELS {
            // JPEG decoding needs a full frame. Reserve headroom for
            // coefficients, RGB output and the first reduced level.
            let count = w as u64 * h as u64;
            if crate::memory::Budget::start(count, 12)?.is_none() && count > 128_000_000 {
                return Err("cannot determine available memory for large JPEG".into());
            }
        } else {
            too_big(w as u64, h as u64)?;
        }
        let turn = decoder.exif().map_or(1, |e| orientation(e));
        let rgb = decoder.decode().map_err(|e| format!("it isn't a JPEG OpenArchiStudio can read: {e:?}"))?;
        if rgb.len() != w * h * 3 {
            return Err("it isn't a JPEG of colour OpenArchiStudio can read".into());
        }
        Ok((Level::new(w, h, rgb, Vec::new()), turn))
    } else {
        Err(foreign(bytes))
    }
}
