//! The wall and the openings it hosts must use the same section and levels.
use super::{BTreeMap, Data, HashMap, Id, Level, Records, Result, require, round, wall_outline};

/// Variable-length reference lists can precede both the element ID and
/// the reference line. Each link carries a GUID and a local identifier.
fn after_links(v: Data<'_>, count_at: usize) -> Result<usize> {
    let count = v.int(count_at)?;
    require(count <= 65536, "wall link count")?;
    let mut at = count_at + 4;
    for _ in 0..count {
        require(v.short(at)? == 6 && v.id(at + 2)? != 0 && v.int(at + 18)? != 0, "wall link")?;
        at += 22;
    }
    Ok(at)
}

pub(super) fn wall_start(v: Data<'_>) -> Result<usize> {
    let after = after_links(v, 116)?;
    if after != 120 {
        require(v.short(114)? == 1 && v.short(after)? == 1, "wall id header")?;
    }
    let len = v.int(after + 2)?;
    require(len <= 65536, "wall id length")?;
    Ok(after + 6 + 2 * len)
}

fn fields(v: Data<'_>, at: usize, polygon: bool) -> Result<usize> {
    if polygon {
        let n = v.int(at + 249)?;
        require(
            (4..=100_000).contains(&n)
                && v.short(at + 215)? == 31
                && v.int(at + 253)? == 0
                && v.int(at + 257)? == 1
                && v.int(at + 210)? == 127 + 24 * n,
            "unsupported wall contour",
        )?;
        return Ok(at + 14 + v.int(at + 210)?);
    }
    if v.byte(at + 204)? == 1 && v.int(at + 205)? == 2 && v.int(at + 209)? == 0 {
        // A pair of edge records also occurs on straight, rectangular walls.
        // Verify both the coordinates and the section header that follows.
        for i in 0..12 {
            v.number(at + 213 + i * 8)?;
        }
        let next = at + 104;
        require(v.short(next + 205)? == 3 && v.short(next + 209)? == 2 && v.short(next + 213)? == 1, "wall edges")?;
        return Ok(next);
    }
    Ok(at)
}

pub(super) struct Skin {
    pub material: usize,
    pub thickness: f64,
    pub function: &'static str,
}

pub(super) struct Composite {
    pub index: usize,
    pub name: String,
    pub skins: Vec<Skin>,
    thickness: f64,
}

impl Composite {
    fn read(v: Data<'_>, at: usize, index: usize) -> Result<Self> {
        let name = v.text(55)?;
        let thickness = v.mm(at + 35)?;
        let count = v.short(at + 43)?;
        require(
            !name.trim().is_empty()
                && v.short(at)? == 1
                && v.short(at + 6)? & 4 != 0
                && thickness > 0.
                && (1..=openarchistudio_core::model::MAX_LAYERS).contains(&count),
            "wall composite header",
        )?;
        let mut skins = Vec::with_capacity(count);
        for i in 0..count {
            let pos = at + 45 + i * 23;
            require(v.short(pos)? == 0x105 && v.int(pos + 2)? == 17 && v.short(pos + 6)? == 1, "wall skin header")?;
            let material = v.int(pos + 8)?;
            let thickness = v.mm(pos + 15)?;
            require(material > 0 && thickness > 0., "wall skin")?;
            let function = match v.byte(pos + 14)? {
                1 => "structure",
                5 => "finish",
                6 => "substrate",
                _ => return Err("unsupported wall skin function".into()),
            };
            skins.push(Skin { material, thickness, function });
        }
        let total: f64 = skins.iter().map(|s| s.thickness).sum();
        require((total - thickness).abs() <= 0.001, "wall skin thicknesses")?;
        Ok(Self { index, name, skins, thickness })
    }
}

#[derive(Default)]
pub(super) struct Composites(HashMap<usize, Option<Composite>>);

impl Composites {
    pub fn read(db: &Records) -> Self {
        let mut result = Self::default();
        for &id in db.ids("composite") {
            let v = db.get(id);
            let Ok(length @ 1..=65536) = v.int(55) else { continue };
            let at = 59 + 2 * length;
            let Ok(index) = v.int(at + 2) else { continue };
            result.0.entry(index).and_modify(|slot| *slot = None).or_insert_with(|| Composite::read(v, at, index).ok());
        }
        result
    }
}

pub(super) struct Section<'a> {
    pub at: usize,
    pub polygon: bool,
    pub reversed: bool,
    pub thickness: f64,
    pub height: f64,
    pub top: Option<(Id, f64)>,
    pub material: usize,
    pub composite: Option<&'a Composite>,
    pub profile: bool,
    fields: usize,
}

impl<'a> Section<'a> {
    pub fn read(v: Data<'_>, storey: Option<(&BTreeMap<i32, Level>, i32)>, composites: &'a Composites) -> Result<Self> {
        let at = wall_start(v)?;
        let polygon = v.byte(at + 209)? == 1;
        let fields = fields(v, at, polygon)?;
        let [thickness, other] = v.point(at + 77)?;
        let mut height = v.mm(at + 153)?;
        let mut top = None;
        // A zero free height uses offsets from the home and next storeys.
        if height == 0. {
            let (levels, floor) = storey.ok_or("missing wall storeys")?;
            let base = levels.get(&floor).ok_or("missing wall base")?;
            let upper = levels.get(&(floor + 1)).ok_or("missing wall top")?;
            let offset = v.mm(at + 145)?;
            height = round(upper.elevation + offset - base.elevation - v.mm(at + 161)?);
            top = Some((upper.source, offset));
        }
        require(thickness > 0. && height.is_finite() && height > 0., "wall section")?;
        if polygon {
            require(openarchistudio_core::geom::area(&wall_outline(v, at)?).abs() > 0., "degenerate polygonal wall")?;
        } else {
            require(matches!(v.int(at + 40)?, 1 | 3), "wall axis")?;
            require(thickness == other, "wall section")?;
        }
        let structure = v.short(fields + 225)?;
        let (material, composite) = match structure {
            1 | 3 => (v.int(fields + 215)?, None),
            2 => {
                let index = v.int(fields + 229)?;
                let c = composites.0.get(&index).and_then(Option::as_ref).ok_or("missing or ambiguous wall composite")?;
                require((c.thickness - thickness).abs() <= 0.001, "wall composite thickness")?;
                let core = c.skins.iter().find(|s| s.function == "structure").unwrap_or(&c.skins[0]);
                (core.material, Some(c))
            }
            _ => return Err("unsupported wall structure".into()),
        };
        require(material <= 65535, "wall structure")?;
        let reversed = !polygon && v.int(at + 40)? == 1;
        Ok(Self { at, polygon, reversed, thickness, height, top, material, composite, profile: structure == 3, fields })
    }

    pub fn location(&self, v: Data<'_>) -> Result<&'static str> {
        let pos = if v.short(47)? == 131 { self.fields + 239 } else { after_links(v, self.fields + 240)? + 1 };
        Ok(match v.byte(pos)? {
            0 => "exterior-finish",
            1 => "centre",
            2 => "interior-finish",
            3 if self.composite.is_some() => "exterior-core",
            5 if self.composite.is_some() => "interior-core",
            _ => return Err("wall reference".into()),
        })
    }
}

#[test]
fn straight_wall_with_edge_records_retains_its_axis_and_material() {
    let at = 126;
    let s = at + 104;
    let mut wall = vec![0; s + 260];
    wall[at + 40] = 3;
    let put = |wall: &mut [u8], offset: usize, n: f64| wall[offset..offset + 8].copy_from_slice(&n.to_le_bytes());
    put(&mut wall, at + 77, 0.065);
    put(&mut wall, at + 85, 0.065);
    put(&mut wall, at + 153, 1.55);
    wall[at + 204] = 1;
    wall[at + 205] = 2;
    put(&mut wall, at + 213, 1.5);
    wall[s + 205] = 3;
    wall[s + 209] = 2;
    wall[s + 213] = 1;
    wall[s + 215] = 17;
    wall[s + 225] = 1;
    let composites = Composites::default();
    let section = Section::read(Data(&wall), None, &composites).unwrap();
    assert!(!section.polygon && !section.reversed && section.top.is_none());
    assert_eq!((section.thickness, section.height, section.material), (65., 1550., 17));
    wall[s + 205] = 0;
    assert!(Section::read(Data(&wall), None, &composites).is_err());
}

#[test]
fn wall_links_and_skins_reject_incomplete_records() {
    let mut bytes = vec![0; 158];
    bytes[116] = 2;
    bytes[120] = 6;
    bytes[122] = 4;
    bytes[138] = 1;
    assert!(wall_start(Data(&bytes)).is_err());
    let at = 61;
    let pos = at + 45;
    let mut bytes = vec![0; pos + 23];
    bytes[55] = 1;
    bytes[59] = b'A';
    bytes[at] = 1;
    bytes[at + 6] = 4;
    bytes[at + 35..at + 43].copy_from_slice(&0.18_f64.to_le_bytes());
    bytes[at + 43] = 1;
    bytes[pos..pos + 8].copy_from_slice(&[5, 1, 17, 0, 0, 0, 1, 0]);
    bytes[pos + 8] = 3;
    bytes[pos + 14] = 1;
    bytes[pos + 15..].copy_from_slice(&0.17_f64.to_le_bytes());
    assert!(Composite::read(Data(&bytes), at, 8).is_err());
    bytes[pos + 15..].copy_from_slice(&0.18_f64.to_le_bytes());
    assert!(Composite::read(Data(&bytes), at, 8).is_ok());
    bytes[at + 43] = 2;
    assert!(Composite::read(Data(&bytes), at, 8).is_err());
}
