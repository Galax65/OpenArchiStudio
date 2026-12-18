//! AC27 paper fills. Ring offsets are one-based cumulative indices.
//! Each circular edge refers to a pair of adjacent vertices.
use super::*;
use crate::{curves::Curve, geom::P2, sketch::SketchLine};
#[derive(Default)]
pub(super) struct Ink {
    pub(super) seen: HashSet<Id>,
    patterns: HashMap<usize, [u8; 8]>,
    hatch: HashMap<usize, crate::fills::HatchLine>,
    colors: HashMap<usize, [u8; 3]>,
}
fn pens(v: Data<'_>) -> Result<(u32, crate::pen_sets::Set)> {
    let name = v.text(55)?;
    let off = 96 + 2 * v.int(55)?;
    let key = v.int(off - 35)? as u32;
    require(key > 0 && !name.trim().is_empty() && name.chars().count() <= crate::model::MAX_TEXT && v.int(off)? == 255, "pen set header")?;
    let mut at = off + 12;
    let mut list = Vec::with_capacity(255);
    for n in 1..=255 {
        let q = at + 4 + 2 * v.int(at)?;
        let channel = |i| v.short(q + i).map(|x| ((x + 128) / 257) as u8);
        let mm = v.number(q + 16)?;
        let description = v.text(q + 36)?;
        require(v.int(q)? == n && (0.0..=100.0).contains(&mm) && description.chars().count() <= crate::model::MAX_TEXT, "pen value")?;
        list.push(crate::pen_sets::Entry { mm, description, rgb: [channel(24)?, channel(26)?, channel(28)?] });
        at = q + 48 + 2 * v.int(q + 36)?;
    }
    Ok((key, crate::pen_sets::Set { name, pens: list }))
}

impl Project<'_> {
    pub(super) fn palettes(&mut self) -> Result<()> {
        let db = self.db;
        let m = self.session.model_mut();
        let book = &mut m.pen_sets;
        let mut names = HashMap::new();
        for &id in db.ids("pen-set") {
            self.progress.check()?;
            match pens(db.get(id)) {
                Ok((key, set)) if !book.sets.contains_key(&key) && !names.contains_key(&set.name.trim().to_lowercase()) => {
                    names.insert(set.name.trim().to_lowercase(), key);
                    book.sets.insert(key, Arc::new(set));
                }
                Ok(_) => self.report.skip("pen set", id, "duplicate name or key"),
                Err(e) => self.report.skip("pen set", id, &e),
            }
        }
        let mut use_count = BTreeMap::<u32, usize>::new();
        for v in &m.browser.sources {
            if let Some(&key) = names.get(&v.pens.trim().to_lowercase()) {
                *use_count.entry(key).or_default() += 1;
                if m.elements.get(v.id).is_some() {
                    book.assigned.insert(v.id, key);
                }
            }
        }
        if let Some((key, _)) = use_count.into_iter().max_by_key(|(_, n)| *n) {
            book.model = key;
            book.layout = key;
            if let Some(&id) = db.ids("pen-set").iter().find(|&&id| db.get(id).text(55).ok().is_some_and(|s| s == book.sets[&key].name)) {
                self.report.partial(id, "default model and layout pen set inferred from views");
            }
        }
        for (role, at) in [("wall", 107), ("floor", 177)] {
            for &id in db.ids(role) {
                let guid = native_guid(id);
                if m.elements.get(guid).is_none() {
                    continue;
                }
                let v = db.get(id);
                let shift = if role == "floor" { 2 * v.int(110)? } else { wall_start(v)? };
                if let Some(n) = v.short(at + shift).ok().and_then(|n| u8::try_from(n).ok()).filter(|n| *n != 0) {
                    book.numbers.insert(guid, n);
                }
            }
        }
        Ok(())
    }
}
impl Ink {
    // A solid foreground or background fill follows its own indexed
    // pen in every drawing, independent of the contour and 3D surface.
    pub(super) fn slab_pen(&self, v: Data<'_>, at: usize) -> Result<Option<u8>> {
        let pattern = v.int(at + 6)?;
        let front = v.short(at + 2)?;
        let back = v.short(at + 10)?;
        let pen = match self.patterns.get(&pattern) {
            _ if front == back => front,
            Some(bits) if *bits == [255; 8] => front,
            Some(bits) if *bits == [0; 8] => back,
            _ => return Err("non-solid floor cover fill".into()),
        };
        Ok(u8::try_from(pen).ok().filter(|n| *n > 0))
    }
    pub(super) fn read(db: &Records, book: &crate::pen_sets::Book) -> Self {
        let mut ink = Self::default();
        for &id in db.ids("fill-definition") {
            let v = db.get(id);
            if let Ok(n) = v.int(55)
                && let (Ok(k), Ok(bits)) = (v.int(61 + 2 * n), v.bytes(94 + 2 * n, 8))
            {
                let mut pattern = [0; 8];
                pattern.copy_from_slice(bits);
                ink.patterns.insert(k, pattern);
                let at = 94 + 2 * n;
                if let (Ok(step), Ok(angle)) = (v.mm(at + 8), v.number(at + 24))
                    && (crate::fills::MIN_SPACING..=crate::fills::MAX_SPACING).contains(&step)
                {
                    ink.hatch.insert(k, crate::fills::HatchLine::simple(angle.to_degrees().rem_euclid(360.), step));
                }
            }
        }
        if let Some(set) = book.sets.get(&book.layout).or_else(|| book.sets.values().next()) {
            for (i, p) in set.pens.iter().enumerate() {
                ink.colors.insert(i + 1, p.rgb);
            }
        }
        ink
    }
}
struct Area {
    pattern: usize,
    bits: [u8; 8],
    outline_style: usize,
    pen: u8,
    color: [u8; 3],
    rings: Vec<Vec<P2>>,
    edges: Vec<SketchLine>,
    solid: bool,
    curved: bool,
    outline: Option<u8>,
}
fn area(v: Data<'_>, ink: &Ink) -> Result<Area> {
    // Extra UTF-16 code units in a custom element ID shift the geometry.
    let start = 245 + 2 * v.int(106)?;
    let (n, curves, loops) = (v.int(start - 28)?, v.int(start - 24)?, v.int(start - 20)?);
    require(n >= 3 && n <= 100000 && curves <= n && loops > 0 && loops <= n / 3, "paper fill counts")?;
    let arc = start + 16 * n + 16;
    let ends = start + 16 * n + if curves == 0 { 0 } else { 16 * (curves + 1) };
    let style = ends + 142 + 8 * n + 16 * loops;
    let pattern = v.int(style - 4)?;
    let bits = ink.patterns.get(&pattern).ok_or("fill definition")?;
    let pen = v.short(if *bits == [0; 8] { style + 4 } else { style })?;
    let color = *ink.colors.get(&pen).ok_or("fill pen")?;
    let mut sweeps = HashMap::new();
    for i in 0..curves {
        let p = arc + 16 * i;
        let j = v.int(p)?;
        require(j > 0 && j < n && v.int(p + 4)? == j + 1, "fill arc indices")?;
        sweeps.insert(j, v.number(p + 8)?.to_degrees());
    }
    let outline = u8::try_from(v.short(style - 18)?).ok().filter(|n| *n > 0);
    let mut area = Area {
        pattern,
        bits: *bits,
        outline_style: v.int(style - 12)?,
        outline,
        pen: pen as u8,
        rings: Vec::new(),
        edges: Vec::new(),
        color,
        solid: *bits == [255; 8] || *bits == [0; 8],
        curved: curves > 0,
    };
    let mut first = 0;
    for i in 0..loops {
        let end = v.int(ends + 4 + 4 * i)?;
        require(end >= first + 3 && end <= n, "fill loop")?;
        let mut ring = Vec::with_capacity(end - first);
        for j in first..end {
            let [x, y] = v.point(start + j * 16)?;
            ring.push(P2(x, y));
        }
        require(ring.first() == ring.last(), "open paper fill")?;
        for (k, pts) in ring.windows(2).enumerate() {
            let angle = sweeps.remove(&(first + k + 1)).unwrap_or(0.);
            area.edges.push(Curve::arc(pts[0], pts[1], angle).into());
        }
        ring.pop();
        area.rings.push(ring);
        first = end;
    }
    require(first == n && sweeps.is_empty(), "unused paper fill vertices")?;
    Ok(area)
}
impl Project<'_> {
    pub(super) fn paper_fills(&mut self, owner: Id, ink: &mut Ink, symbols: Option<&mut Vec<Value>>) -> Result<()> {
        self.fills_on(owner, native_guid(owner), ink, symbols)
    }

    pub(super) fn fills_on(
        &mut self,
        owner: Id,
        target: crate::ids::Guid,
        ink: &mut Ink,
        mut symbols: Option<&mut Vec<Value>>,
    ) -> Result<()> {
        for id in self.db.many(self.db.get(owner), "hatch") {
            ink.seen.insert(id);
            self.progress.check()?;
            let result = (|| -> Result<()> {
                let a = area(self.db.get(id), ink)?;
                if let Some(symbols) = symbols.as_deref_mut() {
                    require(
                        !a.curved
                            && a.rings.len() <= crate::object::annotation::MAX_RINGS
                            && a.rings.iter().map(Vec::len).sum::<usize>() <= crate::object::annotation::MAX_FILL_POINTS
                            && a.rings.iter().all(|r| (3..=crate::object::forms::MAX_RING).contains(&r.len())),
                        "unsupported master fill outline",
                    )?;
                    symbols.push(json!({"fill":{"rings":a.rings,"type":crate::fills::SOLID_BLACK},"color":a.color,"guid":native_guid(id)}));
                    self.session.model_mut().pen_sets.numbers.insert(native_guid(id), a.pen);
                } else {
                    let m = self.session.model_mut();
                    let name = format!("PLN {} #{:02x}{:02x}{:02x}", a.pattern, a.color[0], a.color[1], a.color[2]);
                    let mut base = crate::fills::default_region_type(&m.region_types, m.language)
                        .and_then(|k| m.region_types.get(k))
                        .ok_or("solid region type")?
                        .clone();
                    if !a.solid {
                        // Approximate screen percentages with editable paper hatching.
                        // Keep the gaps open for the model underneath.
                        let key = format!("PLN · {}", a.pattern);
                        let coverage = a.bits.iter().map(|b| b.count_ones()).sum::<u32>() as f64 / 64.;
                        let line =
                            ink.hatch.get(&a.pattern).cloned().unwrap_or_else(|| crate::fills::HatchLine::simple(45., 0.1 / coverage));
                        m.fill_patterns
                            .entry(key.clone())
                            .or_insert_with(|| crate::fills::FillPattern { lines: vec![line], ..Default::default() });
                        base.foreground = Some(key);
                    }
                    m.region_types.entry(name.clone()).or_insert(crate::fills::FilledRegionType { foreground_color: a.color, ..base });
                    let view = m.elements.id(target).ok_or("missing drawing plane")?;
                    let border = a.outline.filter(|_| {
                        matches!(m.elements.get(target), Some(crate::model::Element::View3D(_) | crate::model::Element::Level(_)))
                    });
                    let style = border.and_then(|_| {
                        self.line_types.get(&a.outline_style).or_else(|| crate::lines::default_style(&m.line_styles, m.language))
                    });
                    let args = json!({"view":view,"type":name,"sketch":a.edges,"line_style":style});
                    let reply = construct(&mut self.session, "filled_region", &args)?;
                    identify(&mut self.session, &reply, id)?;
                    if let Some(n) = border {
                        self.session.model_mut().pen_sets.outlines.insert(native_guid(id), n);
                    }
                    self.session.model_mut().pen_sets.numbers.insert(native_guid(id), a.pen);
                }
                self.report.partial(
                    id,
                    if a.solid {
                        "approximate outline and display order"
                    } else if symbols.is_some() {
                        "master pattern approximated as a solid"
                    } else {
                        "approximate vector hatch and display order"
                    },
                );
                Ok(())
            })();
            if let Err(e) = result {
                self.report.skip("paper fill", id, &e);
            }
        }
        Ok(())
    }
}
