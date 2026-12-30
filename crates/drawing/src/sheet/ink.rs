//! A self-contained, placed drawing. Keep the paint order, original IEEE
//! coordinates and clipped text outlines. Only family names cross the file
//! boundary. Neither a system font path nor a process pointer is persisted.
use super::Ink;
use crate::memory::Budget;
use crate::pen::{MAX_PEN, Pen};
use crate::render::{NoteFrame, Part, PictureSource, Prim, Rgb, View};
use crate::{commands, text, texture};
use std::collections::HashMap;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::sync::Arc;

const MAGIC: &[u8; 8] = b"OASINK\x01\0";
const MAX_PACKED: usize = 72 << 20; // 96 MiB in canonical Base64
const MAX_RAW: usize = 384 << 20;
const MAX_INK: usize = 512 << 20;
const MAX_FAMILY: usize = 4096;
const MAX_STRING: usize = 1 << 20;
const MAX_SHAPES: usize = 1 << 16;
pub(super) const DAMAGED: &str = "invalid saved drawing";
type Point = (f32, f32);

fn invalid() -> io::Error {
    io::Error::other(DAMAGED)
}

fn memory(why: String) -> io::Error {
    io::Error::new(io::ErrorKind::OutOfMemory, why)
}

fn large() -> io::Error {
    io::Error::other("saved drawing exceeds its size limit")
}

fn require(condition: bool) -> io::Result<()> {
    if condition { Ok(()) } else { Err(invalid()) }
}

// The compressed frame, the uncompressed stream and the allocations retained
// by the drawing have independent limits. No intermediate uncompressed copy.
struct Limited<W>(W, usize);

impl<W: Write> Write for Limited<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > self.1 {
            return Err(large());
        }
        let written = self.0.write(data)?;
        self.1 -= written;
        Ok(written)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

struct Room {
    left: usize,
    budget: Budget,
}

impl Room {
    fn new(size: usize) -> io::Result<Self> {
        let budget = Budget::start(size as u64, 1).map_err(memory)?.unwrap_or_else(Budget::none);
        Ok(Self { left: MAX_INK, budget })
    }

    fn charge<T>(&mut self, n: usize) -> io::Result<()> {
        let bytes = n.checked_mul(size_of::<T>()).ok_or_else(large)?;
        self.left = self.left.checked_sub(bytes).ok_or_else(large)?;
        if self.budget.left().is_some_and(|room| bytes as u64 > room) {
            return Err(memory("not enough memory to load this drawing".into()));
        }
        Ok(())
    }
}

fn pixels(width: u32, height: u32) -> io::Result<usize> {
    require(width > 0 && height > 0)?;
    let count = u64::from(width) * u64::from(height);
    if count > (MAX_RAW / 4) as u64 {
        return Err(large());
    }
    Ok(count as usize * 4)
}

fn part_code(part: Part) -> [u8; 2] {
    match part {
        Part::Projection => [0, 0],
        Part::Cut => [1, 0],
        Part::Text => [2, 0],
        Part::Pattern => [3, 0],
        Part::LinePattern => [4, 0],
        Part::IndexedPen(pen) => [5, pen],
        Part::Paper => [6, 0],
        Part::PaperPen(pen) => [7, pen],
        Part::Picture => [8, 0],
        Part::Hatch { cut, background, pen } => [9 + 2 * u8::from(cut) + u8::from(background), pen],
    }
}

fn read_part(pair: [u8; 2]) -> io::Result<Part> {
    Ok(match pair {
        [0, 0] => Part::Projection,
        [1, 0] => Part::Cut,
        [2, 0] => Part::Text,
        [3, 0] => Part::Pattern,
        [4, 0] => Part::LinePattern,
        [5, p] => Part::IndexedPen(p),
        [6, 0] => Part::Paper,
        [7, p] => Part::PaperPen(p),
        [8, 0] => Part::Picture,
        [role @ 9..=12, pen] => Part::Hatch { cut: role >= 11, background: role == 10 || role == 12, pen },
        _ => return Err(invalid()),
    })
}

fn check_frame(v: View) -> io::Result<()> {
    require(v.width > 0 && v.height > 0 && v.scale > 0. && (f64::from(v.width.max(v.height)) / v.scale).is_finite())
}

fn check_dash(values: &[f32]) -> io::Result<()> {
    require(values.iter().all(|&x| x >= 0.) && values.iter().any(|&x| x > 0.))
}

struct Save<W> {
    out: W,
    room: Room,
    // Source Arcs live for the entire write. First occurrence emits the
    // payload; later occurrences emit its sequential number and nothing else.
    shapes: HashMap<*const text::Shape, usize>,
    faces: HashMap<text::Face, u8>,
    pictures: HashMap<*const Vec<u8>, usize>,
}

impl<W: Write> Save<W> {
    fn n(&mut self, n: usize) -> io::Result<()> {
        self.out.write_all(&u32::try_from(n).map_err(|_| large())?.to_le_bytes())
    }
    fn count<T>(&mut self, slice: &[T]) -> io::Result<()> {
        self.room.charge::<T>(slice.len())?;
        self.n(slice.len())
    }
    fn f(&mut self, x: f32) -> io::Result<()> {
        require(x.is_finite())?;
        self.out.write_all(&x.to_le_bytes())
    }
    fn d(&mut self, x: f64) -> io::Result<()> {
        require(x.is_finite())?;
        self.out.write_all(&x.to_le_bytes())
    }
    fn point(&mut self, p: Point) -> io::Result<()> {
        self.f(p.0)?;
        self.f(p.1)
    }
    fn points(&mut self, points: &[Point]) -> io::Result<()> {
        self.count(points)?;
        for &p in points {
            self.point(p)?;
        }
        Ok(())
    }
    fn rings(&mut self, rings: &[Vec<Point>]) -> io::Result<()> {
        self.count(rings)?;
        for ring in rings {
            self.points(ring)?;
        }
        Ok(())
    }
    fn bytes(&mut self, bytes: &[u8], max: usize) -> io::Result<()> {
        require(bytes.len() <= max)?;
        self.count(bytes)?;
        self.out.write_all(bytes)
    }
    fn shape(&mut self, shape: &Arc<text::Shape>) -> io::Result<()> {
        let key = Arc::as_ptr(shape);
        if let Some(&id) = self.shapes.get(&key) {
            return self.n(id);
        }
        let id = self.shapes.len();
        require(id < MAX_SHAPES)?;
        self.n(id)?;
        self.shapes.insert(key, id);
        self.room.charge::<text::Shape>(1)?;
        self.f(shape.stroke)?;
        self.f(shape.advance)?;
        self.rings(&shape.fill)?;
        self.rings(&shape.strokes)?;
        self.out.write_all(&[shape.glyph.is_some() as u8])?;
        if let Some(glyph) = &shape.glyph {
            self.bytes(glyph.face.family().as_bytes(), MAX_FAMILY)?;
            // A missing character may have used a different weight or
            // slant from its span. Preserve the actual choice, by family.
            let style = self.faces.entry(glyph.face.clone()).or_insert_with(|| {
                (0..4).find(|flags| text::resolve(glyph.face.family(), flags & 1 != 0, flags & 2 != 0) == glyph.face).unwrap_or(0)
            });
            self.out.write_all(&[*style])?;
            self.out.write_all(&glyph.id.to_le_bytes())?;
            require(glyph.cap_to_em > 0.)?;
            self.f(glyph.cap_to_em)?;
        }
        Ok(())
    }
    fn layout(&mut self, layout: &text::Layout) -> io::Result<()> {
        self.room.charge::<text::Layout>(1)?;
        require(layout.size > 0. && layout.width_factor > 0.)?;
        self.bytes(layout.font.as_bytes(), MAX_FAMILY)?;
        for metric in [layout.size, layout.width_factor, layout.width, layout.height] {
            self.d(metric)?;
        }
        self.count(&layout.lines)?;
        for line in &layout.lines {
            for metric in [line.left, line.top, line.baseline, line.width] {
                self.d(metric)?;
            }
            require(line.end <= MAX_STRING)?;
            self.n(line.start)?;
            require(line.end.checked_sub(line.start) == Some(line.chars.len()))?;
            self.count(&line.chars)?;
            for (offset, p) in line.chars.iter().enumerate() {
                require(p.size > 0. && p.text_range.end <= MAX_STRING)?;
                require(p.index == line.start + offset && p.text_range.end.checked_sub(p.text_range.start) == Some(p.ch.len_utf8()))?;
                self.n(p.ch as usize)?;
                self.n(p.text_range.start)?;
                self.d(p.size)?;
                self.d(p.x)?;
                self.d(p.advance)?;
                let flags = u8::from(p.style.bold)
                    | (u8::from(p.style.italic) << 1)
                    | (u8::from(p.style.underline) << 2)
                    | (u8::from(p.slant) << 3)
                    | (u8::from(p.style.strike) << 4)
                    | match p.style.script {
                        None => 0,
                        Some(text::Script::Super) => 1 << 5,
                        Some(text::Script::Sub) => 1 << 6,
                    };
                self.out.write_all(&[flags])?;
                self.shape(&p.shape)?;
            }
        }
        Ok(())
    }
    fn prim(&mut self, prim: &Prim, nested: bool) -> io::Result<()> {
        match prim {
            Prim::Line { pts, width, color: Rgb(r, g, b), dash, closed } => {
                self.out.write_all(&[0, *r, *g, *b, *closed as u8])?;
                self.f(*width)?;
                self.points(pts)?;
                if let Some(dash) = dash {
                    check_dash(dash)?;
                    self.count(dash)?;
                    for &d in dash {
                        self.f(d)?;
                    }
                } else {
                    self.n(0)?;
                }
            }
            Prim::Fill { alpha, rings, color: Rgb(r, g, b) } => {
                self.out.write_all(&[1, *r, *g, *b, *alpha])?;
                self.rings(rings)?;
            }
            Prim::Text { frame, layout, fallback } if !nested => {
                self.out.write_all(&[2])?;
                self.point(frame.at)?;
                self.f(frame.k)?;
                self.f(frame.angle)?;
                self.layout(layout)?;
                self.count(fallback)?;
                for primitive in fallback {
                    self.prim(primitive, true)?;
                }
            }
            Prim::Image { at, width, height, rgba, source, ink, angle } if !nested => {
                self.out.write_all(&[3, *ink as u8])?;
                self.point(*at)?;
                self.f(*angle)?;
                self.n(*width as usize)?;
                self.n(*height as usize)?;
                require(rgba.len() == pixels(*width, *height)?)?;
                self.room.charge::<u8>(rgba.len())?;
                self.out.write_all(rgba)?;
                self.out.write_all(&[source.is_some() as u8])?;
                if let Some(src) = source {
                    self.room.charge::<PictureSource>(1)?;
                    for x in src.rect {
                        self.f(x)?;
                    }
                    let key = Arc::as_ptr(&src.data);
                    if let Some(&id) = self.pictures.get(&key) {
                        self.n(id)?;
                    } else {
                        let id = self.pictures.len();
                        require(id < texture::MAX_IMAGES)?;
                        self.n(id)?;
                        self.pictures.insert(key, id);
                        self.bytes(&src.data, texture::MAX_BYTES)?;
                    }
                }
            }
            _ => return Err(invalid()),
        }
        Ok(())
    }
    fn write(&mut self, ink: &Ink) -> io::Result<()> {
        let view = ink.view;
        check_frame(view)?;
        require(ink.parts.len() == ink.prims.len() && ink.pens.len() == ink.prims.len() && ink.trace.len() <= ink.prims.len())?;
        self.out.write_all(MAGIC)?;
        self.n(view.width as usize)?;
        self.n(view.height as usize)?;
        for x in [view.scale, view.cx, view.cy, view.angle] {
            self.d(x)?;
        }
        self.point(ink.origin)?;
        self.out.write_all(&[ink.titled as u8])?;
        self.count(&ink.prims)?;
        self.room.charge::<Part>(ink.parts.len())?;
        self.room.charge::<Option<Pen>>(ink.pens.len())?;
        for ((part, pen), primitive) in ink.parts.iter().zip(&ink.pens).zip(&ink.prims) {
            self.out.write_all(&part_code(*part))?;
            require(pen.is_none_or(|p| p.0 <= MAX_PEN))?;
            self.out.write_all(&[pen.map_or(u8::MAX, |p| p.0)])?;
            self.prim(primitive, false)?;
        }
        self.count(&ink.trace)?;
        for &(index, id) in &ink.trace {
            require(index < ink.prims.len())?;
            self.n(index)?;
            self.out.write_all(&id.to_le_bytes())?;
        }
        require(ink.notes.len() <= 4096)?;
        self.count(&ink.notes)?;
        for note in &ink.notes {
            self.bytes(note.as_bytes(), MAX_STRING)?;
        }
        Ok(())
    }
}

struct Load<R> {
    input: R,
    room: Room,
    shapes: Vec<Arc<text::Shape>>,
    pictures: Vec<Arc<Vec<u8>>>,
}

// Do not allocate a huge array just because an untrusted count requested it.
// Grow large arrays only as the stream actually supplies their contents.
fn slot<T>(v: &mut Vec<T>, count: usize) -> io::Result<()> {
    if v.len() == v.capacity() {
        let next = (count - v.len()).min(v.len().max(4096));
        v.try_reserve_exact(next).map_err(|e| memory(e.to_string()))?;
    }
    Ok(())
}

impl<R: Read> Load<R> {
    fn block<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut b = [0; N];
        self.input.read_exact(&mut b)?;
        Ok(b)
    }
    fn byte(&mut self) -> io::Result<u8> {
        Ok(self.block::<1>()?[0])
    }
    fn flag(&mut self) -> io::Result<bool> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid()),
        }
    }
    fn n(&mut self) -> io::Result<usize> {
        Ok(u32::from_le_bytes(self.block()?) as usize)
    }
    fn f(&mut self) -> io::Result<f32> {
        let v = f32::from_le_bytes(self.block()?);
        require(v.is_finite())?;
        Ok(v)
    }
    fn d(&mut self) -> io::Result<f64> {
        let v = f64::from_le_bytes(self.block()?);
        require(v.is_finite())?;
        Ok(v)
    }
    fn rgb(&mut self) -> io::Result<Rgb> {
        let [r, g, b] = self.block()?;
        Ok(Rgb(r, g, b))
    }
    fn point(&mut self) -> io::Result<Point> {
        Ok((self.f()?, self.f()?))
    }
    fn many<T>(&mut self, n: usize, mut item: impl FnMut(&mut Self, usize) -> io::Result<T>) -> io::Result<Vec<T>> {
        self.room.charge::<T>(n)?;
        let mut v = Vec::new();
        for i in 0..n {
            slot(&mut v, n)?;
            v.push(item(self, i)?);
        }
        Ok(v)
    }
    fn points(&mut self) -> io::Result<Vec<Point>> {
        let len = self.n()?;
        self.many(len, |r, _| r.point())
    }
    fn rings(&mut self) -> io::Result<Vec<Vec<Point>>> {
        let len = self.n()?;
        self.many(len, |r, _| r.points())
    }
    fn bytes(&mut self, n: usize) -> io::Result<Vec<u8>> {
        self.room.charge::<u8>(n)?;
        let mut v = Vec::new();
        while v.len() < n {
            slot(&mut v, n)?;
            let start = v.len();
            v.resize(n.min(v.capacity()), 0);
            self.input.read_exact(&mut v[start..])?;
        }
        Ok(v)
    }
    fn string(&mut self, max: usize) -> io::Result<String> {
        let len = self.n()?;
        require(len <= max)?;
        String::from_utf8(self.bytes(len)?).map_err(|_| invalid())
    }
    fn shape(&mut self) -> io::Result<Arc<text::Shape>> {
        let id = self.n()?;
        if let Some(shape) = self.shapes.get(id) {
            return Ok(shape.clone());
        }
        require(id == self.shapes.len() && id < MAX_SHAPES)?;
        self.room.charge::<text::Shape>(1)?;
        let stroke = self.f()?;
        let advance = self.f()?;
        let fill = self.rings()?;
        let strokes = self.rings()?;
        let glyph = if self.flag()? {
            let family = self.string(MAX_FAMILY)?;
            let flags = self.byte()?;
            require(flags < 4)?;
            let id = u16::from_le_bytes(self.block()?);
            let cap_to_em = self.f()?;
            require(cap_to_em > 0.)?;
            // Only the local font index can supply a file. Never apply a glyph
            // number to a different family when a font was substituted.
            let face = text::resolve(&family, flags & 1 != 0, flags & 2 != 0);
            (face.family() == family).then_some(text::Glyph { face, id, cap_to_em })
        } else {
            None
        };
        let shape = Arc::new(text::Shape { glyph, fill, strokes, stroke, advance });
        self.shapes.push(shape.clone());
        Ok(shape)
    }
    fn layout(&mut self) -> io::Result<Arc<text::Layout>> {
        self.room.charge::<text::Layout>(1)?;
        let font = self.string(MAX_FAMILY)?;
        let (size, width_factor, width, height) = (self.d()?, self.d()?, self.d()?, self.d()?);
        require(size > 0. && width_factor > 0.)?;
        let n = self.n()?;
        let lines = self.many(n, |r, _| {
            let (left, top, baseline, width) = (r.d()?, r.d()?, r.d()?, r.d()?);
            let start = r.n()?;
            let count = r.n()?;
            let end = start.checked_add(count).ok_or_else(invalid)?;
            require(end <= MAX_STRING)?;
            let chars = r.many(count, |r, i| {
                let ch = char::from_u32(r.n()? as u32).ok_or_else(invalid)?;
                let byte = r.n()?;
                let text_range = byte..byte.checked_add(ch.len_utf8()).ok_or_else(invalid)?;
                require(text_range.end <= MAX_STRING)?;
                let (size, x, advance) = (r.d()?, r.d()?, r.d()?);
                let flags = r.byte()?;
                let script = match flags >> 5 {
                    0 => None,
                    1 => Some(text::Script::Super),
                    2 => Some(text::Script::Sub),
                    _ => return Err(invalid()),
                };
                require(size > 0.)?;
                let on = |bit: u8| flags & (1 << bit) != 0;
                let style = text::Style { bold: on(0), italic: on(1), underline: on(2), strike: on(4), script };
                let shape = r.shape()?;
                Ok(text::Placed { size, index: start + i, text_range, shape, slant: on(3), ch, x, advance, style })
            })?;
            Ok(text::Line { left, start, end, top, baseline, width, chars })
        })?;
        Ok(Arc::new(text::Layout { font, size, width_factor, lines, width, height }))
    }
    fn picture(&mut self) -> io::Result<Box<PictureSource>> {
        self.room.charge::<PictureSource>(1)?;
        let rect = [self.f()?, self.f()?, self.f()?, self.f()?];
        let id = self.n()?;
        if id == self.pictures.len() {
            let len = self.n()?;
            require(id < texture::MAX_IMAGES && len <= texture::MAX_BYTES)?;
            // Reuse the project's PNG/JPEG and pixel limits before allowing
            // this source to be embedded in a PDF. No path is involved.
            let picture = texture::Picture::from_file("", self.bytes(len)?).map_err(io::Error::other)?;
            self.pictures.push(picture.shared_file());
        }
        let data = self.pictures.get(id).ok_or_else(invalid)?.clone();
        Ok(Box::new(PictureSource { rect, data, canvas: None }))
    }
    fn prim(&mut self, nested: bool) -> io::Result<Prim> {
        Ok(match self.byte()? {
            0 => {
                let color = self.rgb()?;
                let closed = self.flag()?;
                let width = self.f()?;
                let pts = self.points()?;
                let n = self.n()?;
                let dash = if n > 0 {
                    let dash = self.many(n, |r, _| r.f())?;
                    check_dash(&dash)?;
                    Some(dash)
                } else {
                    None
                };
                Prim::Line { pts, width, color, dash, closed }
            }
            1 => Prim::Fill { color: self.rgb()?, alpha: self.byte()?, rings: self.rings()? },
            2 if !nested => {
                let frame = NoteFrame { at: self.point()?, k: self.f()?, angle: self.f()? };
                let layout = self.layout()?;
                let n = self.n()?;
                let fallback = self.many(n, |r, _| r.prim(true))?;
                Prim::Text { frame, layout, fallback }
            }
            3 if !nested => {
                let ink = self.flag()?;
                let at = self.point()?;
                let angle = self.f()?;
                let width = self.n()? as u32;
                let height = self.n()? as u32;
                let rgba = self.bytes(pixels(width, height)?)?;
                let source = if self.flag()? { Some(self.picture()?) } else { None };
                Prim::Image { at, width, height, rgba, source, ink, angle }
            }
            _ => return Err(invalid()),
        })
    }
    fn view(&mut self) -> io::Result<View> {
        require(&self.block::<8>()? == MAGIC)?;
        let view =
            View { width: self.n()? as u32, height: self.n()? as u32, scale: self.d()?, cx: self.d()?, cy: self.d()?, angle: self.d()? };
        check_frame(view)?;
        Ok(view)
    }
    fn read(mut self) -> io::Result<Ink> {
        let view = self.view()?;
        let origin = self.point()?;
        let titled = self.flag()?;
        let n = self.n()?;
        self.room.charge::<Part>(n)?;
        self.room.charge::<Option<Pen>>(n)?;
        let mut parts = Vec::new();
        let mut pens = Vec::new();
        let prims = self.many(n, |r, _| {
            slot(&mut parts, n)?;
            slot(&mut pens, n)?;
            parts.push(read_part(r.block()?)?);
            pens.push(match r.byte()? {
                u8::MAX => None,
                p if p <= MAX_PEN => Some(Pen(p)),
                _ => return Err(invalid()),
            });
            r.prim(false)
        })?;
        let traced = self.n()?;
        require(traced <= n)?;
        let trace = self.many(traced, |r, _| {
            let index = r.n()?;
            require(index < n)?;
            Ok((index, crate::model::Id::from_le_bytes(r.block()?)))
        })?;
        let n = self.n()?;
        require(n <= 4096)?;
        let notes = self.many(n, |r, _| r.string(MAX_STRING))?;
        require(self.input.read(&mut [0])? == 0)?;
        self.room.budget.check().map_err(memory)?;
        Ok(Ink { view, origin, titled, prims, parts, pens, trace, notes })
    }
}

pub(super) fn encode(ink: &Ink) -> Result<String, String> {
    fn save(ink: &Ink) -> io::Result<String> {
        let mut encoder = zstd::stream::Encoder::new(Limited(Vec::new(), MAX_PACKED), 1)?;
        encoder.include_checksum(true)?;
        let mut save = Save {
            out: BufWriter::with_capacity(64 << 10, Limited(encoder, MAX_RAW)),
            room: Room::new(0)?,
            shapes: HashMap::new(),
            faces: HashMap::new(),
            pictures: HashMap::new(),
        };
        save.write(ink)?;
        let bytes = save.out.into_inner().map_err(|e| e.into_error())?.0.finish()?.0;
        if save.room.budget.left().is_some_and(|room| room < (bytes.len().div_ceil(3) * 4) as u64) {
            return Err(large());
        }
        Ok(commands::base64(&bytes))
    }
    save(ink).map_err(|e| e.to_string())
}

/// Read only the first block for the geometry of a frozen placement. A
/// complete decode still checks the entire stream before displaying it.
pub(super) fn frame(data: &str) -> Option<View> {
    // At most 128 KiB for the first Zstd block, plus its headers and Base64.
    let prefix = data.get(..data.len().min(256 << 10))?;
    let bytes = commands::decode_base64(prefix)?;
    let mut input = zstd::stream::Decoder::with_buffer(bytes.as_slice()).ok()?.single_frame();
    input.window_log_max(23).ok()?;
    Load { input, room: Room::new(bytes.len()).ok()?, shapes: Vec::new(), pictures: Vec::new() }.view().ok()
}

pub(super) fn decode(data: &str) -> Result<Ink, String> {
    fn load(data: &str) -> io::Result<Ink> {
        if data.len() > MAX_PACKED / 3 * 4 {
            return Err(large());
        }
        let room = Room::new(data.len())?;
        let bytes = commands::decode_base64(data).ok_or_else(invalid)?;
        require(zstd::zstd_safe::find_frame_compressed_size(&bytes) == Ok(bytes.len()))?;
        let mut decoder = zstd::stream::Decoder::with_buffer(bytes.as_slice())?.single_frame();
        decoder.window_log_max(23)?;
        let mut input = BufReader::with_capacity(64 << 10, decoder.take(MAX_RAW as u64 + 1));
        let ink = Load { input: &mut input, room, shapes: Vec::new(), pictures: Vec::new() }.read()?;
        // take() itself returns EOF at the limit. Distinguish that case from
        // a real end of frame, where Zstd has also verified its checksum.
        require(input.get_ref().limit() > 0)?;
        Ok(ink)
    }
    // A temporary shortage must not permanently mark a good snapshot as damaged.
    load(data).map_err(|e| if e.kind() == io::ErrorKind::OutOfMemory { e.to_string() } else { DAMAGED.to_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line() -> Prim {
        Prim::Line {
            pts: vec![(-0., 1.), (1.25, -2.), (1., 1.)],
            width: 0.375,
            color: Rgb(1, 200, 3),
            dash: Some(vec![1.25, 2.5]),
            closed: true,
        }
    }

    fn fill() -> Prim {
        Prim::Fill {
            color: Rgb(123, 12, 233),
            alpha: 78,
            rings: vec![vec![(0., 0.), (7., 8.), (7., 4.)], vec![(3., 2.), (4., 4.), (4., 3.)]],
        }
    }

    fn note() -> Prim {
        let run = text::Run {
            from: 1,
            to: 3,
            italic: Some(true),
            bold: Some(true),
            underline: Some(true),
            strike: Some(true),
            script: Some(text::Script::Sub),
            size: Some(3.125),
            ..Default::default()
        };
        let layout = text::note_layout(&text::TextType::default(), "AЯA\n\tA", true, &[run]);
        Prim::Text { frame: NoteFrame { at: (-1.25, 25.75), k: 3., angle: -0.5 }, layout: Arc::new(layout), fallback: vec![fill(), line()] }
    }

    fn sample(prims: Vec<Prim>) -> Ink {
        Ink {
            view: View { width: 1200, height: 900, scale: 0.01234567890123, cx: 7654321., cy: -200., angle: 12.5 },
            origin: (0.25, -0.),
            titled: true,
            parts: vec![Part::Projection; prims.len()],
            pens: vec![None; prims.len()],
            trace: Vec::new(),
            prims,
            notes: vec!["Заголовок листа".into()],
        }
    }

    fn raw(ink: &Ink) -> Vec<u8> {
        let bytes = commands::decode_base64(&encode(ink).unwrap()).unwrap();
        zstd::stream::decode_all(bytes.as_slice()).unwrap()
    }

    fn data(raw: &[u8]) -> String {
        commands::base64(&zstd::stream::encode_all(raw, 1).unwrap())
    }

    #[test]
    fn drawing_ink_round_trip_preserves_paint_trace_layout_and_picture_sources() {
        let png = tiny_skia::Pixmap::new(1, 1).unwrap().encode_png().unwrap();
        let image = Prim::Image {
            at: (0.5, 5.),
            width: 1,
            height: 1,
            rgba: vec![10, 20, 30, 55],
            source: Some(Box::new(PictureSource { data: Arc::new(png), rect: [3., 2., -4., 8.], canvas: None })),
            ink: false,
            angle: 0.25,
        };
        let mut original = sample(vec![line(), fill(), note(), line(), fill(), line(), image.clone(), image, note()]);
        original.parts = vec![
            Part::Projection,
            Part::Cut,
            Part::Text,
            Part::Pattern,
            Part::LinePattern,
            Part::IndexedPen(254),
            Part::Picture,
            Part::Paper,
            Part::PaperPen(0),
        ];
        original.pens[0] = Some(Pen(0));
        original.pens[3] = Some(Pen(MAX_PEN));
        original.trace = vec![(2, 10), (0, 20), (6, 10)];
        let saved = encode(&original).unwrap();
        let reopened = decode(&saved).unwrap();
        assert_eq!(original.view, reopened.view);
        assert_eq!(original.titled, reopened.titled);
        assert_eq!(original.origin.0.to_bits(), reopened.origin.0.to_bits());
        assert_eq!(original.origin.1.to_bits(), reopened.origin.1.to_bits());
        assert_eq!(original.parts, reopened.parts);
        assert_eq!(original.pens, reopened.pens);
        assert_eq!(original.trace, reopened.trace);
        assert_eq!(original.notes, reopened.notes);
        assert_eq!(original.prims.len(), reopened.prims.len());
        assert!(original.prims.iter().zip(&reopened.prims).all(|(a, b)| a.same_as(b)));
        let [Prim::Image { source: Some(a), .. }, Prim::Image { source: Some(b), .. }] = &reopened.prims[6..8] else { panic!() };
        assert!(Arc::ptr_eq(&a.data, &b.data));
        assert_eq!(encode(&reopened).unwrap(), saved);
    }

    #[test]
    fn drawing_ink_preserves_hatch_layers_and_cut_pens() {
        let mut original = sample(vec![fill(), line(), fill(), line()]);
        original.parts = vec![
            Part::Hatch { cut: true, background: false, pen: 0 },
            Part::Hatch { cut: false, background: false, pen: 13 },
            Part::Hatch { cut: true, background: true, pen: 17 },
            Part::Hatch { cut: false, background: true, pen: 0 },
        ];
        let reopened = decode(&encode(&original).unwrap()).unwrap();
        assert_eq!(original.parts, reopened.parts);
    }

    #[test]
    fn drawing_ink_retains_the_effective_face_when_a_run_used_fallback_lettering() {
        let mut primitive = note();
        let Prim::Text { layout, .. } = &mut primitive else { panic!() };
        let first = &mut Arc::make_mut(layout).lines[0].chars[0];
        first.style.bold = true;
        first.style.italic = true;
        let source = sample(vec![primitive]);
        let copy = decode(&encode(&source).unwrap()).unwrap();
        assert!(source.prims[0].same_as(&copy.prims[0]));
    }

    #[test]
    fn drawing_ink_keeps_outlines_without_serializing_a_system_path() {
        let mut text = note();
        let Prim::Text { layout, .. } = &mut text else { panic!() };
        let ch = &mut Arc::make_mut(layout).lines[0].chars[0];
        let shape = Arc::make_mut(&mut ch.shape);
        let glyph = shape.glyph.as_mut().unwrap();
        glyph.face.source = text::Source::File {
            path: std::path::Path::new("not-a-font-directory/never-open.ttf").into(),
            index: 25,
            family: "OAS Missing Test Family".into(),
        };
        let fill = shape.fill.clone();
        let original = sample(vec![text]);
        let bytes = raw(&original);
        assert!(!String::from_utf8_lossy(&bytes).contains("never-open.ttf"));
        let loaded = decode(&data(&bytes)).unwrap();
        let Prim::Text { layout, fallback, .. } = &loaded.prims[0] else { panic!() };
        let shape = &layout.lines[0].chars[0].shape;
        assert_eq!(shape.fill, fill);
        assert!(shape.glyph.is_none());
        assert_eq!(fallback.len(), 2);
    }

    #[test]
    fn drawing_ink_rejects_truncation_trailing_frames_and_invalid_numbers_or_counts() {
        let original = sample(vec![line()]);
        let saved = encode(&original).unwrap();
        let bytes = commands::decode_base64(&saved).unwrap();
        assert!(decode("invalid base64!").is_err());
        assert!(decode(&commands::base64(&bytes[..bytes.len() - 1])).is_err());
        assert!(decode(&commands::base64(&bytes.repeat(2))).is_err());
        let mut unpacked = raw(&original);
        let primitive_count = MAGIC.len() + 8 + 4 * 8 + 8 + 1;
        for offset in [0, primitive_count, primitive_count + 4, primitive_count + 6, primitive_count + 7] {
            let mut changed = unpacked.clone();
            changed[offset..offset + 4].fill(0xfe);
            assert!(decode(&data(&changed)).is_err(), "offset {offset}");
        }
        let scale = MAGIC.len() + 8;
        unpacked[scale..scale + 8].copy_from_slice(&f64::NAN.to_le_bytes());
        assert!(decode(&data(&unpacked)).is_err());
        let mut more = raw(&original);
        more.push(0);
        assert!(decode(&data(&more)).is_err());
    }

    #[test]
    fn drawing_ink_rejects_invalid_trace_nested_text_and_wrong_pixel_counts() {
        let mut original = sample(vec![line()]);
        original.trace.push((1, 15));
        assert!(encode(&original).is_err());
        let mut nested = note();
        let Prim::Text { fallback, .. } = &mut nested else { panic!() };
        fallback.push(note());
        assert!(encode(&sample(vec![nested])).is_err());
        let image = Prim::Image { at: (0., 0.), width: u32::MAX, height: u32::MAX, rgba: Vec::new(), source: None, ink: true, angle: 0. };
        assert!(encode(&sample(vec![image])).is_err());
    }
}
