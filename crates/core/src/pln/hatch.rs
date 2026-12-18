//! AC27 paper fills. Ring offsets are one-based cumulative indices.
//! Each circular edge refers to a pair of adjacent vertices.
use super::*;
use crate::{curves::Curve, geom::P2, sketch::SketchLine};
#[derive(Default)]
pub(super) struct Ink {
    pub(super) seen: HashSet<Id>,
    patterns: HashMap<usize, [u8; 8]>,
    colors: HashMap<usize, [u8; 3]>,
}
fn pens(v: Data<'_>) -> Result<Vec<(usize, [u8; 3])>> {
    let off = 96 + 2 * v.int(55)?;
    let count = v.int(off)?;
    require(count <= 4096, "pen count")?;
    let mut at = off + 12;
    let mut list = Vec::new();
    for _ in 0..count {
        let q = at + 4 + 2 * v.int(at)?;
        let channel = |i| v.short(q + i).map(|x| ((x + 128) / 257) as u8);
        list.push((v.int(q)?, [channel(24)?, channel(26)?, channel(28)?]));
        at = q + 48 + 2 * v.int(q + 36)?;
    }
    Ok(list)
}
impl Ink {
    pub(super) fn read(db: &Records) -> Self {
        let mut ink = Self::default();
        for &id in db.ids("fill-definition") {
            let v = db.get(id);
            if let Ok(n) = v.int(55)
                && let (Ok(k), Ok(bits)) = (v.int(61 + 2 * n), v.bytes(94 + 2 * n, 8))
            {
                let mut pattern = [0; 8];
                pattern.copy_from_slice(bits);
                ink.patterns.insert(k, pattern);
            }
        }
        // A layout's active pen set isn't known yet. Prefer the most frequent
        // swatch for each pen and flag these assignments as approximate.
        let mut swatches: BTreeMap<usize, BTreeMap<[u8; 3], usize>> = BTreeMap::new();
        for &id in db.ids("pen-set") {
            if let Ok(list) = pens(db.get(id)) {
                for (n, color) in list {
                    *swatches.entry(n).or_default().entry(color).or_default() += 1;
                }
            }
        }
        for (n, list) in swatches {
            if let Some((c, _)) = list.into_iter().max_by_key(|(_, votes)| *votes) {
                ink.colors.insert(n, c);
            }
        }
        ink
    }
}
struct Area {
    color: [u8; 3],
    rings: Vec<Vec<P2>>,
    edges: Vec<SketchLine>,
    solid: bool,
    curved: bool,
}
fn area(v: Data<'_>, ink: &Ink) -> Result<Area> {
    // Extra UTF-16 code units in a custom element ID shift the geometry.
    let start = 245 + 2 * v.int(106)?;
    let (n, curves, loops) = (v.int(start - 28)?, v.int(start - 24)?, v.int(start - 20)?);
    require(n >= 3 && n <= 100000 && curves <= n && loops > 0 && loops <= n / 3, "paper fill counts")?;
    let arc = start + 16 * n + 16;
    let ends = start + 16 * n + if curves == 0 { 0 } else { 16 * (curves + 1) };
    let style = start + 142 + 24 * n + 16 * loops + 24 * curves;
    let pattern = v.int(style - 4)?;
    let pen = v.short(style)?;
    let bits = ink.patterns.get(&pattern).ok_or("fill definition")?;
    let color = *ink.colors.get(&pen).ok_or("fill pen")?;
    let mut sweeps = HashMap::new();
    for i in 0..curves {
        let p = arc + 16 * i;
        let j = v.int(p)?;
        require(j > 0 && j < n && v.int(p + 4)? == j + 1, "fill arc indices")?;
        sweeps.insert(j, v.number(p + 8)?.to_degrees());
    }
    let mut area = Area { rings: Vec::new(), edges: Vec::new(), color, solid: *bits == [255; 8], curved: curves > 0 };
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
    pub(super) fn paper_fills(&mut self, owner: Id, ink: &mut Ink, mut symbols: Option<&mut Vec<Value>>) -> Result<()> {
        for id in self.db.many(self.db.get(owner), "hatch") {
            ink.seen.insert(id);
            self.progress.check()?;
            let result = (|| -> Result<()> {
                let a = area(self.db.get(id), ink)?;
                if let Some(symbols) = symbols.as_deref_mut() {
                    require(!a.curved && a.rings.iter().all(|r| r.len() >= 3), "curved master fill")?;
                    symbols.push(json!({"fill":{"rings":a.rings,"type":crate::fills::SOLID_BLACK},"color":a.color}));
                } else {
                    let m = self.session.model_mut();
                    let name = format!("PLN #{:02x}{:02x}{:02x}", a.color[0], a.color[1], a.color[2]);
                    let base = crate::fills::default_region_type(&m.region_types, m.language)
                        .and_then(|k| m.region_types.get(k))
                        .ok_or("solid region type")?
                        .clone();
                    m.region_types.entry(name.clone()).or_insert(crate::fills::FilledRegionType { foreground_color: a.color, ..base });
                    let view = m.elements.id(native_guid(owner)).ok_or("sheet")?;
                    let args = json!({"view":view,"type":name,"sketch":a.edges,"line_style":null});
                    let reply = construct(&mut self.session, "filled_region", &args)?;
                    identify(&mut self.session, &reply, id)?;
                }
                self.report.partial(
                    id,
                    if a.solid { "approximate paper pen and no outline" } else { "pattern retained as a solid approximation" },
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
