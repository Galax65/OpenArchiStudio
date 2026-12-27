//! What `sheet` has for the crates below `openarchistudio-drawing`, which holds the rest of it.

use crate::language::Language;
use crate::model::Element;
use crate::model::Key;
use crate::model::Model;
use crate::model::Viewport;
use openarchistudio_i18n::msg;

/// Paper px per mm in a sheet's drawing: plan lettering 10 px tall comes out 2 mm on paper.
pub const DENSITY: f64 = 5.0;

/// The scale a title block's `{SCALE}` gives: its views' (`1 : 100`), when they share one, else "AS INDICATED", in `language`.
fn scale_value(views: &[&Viewport], language: Language, units: crate::units::Units) -> String {
    match views.split_first() {
        None => String::new(),
        Some((first, rest)) if rest.iter().all(|v| v.scale == first.scale) => units.scale(first.scale),
        Some(_) => language.word(msg!("AS INDICATED")).into(),
    }
}

/// The scale of sheet `id`'s views, as its title block's Scale letters it: theirs (`1 : 100`) when they share one, else "AS
/// INDICATED", in the project's language; nothing for none.
pub fn scale_text(m: &Model, id: impl Key) -> String {
    let guid = m.guid(id);
    let scaled: Vec<&Viewport> = m
        .on_sheet(id)
        .into_iter()
        .filter_map(|v| match m.elements.get(v) {
            Some(Element::Viewport(vp)) if vp.sheet == guid && !matches!(m.elements.get(vp.view), Some(Element::Schedule(_))) => Some(vp),
            _ => None,
        })
        .collect();
    scale_value(&scaled, m.language, m.units)
}

use crate::model::Id;
use crate::render::{Part, Prim, View};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

/// Source of a placed drawing at the time it was published. The ink is
/// independent of the sheet origin. It contains neither a command nor a link.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredDrawing {
    pub source: u64,
    data: Arc<str>,
    // Both survive eviction of the heavy paint and copies into history.
    // A readable header alone never establishes that the body is usable.
    #[serde(skip)]
    frame: OnceLock<View>,
    #[serde(skip)]
    valid: OnceLock<bool>,
}

impl PartialEq for StoredDrawing {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source && (Arc::ptr_eq(&self.data, &other.data) || self.data == other.data)
    }
}

impl StoredDrawing {
    pub fn new(source: u64, data: Arc<str>) -> Self {
        Self { source, data, frame: OnceLock::new(), valid: OnceLock::new() }
    }

    pub fn data(&self) -> &str {
        &self.data
    }

    /// Dimensions for selection, snapping and placement without decoding
    /// all the vectors. Failures for lack of resources remain retryable.
    pub fn frame(&self, read: impl FnOnce(&str) -> Option<View>) -> Option<View> {
        if self.valid() == Some(false) {
            return None;
        }
        if let Some(view) = self.frame.get() {
            return Some(*view);
        }
        let view = read(&self.data)?;
        let _ = self.frame.set(view);
        Some(view)
    }

    pub fn valid(&self) -> Option<bool> {
        self.valid.get().copied()
    }

    /// Record the outcome of checking the complete frame and its contents.
    pub fn inspected(&self, view: Option<View>) {
        if let Some(view) = view {
            let _ = self.frame.set(view);
        }
        let _ = self.valid.set(view.is_some());
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        if self.data.is_empty() || self.data.len() > 96 * 1024 * 1024 || !self.data.is_ascii() {
            return Err("invalid stored drawing".into());
        }
        Ok(())
    }
}

/// A sheet draws the frame, title, stack and stamp live. Reuse just the ink
/// inside its frame, including the primitive-to-source trace needed by PDF.
pub struct Ink {
    pub view: View,
    pub origin: (f32, f32),
    pub titled: bool,
    pub prims: Vec<Prim>,
    pub parts: Vec<Part>,
    pub pens: Vec<Option<crate::pen::Pen>>,
    pub trace: Vec<(usize, Id)>,
    pub notes: Vec<String>,
}

impl Ink {
    fn cost(&self) -> usize {
        fn bytes<T>(v: &Vec<T>) -> usize {
            v.capacity() * size_of::<T>()
        }
        fn rings(v: &Vec<Vec<(f32, f32)>>) -> usize {
            bytes(v) + v.iter().map(bytes).sum::<usize>()
        }
        // Shared resources are paid for once per drawing. The accounting
        // cannot rely on another cache keeping the same allocation alive.
        fn paint(prims: &Vec<Prim>, seen: &mut HashSet<*const ()>) -> usize {
            let mut size = bytes(prims);
            for p in prims {
                match p {
                    Prim::Line { pts, dash, .. } => size += bytes(pts) + dash.as_ref().map_or(0, bytes),
                    Prim::Fill { rings: paths, .. } => size += rings(paths),
                    Prim::Image { rgba, source, .. } => {
                        size += bytes(rgba);
                        if let Some(src) = source {
                            size += size_of_val(&**src);
                            if seen.insert(Arc::as_ptr(&src.data).cast()) {
                                size += bytes(&src.data) + size_of_val(&*src.data);
                            }
                        }
                    }
                    Prim::Text { fallback, layout, .. } => {
                        size += paint(fallback, seen);
                        if !seen.insert(Arc::as_ptr(layout).cast()) {
                            continue;
                        }
                        size += size_of_val(&**layout) + layout.font.capacity() + bytes(&layout.lines);
                        for line in &layout.lines {
                            size += bytes(&line.chars);
                            for letter in &line.chars {
                                let shape = &letter.shape;
                                if seen.insert(Arc::as_ptr(shape).cast()) {
                                    size += size_of_val(&**shape) + rings(&shape.fill) + rings(&shape.strokes);
                                    if let Some(glyph) = &shape.glyph
                                        && let crate::text::Source::File { family, path, .. } = &glyph.face.source
                                    {
                                        size += family.len() + path.as_os_str().len();
                                    }
                                }
                            }
                        }
                    }
                }
            }
            size
        }
        size_of::<Self>()
            + paint(&self.prims, &mut HashSet::new())
            + bytes(&self.parts)
            + bytes(&self.pens)
            + bytes(&self.trace)
            + bytes(&self.notes)
            + self.notes.iter().map(String::capacity).sum::<usize>()
    }
}

#[test]
fn drawing_ink_retained_size_counts_notes_fonts_and_shared_outlines() {
    let mut layout = crate::text::layout(&crate::text::TextType::default(), "xx", &[]);
    let shape = Arc::new(crate::text::Shape { fill: vec![Vec::with_capacity(4096)], ..Default::default() });
    for ch in &mut layout.lines[0].chars {
        ch.shape = Arc::clone(&shape);
    }
    let frame = crate::render::NoteFrame { at: (0., 0.), k: 1., angle: 0. };
    let mut ink = Ink {
        view: View { width: 10, height: 10, scale: 1., cx: 0., cy: 0., angle: 0. },
        origin: (0., 0.),
        titled: false,
        prims: Vec::new(),
        parts: Vec::new(),
        pens: Vec::new(),
        trace: Vec::new(),
        notes: Vec::new(),
    };
    let empty = ink.cost();
    ink.notes.push(String::with_capacity(1024));
    let noted = ink.cost();
    assert!(noted >= empty + 1024);
    layout.font.reserve(4096);
    ink.prims.push(Prim::Text { frame, layout: Arc::new(layout), fallback: Vec::new() });
    let text_bytes = ink.cost() - noted;
    assert!(text_bytes >= 4096 * 8 + 4096);
    assert!(text_bytes < 4096 * 8 * 2, "two characters share the outline");
}

#[derive(Default)]
struct Current {
    state: (u64, u64),
    digest: Option<u64>,
    entries: BTreeMap<Id, (Arc<Ink>, usize)>,
    bytes: usize,
}

/// Shared by preview, print and publication of this revision. A model edit
/// starts with an empty cache. Files include only explicitly stored drawings.
#[derive(Default)]
pub struct Cache(Mutex<Current>);

impl Cache {
    pub fn clear(&self) {
        if let Ok(mut c) = self.0.lock() {
            *c = Current::default();
        }
    }
    pub fn get(&self, m: &Model, id: Id) -> Option<Arc<Ink>> {
        let c = self.0.lock().ok()?;
        (c.state == m.elements.state()).then(|| c.entries.get(&id).map(|p| Arc::clone(&p.0)))?
    }
    pub fn remember(&self, m: &Model, id: Id, ink: &Arc<Ink>) {
        const LIMIT: usize = 160 << 20;
        let size = ink.cost();
        if size > LIMIT {
            return;
        }
        if let Ok(mut c) = self.0.lock() {
            if c.state != m.elements.state() {
                *c = Current { state: m.elements.state(), ..Default::default() };
            }
            if let Some((_, old)) = c.entries.remove(&id) {
                c.bytes -= old;
            }
            while c.bytes + size > LIMIT {
                if let Some((_, (_, evicted))) = c.entries.pop_first() {
                    c.bytes -= evicted;
                } else {
                    break;
                }
            }
            c.entries.insert(id, (Arc::clone(ink), size));
            c.bytes += size;
        }
    }

    /// The digest is conservative. All sheet references and schedule data can
    /// affect output. Image bytes have content IDs and do not enter a second
    /// time. No cached ink or update mode can invalidate another placement.
    pub fn source(&self, m: &Model) -> Result<u64, String> {
        use std::hash::{DefaultHasher, Hasher};
        if let Ok(c) = self.0.lock()
            && c.state == m.elements.state()
            && let Some(h) = c.digest
        {
            return Ok(h);
        }
        struct Digest(DefaultHasher);
        impl std::io::Write for Digest {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.write(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut model = m.clone();
        model.images.clear();
        model.pdfs.clear();
        for (&key, e) in m.elements.iter() {
            if matches!(e,Element::Viewport(v) if v.drawing.is_some()|| v.manual_update || !v.external_only)
                && let Some(Element::Viewport(v)) = model.elements.get_mut(key)
            {
                v.manual_update = false;
                v.external_only = true;
                v.drawing = None;
            }
        }
        let mut hash = Digest(DefaultHasher::new());
        serde_json::to_writer(&mut hash, &model).map_err(|why| why.to_string())?;
        let source = hash.0.finish();
        if let Ok(mut c) = self.0.lock() {
            if c.state != m.elements.state() {
                *c = Current { state: m.elements.state(), ..Default::default() };
            }
            c.digest = Some(source);
        }
        Ok(source)
    }
}
