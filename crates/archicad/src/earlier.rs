//! Earlier ROF records with individually sized storey rows. The revision
//! belongs to the record, not the file extension or the installed application.
use super::*;
use object_definitions::Shape;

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

    fn header(self, v: Data<'_>, at: usize) -> Result<()> {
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

    fn opening(self, v: Data<'_>) -> Result<(usize, usize)> {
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
                    if finish == 0 || self.surfaces.contains_key(&finish) {
                        let m = self.session.model_mut();
                        // A building material can deliberately have no surface.
                        // Its walls still have a valid section and identity.
                        let mut mat = self.surfaces.get(&finish).map(|surface| m.materials[surface].clone()).unwrap_or_default();
                        mat.surface_index = None;
                        let name = if m.materials.contains_key(&name) { format!("{name} · {key}") } else { name };
                        if let std::collections::btree_map::Entry::Vacant(slot) = m.materials.entry(name.clone()) {
                            self.building_names.insert(key, name.clone());
                            slot.insert(mat);
                        }
                    }
                    self.report.partial(id, "surface only, no physical properties");
                }
            }
        }
        Ok(())
    }

    fn earlier_opening(&mut self, layout: Layout, kind: &str, id: Id, floor: i32) -> Result<()> {
        let v = self.db.get(id);
        let host = self.walls.get(&self.db.link(v, "wall")?).ok_or("missing host wall")?;
        let (size, station) = layout.opening(v)?;
        let [width, height] = v.point(size)?;
        let offset = v.mm(station)?;
        let offset = if host.reversed { host.length - offset } else { offset };
        let level = &self.levels[&host.level];
        let mut sill = v.mm(station + 40)?;
        if v.byte(station + 89)? == 2 {
            sill = round(sill + self.levels[&floor].elevation - level.elevation - host.base_offset);
        }
        require(width > 0. && height > 0. && (0.0..=host.length).contains(&offset), "opening placement")?;
        let item = json!({"wall":host.id,"level":native_guid(level.source),"offset":offset,"sill":sill,"flip_hand":v.byte(size-5)?!=0});
        let mut shape = Shape { dims: json!({"Width":width,"Height":height}), ..Shape::default() };
        if kind == "window" {
            shape.dims["Sill Height"] = json!(sill);
        }
        shape.block(["-Width / 2", "Width / 2"], ["0", "Height"], ["-Wall Thickness / 2", "Wall Thickness / 2"], "");
        self.objects.register(kind, if kind == "window" { "Окно · Габарит" } else { "Дверь · Габарит" }, shape, Some((id, item)));
        self.objects.proxies += 1;
        self.report.partial(id, "opening dimensions without panels");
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
        let kinds = ["wall", "floor", "window", "door"];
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
                        "door" | "window" => self.earlier_opening(layout, kind, id, floor),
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
        for kind in
            ["roof", "multi-roof", "column", "beam", "morph", "shell", "stair", "railing", "opening", "skylight", "dimension", "zone"]
        {
            if kind == "zone" && layout == Layout::Wide {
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
            self.palettes()?;
            ink = hatch::Ink::read(db, &self.session.model.pen_sets);
            self.plan_annotations(&mut ink)?;
        } else {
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
