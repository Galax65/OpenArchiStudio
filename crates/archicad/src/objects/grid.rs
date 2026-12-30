//! A straight all-storey grid is a datum. Its marker is a library part,
//! but its length and its two labelled ends belong to the axis itself.
use super::*;
use openarchistudio_core::geom::P2;
use openarchistudio_core::grids::GridType;
use openarchistudio_core::ids::Guid;
use openarchistudio_core::model::{Element, Grid};

pub(super) fn is_grid(p: &Params) -> bool {
    ["ac_length", "ac_markerstart", "ac_markerend", "ac_storyvisibility_i", "ac_linevisibility_i", "ac_markertype_i"]
        .iter()
        .all(|key| p.has(key))
}

struct Axis {
    name: String,
    start: P2,
    end: P2,
    style: GridType,
    pen: u8,
    line: usize,
}

impl Axis {
    fn load(db: &Records, v: Data<'_>, part: Id) -> Result<Self> {
        let p = db.get(part);
        let inputs = if db.many(p, "current-inputs").is_empty() { "params" } else { "current-inputs" };
        Self::read(v, db.one(p, inputs)?)
    }

    // Projections have their own placement in the drawing plane. A marker
    // name alone is not evidence that two axes are the same.
    fn projected_extent(&self, copy: &Self, right: P2) -> Option<[f64; 2]> {
        let x = self.start.dot(right);
        let [a, b] = [copy.start.1, copy.end.1];
        (self.name == copy.name
            && self.pen == copy.pen
            && self.line == copy.line
            && self.style == copy.style
            && (self.end.dot(right) - x).abs() <= 0.01
            && (copy.start.0 - x).abs() <= 0.01
            && (copy.end.0 - x).abs() <= 0.01
            && a.abs().max(b.abs()) <= 1e8
            && (a - b).abs() >= 0.001)
            .then_some([a, b])
    }

    fn read(v: Data<'_>, table: Data<'_>) -> Result<Self> {
        let n = table.int(57)?;
        require(n <= 8192 && n <= table.0.len().saturating_sub(73) / 72, "grid parameter count")?;
        let mut fields = BTreeMap::new();
        for i in 0..n {
            let at = 73 + i * 72;
            if table.byte(at + 2)? != 0 || !table.bytes(at + 24, 3)?.eq_ignore_ascii_case(b"ac_") {
                continue;
            }
            let f = source_parameters::field(table, at, 73 + n * 72)?;
            require(fields.insert(f.name.to_ascii_lowercase(), f).is_none(), "ambiguous grid parameter")?;
        }
        let get = |key: &str, kind: &str| {
            fields.get(key).filter(|f| f.kind == kind).map(|f| &f.value).ok_or_else(|| format!("missing grid {key}"))
        };
        let flag = |key| get(key, "boolean")?.as_bool().ok_or_else(|| format!("invalid grid {key}"));
        let value = |key, kind| get(key, kind)?.as_f64().ok_or_else(|| format!("invalid grid {key}"));
        let text = |key| {
            get(key, "text")?
                .as_str()
                .filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
                .map(str::to_string)
                .ok_or_else(|| format!("invalid grid {key}"))
        };
        require(
            value("ac_type_i", "integer")? == 1.
                && value("ac_storyvisibility_i", "integer")? == 1.
                && value("ac_linevisibility_i", "integer")? == 1.
                && value("ac_extension", "length_mm")? == 0.
                && value("ac_staggerdist", "length_mm")? == 0.
                && !flag("ac_showin3d")?,
            "unsupported grid extent or visibility",
        )?;
        require(
            value("ac_markertype_i", "integer")? == 1.
                && !flag("ac_markerrot")?
                && value("ac_textstyle_1", "integer")? == 0.
                && value("ac_textcharspacefactor_1", "number")? == 1.,
            "unsupported grid lettering or symbol",
        )?;
        let pen = get("ac_linepen", "pen")?.as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| *n > 0).ok_or("invalid grid pen")?;
        require(value("ac_markerpen", "pen")? == f64::from(pen) && value("ac_textpen_1", "pen")? == f64::from(pen), "mixed grid pens")?;
        let line = get("ac_linetype", "line")?.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("invalid grid line style")?;
        let style = GridType {
            // The archive stores individual, view-specific copies.
            automatic_sections: false,
            start_marker: flag("ac_markerstart")?,
            end_marker: flag("ac_markerend")?,
            bubble_diameter: Some(value("ac_markersize", "number")?),
            font: text("ac_textfont_1")?,
            text_size: value("ac_textsize_1", "number")?,
            width_factor: value("ac_textcharwidthfactor_1", "number")?,
            color: [0; 3],
            ..Default::default()
        };
        let name = text("ac_markertext_1")?;
        let [x, y] = v.point(129)?;
        let (sin, cos) = v.number(145)?.sin_cos();
        let length = value("ac_length", "length_mm")?;
        require((0.001..=1e8).contains(&length) && v.byte(124)? <= 1, "invalid grid axis")?;
        let advance = if v.byte(124)? == 0 { length } else { -length };
        let start = P2(x, y);
        let end = P2(round(x + advance * cos), round(y + advance * sin));
        Ok(Self { name, start, end, style, pen, line })
    }
}

impl Project<'_> {
    /// Keep a single editable grid. Only its heights belong to each view.
    pub(crate) fn project_grids(&mut self, sources: impl Iterator<Item = (Id, Guid, P2)>) -> Result<()> {
        let db = self.db;
        let m = &self.session.model;
        let mut plans = HashMap::new();
        for (&key, item) in m.elements.iter() {
            let Element::Grid(g) = item else { continue };
            let guid = m.guid(key);
            let id = native_guid(guid.as_u128()).as_u128();
            if db.is(id, "object") {
                let v = db.get(id);
                let axis = Axis::load(db, v, db.link(v, "part")?)?;
                plans.insert(g.name.clone(), (guid, axis));
            }
        }
        if plans.is_empty() {
            return Ok(());
        }
        // All saved variations of the same cut share its projected axes,
        // never the axes of a different database at the same orientation.
        let mut siblings = HashMap::<Guid, Vec<Guid>>::new();
        for src in &m.browser.sources {
            if matches!(src.kind.as_str(), "section-source" | "elevation-source") {
                siblings.entry(src.source).or_default().push(src.id);
            }
        }
        let mut owners = HashMap::new();
        for (database, view, right) in sources {
            let marker = match m.elements.get(view) {
                Some(Element::View3D(v)) => v.document.as_ref().map(|d| d.source),
                Some(Element::Section(_)) => m.browser.sources.iter().find(|s| s.id == view).map(|s| s.source),
                _ => None,
            };
            let Some(marker) = marker else { continue };
            let views = siblings.entry(marker).or_default();
            if !views.contains(&view) {
                views.push(view);
            }
            owners.insert(database, (marker, right));
        }
        if owners.is_empty() {
            return Ok(());
        }
        let mut extents = BTreeMap::new();
        for &id in db.ids("object") {
            self.progress.check()?;
            let v = db.get(id);
            let mut keys = db.many(v, "section-db");
            keys.extend(db.many(v, "elevation-db"));
            let [key] = keys.as_slice() else { continue };
            let Some(&(marker, right)) = owners.get(key) else { continue };
            let Ok(part) = db.link(v, "part") else { continue };
            let Ok(params) = Params::load(db, part, "object") else { continue };
            if !is_grid(&params) {
                continue;
            }
            let copy = match Axis::load(db, v, part) {
                Ok(copy) => copy,
                Err(why) => {
                    self.report.skip("grid projection", id, &why);
                    continue;
                }
            };
            let Some((guid, z)) = plans.get(&copy.name).and_then(|(g, a)| Some((*g, a.projected_extent(&copy, right)?))) else {
                self.report.skip("grid projection", id, "no matching axis and station");
                continue;
            };
            let slot = extents.entry((marker, guid)).or_insert(Some(z));
            if *slot != Some(z) {
                *slot = None;
                self.report.skip("grid projection", id, "ambiguous grid heights");
            }
        }
        let m = self.session.model_mut();
        let mut count = 0usize;
        for ((marker, guid), z) in extents {
            let Some(z) = z else { continue };
            for &view in &siblings[&marker] {
                let graphics = match m.elements.get_mut(view) {
                    Some(Element::View3D(v)) => &mut v.graphics,
                    Some(Element::Section(s)) => &mut s.graphics,
                    _ => continue,
                };
                count += 1;
                require(
                    count <= 1_000_000 && graphics.elements.len() < openarchistudio_core::graphics::MAX_ENTRIES,
                    "too many grid projections",
                )?;
                graphics.elements.entry(guid).or_default().grid_extent = Some(z);
            }
        }
        Ok(())
    }

    pub(super) fn place_grid(&mut self, id: Id, part: Id, names: &mut HashSet<String>) -> Result<()> {
        let v = self.db.get(id);
        require(self.databases.contains_key(&self.db.link(v, "database")?), "grid outside a model storey")?;
        let Axis { name, start, end, mut style, pen, line } = Axis::load(self.db, v, part)?;
        require(!names.contains(&name), "duplicate grid name")?;
        let m = &self.session.model;
        let line_style = self.line_types.get(&line).and_then(|key| m.line_styles.get(key));
        let missing_style = line_style.is_none();
        style.line_pattern = line_style.and_then(|s| s.pattern.clone());
        if let Some(ink) = m.pens(None).entry(pen) {
            style.color = ink.rgb;
        }
        let existing = m.grid_types.iter().find(|(_, t)| **t == style).map(|(n, _)| n.clone());
        let type_name = match existing {
            Some(n) => n,
            None => {
                let mut n = 1;
                let key = loop {
                    let key = format!("{} · {n}", m.language.word("Grid"));
                    if !m.grid_types.contains_key(&key) {
                        break key;
                    }
                    n += 1;
                };
                style.check(&key, &m.line_patterns)?;
                self.session.model_mut().grid_types.insert(key.clone(), style);
                key
            }
        };
        let item = Grid { name: name.clone(), start, end, type_name, ..Grid::default() };
        self.add_paper_element(id, Element::Grid(item))?;
        names.insert(name);
        self.objects.pens.insert(id, usize::from(pen));
        if missing_style {
            self.report.partial(id, "unresolved grid line style");
        }
        Ok(())
    }
}

#[test]
fn projected_grid_needs_a_matching_station_style_and_direction() {
    let axis = |a, b| Axis { name: "K2".into(), start: a, end: b, style: Default::default(), pen: 7, line: 4 };
    let plan = axis(P2(180., 850.), P2(600., 850.));
    let right = P2(0., -1.);
    let mut copy = axis(P2(-850., 2300.), P2(-850., -300.));
    assert_eq!(plan.projected_extent(&copy, right), Some([2300., -300.]));
    assert_eq!(plan.projected_extent(&copy, P2(0., 1.)), None);
    copy.style.end_marker = false;
    assert_eq!(plan.projected_extent(&copy, right), None);
    copy.style.end_marker = true;
    copy.end.0 += 1.;
    assert_eq!(plan.projected_extent(&copy, right), None);
}

#[test]
fn straight_grid_uses_typed_text_paper_size_and_the_reflected_local_axis() {
    // Use the full table reader, including the offset of a non-ASCII marker.
    let fields = [
        ("AC_Type_I", 0, 1.),
        ("AC_StoryVisibility_I", 0, 1.),
        ("AC_LineVisibility_I", 0, 1.),
        ("AC_MarkerType_I", 0, 1.),
        ("AC_TextStyle_1", 0, 0.),
        ("AC_MarkerStart", 13, 1.),
        ("AC_MarkerEnd", 13, 0.),
        ("AC_ShowIn3D", 13, 0.),
        ("AC_MarkerRot", 13, 0.),
        ("AC_LinePen", 11, 8.),
        ("AC_TextPen_1", 11, 8.),
        ("AC_MarkerPen", 11, 8.),
        ("AC_LineType", 8, 3.),
        ("AC_Extension", 2, 0.),
        ("AC_StaggerDist", 2, 0.),
        ("AC_Length", 2, 4.125),
        ("AC_MarkerSize", 4, 7.5),
        ("AC_TextSize_1", 4, 2.4),
        ("AC_TextCharWidthFactor_1", 4, 0.8),
        ("AC_TextCharSpaceFactor_1", 4, 1.),
        ("AC_TextFont_1", 12, 0.),
        ("AC_MarkerText_1", 12, 0.),
    ];
    let mut table = vec![0; 73 + fields.len() * 72];
    table[57..61].copy_from_slice(&(fields.len() as u32).to_le_bytes());
    for (i, (key, code, value)) in fields.into_iter().enumerate() {
        let at = 73 + 72 * i;
        table[at] = code;
        table[at + 24..at + 24 + key.len()].copy_from_slice(key.as_bytes());
        match code {
            2..=4 => table[at + 16..at + 24].copy_from_slice(&f64::to_le_bytes(value)),
            12 => {
                let text = if key == "AC_TextFont_1" { "Arial" } else { "Ж-8" };
                let bytes: Vec<_> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
                let offset = (table.len() - 57) as u32;
                table[at + 56..at + 60].copy_from_slice(&offset.to_le_bytes());
                table[at + 60..at + 64].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
                table.extend(bytes);
            }
            _ => table[at + 16..at + 20].copy_from_slice(&(value as u32).to_le_bytes()),
        }
    }
    let mut v = vec![0; 153];
    v[129..137].copy_from_slice(&1.25f64.to_le_bytes());
    v[137..145].copy_from_slice(&2.75f64.to_le_bytes());
    v[145..153].copy_from_slice(&std::f64::consts::FRAC_PI_2.to_le_bytes());
    for mirror in [0, 1] {
        v[124] = mirror;
        let a = Axis::read(Data(&v), Data(&table)).unwrap();
        assert_eq!(a.name, "Ж-8");
        assert_eq!(a.start, P2(1250., 2750.));
        assert_eq!(a.end, P2(1250., if mirror == 1 { -1375. } else { 6875. }));
        assert_eq!(a.style.bubble_diameter, Some(7.5));
        assert!(a.style.start_marker && !a.style.end_marker);
        assert_eq!((a.pen, a.line), (8, 3));
    }
    assert!(Axis::read(Data(&v), Data(&table[..table.len() - 1])).is_err());
    table[73 + 16] = 2;
    assert!(Axis::read(Data(&v), Data(&table)).is_err());
}
