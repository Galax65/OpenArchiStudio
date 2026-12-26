//! Cross-section settings of profiled walls. Match the per-instance outline
//! records by skin GUID. The order can differ from the attribute's skin list.
use super::{Data, Records, Result, require};
use openarchistudio_core::{
    curves::Curve,
    geom::P2,
    wall_section::{Section, Skin},
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub(super) fn read(db: &Records, wall: Data<'_>, materials: &HashMap<usize, String>) -> Result<Section> {
    let v = db.one(wall, "wall-section")?;
    let index = v.int(51)?;
    let name = db
        .ids("section-attribute")
        .iter()
        .find_map(|&id| {
            let attr = db.get(id);
            let len = attr.int(59).ok()?;
            (len <= 1024 && attr.int(65 + len * 2).ok()? == index).then(|| attr.text(59).ok()).flatten()
        })
        .ok_or("missing wall section attribute")?;
    require(v.0.len() <= 16_777_216, "wall section size")?;
    let mut skins = Vec::new();
    let mut ids = BTreeSet::new();
    let mut pos = 527;
    while v.int(pos + 1)? == 32 && v.byte(pos)? == 6 && v.short(pos + 7)? == 1 {
        require(ids.insert(v.id(pos + 9)?) && ids.len() <= 128, "invalid wall section skin")?;
        pos += 25;
    }
    require(!ids.is_empty(), "empty wall section")?;
    let mut remaining = 2048;
    for (pos, header) in v.0.windows(18).enumerate().skip(pos) {
        if header[16..] != [3, 1] || !ids.remove(&v.id(pos)?) {
            continue;
        }
        let p = pos + 91;
        let size = v.int(pos + 18)?;
        require(size >= 100 && size <= v.0.len() - pos - 22 && v.short(p - 22)? == 1, "wall section skin header")?;
        let n = v.int(p - 20)?;
        require((4..=2049).contains(&n), "wall section outline")?;
        let end = p + 16 * (n - 1);
        let arcs = v.int(end + 2)?;
        require(arcs < n && end + 20 + 16 * arcs <= pos + 22 + size, "wall section arc count")?;
        let last = end + 6 + 16 * arcs;
        require(v.short(last)? == 1 && v.int(last + 2)? == 2 && v.int(last + 10)? == n - 1, "multiple wall section contours")?;
        let mut sweeps = BTreeMap::new();
        for j in 0..arcs {
            let at = end + 6 + 16 * j;
            let a = v.int(at)?;
            let angle = v.number(at + 8)?;
            require(
                a > 0 && a + 1 < n && v.int(at + 4)? == a + 1 && angle.abs() < std::f64::consts::TAU && sweeps.insert(a, angle).is_none(),
                "invalid wall section arc",
            )?;
        }
        let pt = |i: usize| -> Result<P2> {
            let [x, y] = v.point(p + 16 * i)?;
            Ok(P2(x, y))
        };
        require((pt(0)? - pt(n - 2)?).length() < 0.001, "open wall section outline")?;
        let mut outline = Vec::new();
        for i in 0..n - 2 {
            let a = pt(i)?;
            if let Some(&angle) = sweeps.get(&(i + 1)) {
                let arc = Curve::arc(a, pt(i + 1)?, angle.to_degrees()).samples();
                outline.extend(arc.iter().take(arc.len().saturating_sub(1)).map(|&(_, p)| p));
            } else {
                outline.push(a);
            }
            require(outline.len() <= remaining, "wall section complexity")?;
        }
        remaining -= outline.len();
        let material = materials.get(&v.int(p - 57)?).cloned();
        skins.push(Skin { outline, material });
        if ids.is_empty() {
            break;
        }
    }
    require(ids.is_empty(), "missing wall section contours")?;
    let section = Section { name, skins };
    section.check()?;
    Ok(section)
}
