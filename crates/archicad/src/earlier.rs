//! Earlier ROF records with individually sized storey rows. The revision
//! belongs to the record, not the file extension or the installed application.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Layout {
    Short,
    Indexed,
    Wide,
}

pub(super) struct StraightWall {
    pub axis: [f64; 4],
    pub reversed: bool,
    pub base: f64,
    pub thickness: f64,
    pub material: usize,
    height: f64,
    offset: f64,
    location: &'static str,
    top: Option<(Id, f64)>,
}

impl StraightWall {
    pub fn apply(&self, p: &mut Value) {
        let [x, y, a, b] = self.axis;
        p["points"] = if self.reversed { json!([[a, b], [x, y]]) } else { json!([[x, y], [a, b]]) };
        p["height"] = json!(self.height);
        p["base_offset"] = json!(self.base);
        p["location"] = json!(self.location);
        p["reference_offset"] = json!(self.offset);
        if let Some((id, offset)) = self.top {
            p["top_level"] = json!(native_guid(id));
            p["top_offset"] = json!(offset);
        }
    }
}

fn after_name(v: Data<'_>, at: usize) -> Result<usize> {
    let n = v.int(at)?;
    require(n <= 65536, "element identifier length")?;
    v.bytes(at + 4, n * 2)?;
    Ok(at + 4 + n * 2)
}

impl Layout {
    // The shared field run from the wall ID through the section follows
    // fourteen additional bytes of class and layer data in wide records.
    pub fn wide_wall(v: Data<'_>) -> Result<Data<'_>> {
        Self::Wide.header(v, 53)?;
        Ok(Data(&v.0[14..]))
    }

    // The graphics directory moves the payload, but the original record
    // still owns the links. A sized hatch has one extra length word.
    pub fn graphic_offset(v: Data<'_>, at: usize) -> Result<usize> {
        Self::Wide.header(v, at)?;
        let versions = if at == 51 { 8 } else { 7 };
        require(v.short(at - 2)? == 4 && v.short(at + 22)? == versions, "graphic directory")?;
        Ok(if at == 53 && v.byte(39)? == 15 { 18 } else { 14 })
    }

    pub fn graphic(v: Data<'_>, at: usize) -> Result<Data<'_>> {
        Ok(Data(&v.0[Self::graphic_offset(v, at)?..]))
    }

    pub fn read(db: &Records) -> Option<Self> {
        let [table] = db.ids("storeys") else { return None };
        if db.get(*table).short(50) != Ok(0x101) {
            return None;
        }
        let story = db.get(*db.ids("story").first()?);
        match (story.int(49).ok()?, story.short(53).ok()?) {
            (4, 3) => Some(Self::Short),
            (7, 129) => Some(Self::Indexed),
            (7, 130) => Some(Self::Wide),
            _ => None,
        }
    }

    pub fn short_indices(self) -> bool {
        self != Self::Wide
    }

    // The wide single-segment axis has four extra bytes before its
    // count. A previous class directory also carries 96 reserved bytes.
    pub fn member(self, v: Data<'_>, column: bool) -> Result<Data<'_>> {
        require(self == Self::Wide, "member revision")?;
        let field = if column { 51 } else { 55 };
        self.header(v, field)?;
        let extra = match v.int(field + 40)? {
            532 => 4,
            522 if column => 100,
            _ => return Err("unsupported member directory".into()),
        };
        let body = Data(v.0.get(extra..).ok_or("short member record")?);
        require(body.int(if column { 113 } else { 117 })? == 1, "unsupported member segment count")?;
        Ok(body)
    }

    pub fn column(self, v: Data<'_>, p: &mut Value, level: f64) -> Result<(usize, Vec<f64>, bool)> {
        let (revision, name, section) = match self {
            Self::Short => (53, 93, 60),
            Self::Indexed => (49, 122, 28),
            Self::Wide => return Err("expected unsegmented column".into()),
        };
        self.header(v, revision)?;
        let at = after_name(v, name)?;
        require(v.int(at + 2)? == section - 15 && v.short(at + 6)? == 1, "unsupported column profile")?;
        let i = at + section;
        let [depth, width] = v.point(i)?;
        let circle = match v.byte(i - 3)? {
            0 => false,
            1 if width == depth => true,
            _ => return Err("unsupported column section".into()),
        };
        let [mut height, base] = v.point(i + 36)?;
        require(width > 0. && depth > 0. && height > 0., "column size")?;
        require((v.number(i + 119)? - std::f64::consts::FRAC_PI_2).abs() < 1e-7, "unsupported column inclination")?;
        if self == Self::Short {
            // A linked top can differ from the dormant nominal height.
            let [bottom, top] = v.point(i + 184)?;
            if (bottom - level - base).abs() < 0.001 && top > bottom {
                height = round(top - bottom);
            }
        }
        let [x, y] = v.point(i + 68)?;
        let angle = v.number(i + 127)?;
        let (sin, cos) = angle.sin_cos();
        let mirror = if v.byte(i + 116)? == 0 { 1. } else { -1. };
        let (dx, dy) = match v.byte(i - 4)? {
            0 => (0., 0.),
            2 => (0., depth / 2.),
            4 => (-mirror * width / 2., 0.),
            5 => (mirror * width / 2., 0.),
            7 => (0., -depth / 2.),
            _ => return Err("unsupported column anchor".into()),
        };
        p["at"] = json!([round(x + dx * cos - dy * sin), round(y + dx * sin + dy * cos)]);
        p["height"] = json!(height);
        p["base_offset"] = json!(base);
        p["angle"] = json!(angle.to_degrees().rem_euclid(360.));
        Ok((v.short(at + 8)?, vec![width, depth], circle))
    }

    pub fn beam(self, v: Data<'_>, p: &mut Value) -> Result<(usize, Vec<f64>)> {
        require(self == Self::Indexed, "unsupported beam revision")?;
        self.header(v, 49)?;
        let at = after_name(v, 122)?;
        // The reference offset can be outside the section. The stored
        // endpoints are already on the member axis in either case.
        let [depth, width, _, offset, x, y, u, w] = v.point(at + 26)?;
        require(depth > 0. && width > 0. && (x - u).hypot(y - w) > 0.001, "beam section or axis")?;
        require(v.number(at + 90)? == 0. && v.int(at + 121)? == 11 && v.short(at + 125)? == 1, "unsupported beam profile")?;
        p["points"] = json!([[x, y], [u, w]]);
        p["offset"] = json!(offset);
        p["end_offset"] = json!(offset);
        p["justify"] = json!("top");
        Ok((v.short(at + 127)?, vec![width, depth]))
    }

    pub(super) fn header(self, v: Data<'_>, at: usize) -> Result<()> {
        let revision = match self {
            Self::Short => 3,
            Self::Indexed => 129,
            Self::Wide => 130,
        };
        require(v.short(at)? == revision, "element revision")?;
        if self != Self::Short {
            require(v.short(at + 2)? == 3 && v.id(at + 6)? == v.id(0)?, "element class")?;
        }
        Ok(())
    }

    pub fn wall(self, v: Data<'_>, levels: &BTreeMap<i32, Level>, floor: i32) -> Result<StraightWall> {
        self.header(v, 49)?;
        let name = wall_data::after_links(v, if self == Self::Short { 83 } else { 116 })?;
        require(v.short(name)? == 1, "wall id header")?;
        let at = after_name(v, name + 2)?;
        let axis = v.point(at)?;
        let direction = v.int(at + 40)?;
        let [thickness, other, offset] = v.point(at + 65)?;
        let [upper, mut height, base] = v.point(at + 125)?;
        let top = if height == 0. {
            let next = levels.get(&(floor + 1)).ok_or("missing upper storey")?;
            height = round(next.elevation + upper - levels[&floor].elevation - base);
            Some((next.source, upper))
        } else {
            None
        };
        require(matches!(direction, 1 | 3) && thickness == other && thickness > 0. && height > 0., "wall section")?;
        let section = at + if self == Self::Short { 195 } else { 187 };
        require(matches!(v.short(section)?, 1..=3), "wall construction")?;
        // The section is sized per wall. The same revision can carry a
        // compact or extended construction before the reference links.
        let length = v.int(section - 4)?;
        require(length >= 4, "wall construction length")?;
        v.bytes(section, length)?;
        let links = section + length + 6;
        require(v.short(links - 2)? == 1, "wall reference header")?;
        // The simplified section has no separate skins. Keep the corresponding
        // side for references to the core of a compound wall.
        let location = match v.byte(wall_data::after_links(v, links)? + 1)? {
            0 | 3 => "exterior-finish",
            1 | 4 => "centre",
            2 | 5 => "interior-finish",
            _ => return Err("wall reference".into()),
        };
        Ok(StraightWall { axis, reversed: direction == 1, base, thickness, material: v.short(section + 2)?, height, offset, location, top })
    }

    pub fn floor(self, v: Data<'_>, p: &mut Value) -> Result<(usize, f64)> {
        self.header(v, 53)?;
        let (name, polygon) = match self {
            Self::Short => (81, 289),
            Self::Indexed => (114, 281),
            Self::Wide => (124, 309),
        };
        let at = after_name(v, name)?;
        let thickness = v.mm(at + 17)?;
        require(thickness > 0., "slab thickness")?;
        let material = if self.short_indices() { v.short(at + 49)? } else { v.int(at + 69)? };
        let (profile, _) = slab_contour(v, at + polygon).or_else(|_| slab_contour(v, at + polygon + 104))?;
        for (field, value) in profile.as_object().ok_or("floor profile")? {
            p[field] = value.clone();
        }
        p["offset"] = json!(round(v.mm(at)? + v.mm(at + 9)?));
        p["home_plan_only"] = json!(true);
        Ok((material, thickness))
    }

    pub fn object_at(self, v: Data<'_>) -> Result<usize> {
        self.header(v, if self == Self::Wide { 55 } else { 57 })?;
        match self {
            Self::Short => Ok(after_name(v, 85)? + 22),
            Self::Indexed => Ok(after_name(v, 122)? + 22),
            Self::Wide => Ok(143),
        }
    }

    // The placement and its pen and surface overrides move together.
    // Only use this slice for fields. Links still belong to the full record.
    pub fn object_fields(self, v: Data<'_>) -> Option<Data<'_>> {
        if self != Self::Wide {
            return None;
        }
        let at = self.object_at(v).ok()?;
        Some(Data(v.0.get(at - 129..)?))
    }

    pub fn opening(self, v: Data<'_>) -> Result<(usize, usize)> {
        if self == Self::Wide {
            self.header(v, 57)?;
            return Ok((137, after_name(v, 221)? + 24));
        }
        self.header(v, 59)?;
        // The class directory can contain two different version counts
        // even for openings saved in the same project.
        let name = if self == Self::Short {
            87
        } else {
            let count = v.short(81)?;
            require(matches!(count, 8 | 9), "opening versions")?;
            108 + 2 * count
        };
        let size = after_name(v, name)? + 12;
        Ok((size, size + 77))
    }

    pub fn line_at(self, v: Data<'_>, border: bool) -> usize {
        match self {
            Self::Short if border => 107,
            Self::Short => 103,
            Self::Indexed => 136,
            Self::Wide if border && v.short(41) == Ok(4) => 178,
            Self::Wide if !border && v.int(41) == Ok(166) => 178,
            Self::Wide => 150,
        }
    }
}

impl Project<'_> {
    fn earlier_materials(&mut self, layout: Layout) -> Result<()> {
        let name_at = if layout == Layout::Short { 48 } else { 51 };
        for kind in ["surface", "building"] {
            for &id in self.db.ids(kind) {
                self.progress.check()?;
                let v = self.db.get(id);
                let read = || -> Result<(usize, usize, String)> {
                    let at = name_at + if kind == "surface" { 4 } else { 0 };
                    let start = after_name(v, at)?;
                    let key = v.short(start)?;
                    let name = v.text(at)?;
                    require(!name.trim().is_empty(), "empty material")?;
                    // The optional picture is stored inline before the time stamp.
                    let fields = start + 14 + v.int(start + 6)?;
                    v.bytes(fields, 16)?;
                    Ok((key, fields, name))
                };
                let (key, fields, name) = match read() {
                    Ok(value) => value,
                    Err(why) => {
                        self.report.skip(kind, id, &why);
                        continue;
                    }
                };
                if kind == "surface" {
                    let at = fields + 2;
                    let channel = |i| v.short(at + i).map(|x| ((x + 128) / 257) as u8);
                    let alpha = v.short(at + 12)?;
                    require(alpha <= 100 && self.surfaces.insert(key, name.clone()).is_none(), "invalid surface")?;
                    let mat = self.session.model_mut().materials.entry(name).or_default();
                    mat.color = [channel(0)?, channel(2)?, channel(4)?];
                    mat.surface_index = Some(key);
                    mat.transparency = alpha as u8;
                } else {
                    let finish = v.short(after_name(v, fields + 2)? + 10)?;
                    require(self.materials.insert(key, finish).is_none(), "ambiguous building material")?;
                    self.plain_material(key, finish, &name);
                    if self.surfaces.contains_key(&finish) {
                        self.report.partial(id, "surface only, no physical properties");
                    } else {
                        self.report.partial(id, "building material without a resolved surface or physical properties");
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn earlier_project(&mut self, layout: Layout) -> Result<()> {
        let db = self.db;
        // Wide records already went through the shared library, surface
        // and placement pass. Only their construction records differ here.
        if layout.short_indices() {
            self.progress.phase(ui_msg!("Reading materials"), 0, 9, 15);
            self.earlier_materials(layout)?;
            let parts = self.placed_parts()?;
            self.progress.phase(ui_msg!("Building object geometry"), parts.len() as u64, 15, 32);
            self.objects(parts)?;
        }
        let kinds = ["wall", "floor", "roof", "multi-roof", "column", "beam", "window", "door"];
        let total: usize = kinds.iter().map(|kind| db.ids(kind).len()).sum();
        self.progress.phase(ui_msg!("Building walls and slabs"), total as u64, if layout.short_indices() { 32 } else { 78 }, 87);
        let start = self.session.model.elements.len();
        for kind in kinds {
            for &id in db.ids(kind) {
                self.progress.check()?;
                let v = db.get(id);
                let mut place = || -> Result<()> {
                    let floor = *self.databases.get(&db.link(v, "database")?).ok_or("unknown storey")?;
                    match kind {
                        "door" | "window" => self.opening(id, v, kind, floor),
                        "wall" if layout == Layout::Wide => self.element(kind, id, Layout::wide_wall(v)?, floor),
                        _ => self.construct_element(kind, id, v, floor, Some(layout)),
                    }
                };
                if let Err(why) = place() {
                    self.report.skip(kind, id, &why);
                }
                self.progress.step(1);
            }
        }
        self.objects.install(&mut self.session, self.progress, &mut self.report)?;
        require(self.session.model.elements.len() > start, "no supported model elements in this revision")?;
        for kind in ["curtain-wall", "morph", "shell", "stair", "railing", "opening", "skylight", "dimension"] {
            if kind == "dimension" && layout == Layout::Wide {
                continue;
            }
            for &id in db.ids(kind) {
                self.report.skip(kind, id, "unsupported record revision");
            }
        }
        self.progress.phase(ui_msg!("Preparing views and attributes"), 0, 87, 90);
        let mut ink = hatch::Ink::default();
        if layout == Layout::Wide {
            self.saved_views()?;
            let owners = self.dimension_sources()?;
            self.palettes()?;
            ink = hatch::Ink::read(db, &self.session.model.pen_sets);
            self.plan_annotations(&mut ink)?;
            self.document_dimensions(owners)?;
        } else {
            self.earlier_zones()?;
            let plans: BTreeMap<_, _> = self.databases.iter().map(|(&database, &n)| (n, database)).collect();
            for (n, database) in plans {
                self.annotations_on(database, self.levels[&n].source, 100.)?;
            }
        }
        if let Err(why) = self.book(ink) {
            self.progress.check()?;
            for &id in db.ids("layout") {
                if self.session.model.elements.get(native_guid(id)).is_none() {
                    self.report.skip("layout", id, &why);
                }
            }
        }
        Ok(())
    }
}

#[test]
fn wide_placements_share_fields_but_lines_have_two_frame_lengths() {
    let mut record = [0; 240];
    record[55] = 130;
    record[57] = 3;
    record[143..151].copy_from_slice(&12.5_f64.to_le_bytes());
    record[237] = 7;
    let fields = Layout::Wide.object_fields(Data(&record)).unwrap();
    assert_eq!(fields.number(129).unwrap(), 12.5);
    assert_eq!(objects::instance_pen(fields), Some(7));
    record[61] = 1;
    assert!(Layout::Wide.object_fields(Data(&record)).is_none());
    for (length, offset) in [(138, 150), (166, 178)] {
        record[41] = length;
        assert_eq!(Layout::Wide.line_at(Data(&record), false), offset);
    }
}

#[test]
fn short_column_follows_the_mirrored_anchor_and_linked_top() {
    let mut b = vec![0; 357];
    b[53] = 3;
    b[99] = 45;
    b[103] = 1;
    b[105] = 8;
    let section = 157;
    b[section - 4] = 4;
    b[section + 116] = 1;
    for (field, value) in [
        (0, 0.3_f64),
        (8, 0.5),
        (36, 2.),
        (44, -0.1),
        (68, 3.),
        (76, 1.),
        (119, std::f64::consts::FRAC_PI_2),
        (127, std::f64::consts::FRAC_PI_2),
        (184, 3.9),
        (192, 7.1),
    ] {
        b[section + field..section + field + 8].copy_from_slice(&value.to_le_bytes());
    }
    let mut p = json!({});
    assert_eq!(Layout::Short.column(Data(&b), &mut p, 4000.).unwrap(), (8, vec![500., 300.], false));
    assert_eq!(p["at"], json!([3000., 1250.]));
    assert_eq!(p["height"], 3200.);
    assert_eq!(p["angle"], 90.);
    b[103] = 3;
    assert!(Layout::Short.column(Data(&b), &mut p, 4000.).is_err());
}

#[test]
fn indexed_beam_follows_the_variable_name_and_checks_its_section() {
    let mut b = vec![0; 270];
    b[49] = 129;
    b[51] = 3;
    b[122] = 2;
    let at = 130;
    for (j, value) in [0.4_f64, 0.2, -0.3, 2.8, 1., 2., 4., 2.].into_iter().enumerate() {
        b[at + 26 + 8 * j..at + 34 + 8 * j].copy_from_slice(&value.to_le_bytes());
    }
    b[at + 121] = 11;
    b[at + 125] = 1;
    b[at + 127] = 9;
    let mut p = json!({});
    assert_eq!(Layout::Indexed.beam(Data(&b), &mut p).unwrap(), (9, vec![200., 400.]));
    assert_eq!(p["points"], json!([[1000., 2000.], [4000., 2000.]]));
    assert_eq!(p["end_offset"], 2800.);
    b[at + 125] = 3;
    assert!(Layout::Indexed.beam(Data(&b), &mut p).is_err());
}

#[test]
fn short_wall_keeps_the_axis_and_uses_the_next_storey() {
    let mut bytes = vec![0; 380];
    bytes[49] = 3;
    bytes[87] = 1;
    bytes[89] = 1;
    bytes[93] = b'A';
    let at = 95;
    bytes[at + 40] = 1;
    bytes[at + 191] = 45;
    bytes[at + 195] = 1;
    bytes[at + 244] = 1;
    bytes[at + 246] = 1;
    bytes[at + 250] = 6;
    bytes[at + 252] = 4;
    bytes[at + 268] = 1;
    bytes[at + 273] = 2;
    bytes[at + 197..at + 199].copy_from_slice(&513u16.to_le_bytes());
    for (i, n) in [(16, 5.5_f64), (65, 0.18), (73, 0.18), (125, -0.2), (141, 0.1)] {
        bytes[at + i..at + i + 8].copy_from_slice(&n.to_le_bytes());
    }
    let levels = BTreeMap::from([
        (-1, Level { source: 10, elevation: -3100., name: "Lower".into() }),
        (0, Level { source: 11, elevation: 0., name: "Ground".into() }),
    ]);
    let wall = Layout::Short.wall(Data(&bytes), &levels, -1).unwrap();
    assert_eq!((wall.height, wall.thickness, wall.material), (2800., 180., 513));
    assert_eq!(wall.top, Some((11, -200.)));
    let mut p = json!({});
    wall.apply(&mut p);
    assert_eq!(p["location"], "interior-finish");
    assert_eq!(p["points"], json!([[5500., 0.], [0., 0.]]));
    assert!(Layout::Indexed.wall(Data(&bytes), &levels, -1).is_err());
    assert!(Layout::Short.wall(Data(&bytes[..at + 198]), &levels, -1).is_err());
    bytes.drain(at + 208..at + 240);
    bytes[at + 191] = 13;
    bytes[at + 241] = 4;
    assert_eq!(Layout::Short.wall(Data(&bytes), &levels, -1).unwrap().location, "centre");
    bytes[at + 191] = 255;
    assert!(Layout::Short.wall(Data(&bytes), &levels, -1).is_err());
}
