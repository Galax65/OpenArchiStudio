//! Build placed objects from project descriptors and validated native
//! forms supplied by the optional reader for an exact library revision.
use super::*;
use object_definitions::Shape;
use std::f64::consts::TAU;

mod armchair;
mod dining;
mod folding;
mod grid;
mod return_stair;

pub(super) const MAX_GUARD_BARS: usize = 16;
pub(super) const MAX_ROW_CHAIRS: usize = 32;

// A save can discard an object's generated bounding rectangle. Recover a
// placement from other instances only when this very revision agrees on
// its local insertion point. Normalize the reflection before comparing anchors.
type Anchors = HashMap<(Id, Id, bool), Option<[i8; 2]>>;

fn placement_at(db: &Records, v: Data<'_>) -> Result<usize> {
    earlier::Layout::read(db).map_or(Ok(129), |layout| layout.object_at(v))
}

pub(super) fn bounds_record(v: Data<'_>, x: f64, y: f64) -> Result<[f64; 4]> {
    let [l, r, b, t] = [v.number(48)?, v.number(56)?, v.number(64)?, v.number(72)?];
    require((v.number(114)? - x).hypot(v.number(122)? - y) < 0.0001 && l < r && b < t, "component footprint")?;
    Ok([l, r, b, t])
}
fn anchor_id(part: Data<'_>, w: f64) -> Result<(Id, Id, bool)> {
    require(part.id(0)? != rof::EARLIER_PART, "unknown earlier part revision")?;
    Ok((part.id(51)?, part.id(67)?, w.abs() < 1e-8))
}
fn anchors(db: &Records) -> Anchors {
    let mut anchors = Anchors::new();
    for &id in db.ids("object") {
        let v = db.get(id);
        let sample = || -> Result<_> {
            let part = db.one(v, "part")?;
            let at = placement_at(db, v)?;
            let [x, y, a, w, d] = [v.number(at)?, v.number(at + 8)?, v.number(at + 16)?, v.number(at + 32)?, v.number(at + 40)?];
            let [l, r, b, t] = bounds_record(db.one(v, "bounds")?, x, y)?;
            let (dx, dy) = ((l + r) * 0.5 - x, (b + t) * 0.5 - y);
            let half =
                |x: f64| -> Option<i8> { (x.is_finite() && x.abs() < 1.001 && (x - x.round()).abs() < 1e-6).then_some(x.round() as i8) };
            let sign = if v.byte(at - 5)? == 0 { 1. } else { -1. };
            let u = half(2. * sign * (dx * a.cos() + dy * a.sin()) / if w.abs() < 1e-8 { d } else { w });
            let v = half(2. * (dy * a.cos() - dx * a.sin()) / d);
            Ok((anchor_id(part, w)?, u.zip(v).map(|(x, y)| [x, y])))
        };
        if let Ok((key, value)) = sample() {
            let prior = anchors.entry(key).or_insert(value);
            if *prior != value {
                *prior = None;
            }
        }
    }
    anchors
}

// For supported reconstructions the insertion can be fixed by the input
// geometry itself. Never override a footprint or conflicting observations
// of the same revision with an inferred anchor.
fn input_anchor(p: &Params, width: f64, depth: f64) -> Option<[i8; 2]> {
    let [a, b] = ["a", "b"].map(|k| p.get(k));
    let close = |x: f64, y: f64| (x - y).abs() < 0.001;
    if !(a > 1. && b > 1. && close(1000. * width, a) && close(1000. * depth, b)) {
        return None;
    }
    if dining::Set::read(p).is_some() {
        return Some([0, 0]);
    }
    if p.get("ifc_subtype") != 33. {
        return None;
    }
    let [x, y] = ["conposx_1", "conposy_1"].map(|k| p.get(k));
    let inside = x > 0. && x < a && y > 0. && y < b;
    match p.get("ifc_predefinedtype") {
        // A tray with the slope point halfway across each dimension.
        4. if inside && p.get("dep") > 0. && !p.has("icabintype") && close(2. * p.get("xsl"), a) && close(2. * p.get("ysl"), b) => {
            Some([1, 1])
        }
        // A freestanding tub with its drain on the longitudinal centreline.
        1. if inside
            && p.get("gs_bathtub_form_m") > 0.
            && p.get("leg_height") > 0.
            && close(p.get("footing_height"), p.get("zzyzx"))
            && close(2. * y, b) =>
        {
            Some([1, 1])
        }
        // A cabinet with two symmetric supplies and a centred rear drain.
        9. if p.has("gs_cabinet_mat")
            && p.get("toe_h") > 0.
            && x > 0.
            && x < a
            && close(x + p.get("conposx_2"), a)
            && close(2. * p.get("conposx_3"), a)
            && ["conposy_1", "conposy_2", "conposy_3"].iter().all(|k| close(p.get(k), b)) =>
        {
            Some([1, 1])
        }
        // A wall-hung basin has its rear at y=0, centred on the two
        // connections. The drain lies in front of that line at negative y.
        9. if p.has("gs_basin_mat")
            && close(2. * p.get("a2"), a)
            && x < 0.
            && x > -a / 2.
            && close(x + p.get("conposx_2"), 0.)
            && p.has("conposy_1")
            && p.has("conposy_2")
            && close(y, 0.)
            && close(p.get("conposy_2"), 0.)
            && (-b..0.).contains(&p.get("conposy_3")) =>
        {
            Some([0, -1])
        }
        _ => None,
    }
}

#[test]
fn reconstructed_fixtures_need_consistent_local_connections_for_their_anchor() {
    let basin = |left| {
        Params::from_numbers([
            ("a", 740.),
            ("b", 410.),
            ("a2", 370.),
            ("gs_basin_mat", 3.),
            ("ifc_subtype", 33.),
            ("ifc_predefinedtype", 9.),
            ("conposx_1", left),
            ("conposx_2", 75.),
            ("conposy_1", 0.),
            ("conposy_2", 0.),
            ("conposy_3", -180.),
        ])
    };
    assert_eq!(input_anchor(&basin(-75.), 0.74, 0.41), Some([0, -1]));
    assert!(input_anchor(&basin(-73.), 0.74, 0.41).is_none());
    assert!(input_anchor(&basin(-75.), 0.74, 0.42).is_none());
    let tray = Params::from_numbers([
        ("a", 1250.),
        ("b", 950.),
        ("dep", 60.),
        ("ifc_subtype", 33.),
        ("ifc_predefinedtype", 4.),
        ("xsl", 625.),
        ("ysl", 475.),
        ("conposx_1", 260.),
        ("conposy_1", 160.),
    ]);
    assert_eq!(input_anchor(&tray, 1.25, 0.95), Some([1, 1]));
    assert!(input_anchor(&tray, 0.95, 1.25).is_none());
}

// The surface a placement has all over, in place of its parts' own.
pub(super) fn coat(v: Data<'_>) -> Option<usize> {
    v.int(212).and_then(|len| v.int(219 + 2 * len)).ok().filter(|_| v.byte(196) == Ok(0))
}

/// What a part's plan is drawn with.
#[derive(Clone, Copy, Default)]
pub(super) struct Drawn {
    /// Marks of its own, rather than what is seen of its body.
    pub(super) symbolic: bool,
    /// Some of them in pens the part chooses, and the grounds of its fills among those.
    pub(super) pens: bool,
    grounds: bool,
}

impl Drawn {
    pub(super) fn of(definition: &Value) -> Self {
        let marks = || definition["symbols"].as_array().into_iter().flatten();
        let inked = |mark: &Value| !mark["pen"].is_null();
        Self {
            symbolic: marks().next().is_some(),
            pens: marks().any(inked),
            grounds: marks().any(|mark| mark["mask"] == true && inked(mark) || !mark["fill"]["ground"].is_null()),
        }
    }
}

/// The pen a placement has for the whole of its symbol.
pub(super) fn instance_pen(v: Data<'_>) -> Option<u8> {
    let name = v.int(212).ok()?;
    v.short(223 + name * 2).ok().and_then(|n| u8::try_from(n).ok()).filter(|n| *n > 0)
}

impl Project<'_> {
    /// The objects that stand on their own, not as a piece of a stair or of another element, each with its part.
    pub(super) fn placed_parts(&mut self) -> Result<Vec<(Id, Id)>> {
        let db = self.db;
        let mut owners = HashMap::<Id, usize>::new();
        for kind in ["window", "door", "object"] {
            for &id in db.ids(kind) {
                self.progress.check()?;
                for part in db.many(db.get(id), "part") {
                    *owners.entry(part).or_default() += 1;
                }
            }
        }
        let mut placed = Vec::new();
        for &id in db.ids("object") {
            self.progress.check()?;
            let v = db.get(id);
            if db.many(v, "database").is_empty() {
                continue;
            }
            let parts = db.many(v, "part");
            let [part] = parts.as_slice() else { continue };
            if owners[part] != 1 || ["master", "stair"].iter().any(|k| !db.many(v, k).is_empty()) {
                continue;
            }
            if ["tread", "riser", "stair-member", "stair-plate"]
                .iter()
                .any(|k| db.many(v, k).iter().any(|&parent| !db.many(db.get(parent), "stair").is_empty()))
            {
                continue;
            }
            placed.push((id, *part));
        }
        Ok(placed)
    }

    // The part as its library has it, where the translation covers the same ground as the placement does in the project.
    fn library_object(&mut self, id: Id, record: Data<'_>, v: Data<'_>, p: &Params) -> Option<Drawn> {
        let level = self.databases.get(&self.db.link(record, "database").ok()?)?;
        let at = |i| v.number(i).ok().filter(|x| x.is_finite());
        let [x, y, a, z, w, d] = [at(129)?, at(137)?, at(145)?, at(153)?, at(161)?, at(169)?];
        let bounds = match self.db.link(record, "bounds") {
            Ok(link) => Some(bounds_record(self.db.get(link), x, y).ok()?.map(|x| x * 1000.)),
            Err(_) => None,
        };
        let mirrored = v.byte(124).ok()? != 0;
        // The project reflects a part about its own y axis.
        let angle = (a.to_degrees() + if mirrored { 180. } else { 0. }).rem_euclid(360.);
        let size = [w * 1000., d * 1000., p.get("zzyzx")];
        let stand = library_objects::Stand { at: [x * 1000., y * 1000.], angle, mirrored, size, bounds };
        let attributes = library_objects::Attributes { surfaces: &self.surfaces, lines: &self.line_types, fills: &self.fill_names };
        let taken = self.library.take(id, &stand, coat(v), &attributes)?;
        let item = json!({"at":stand.at.map(round),"level":native_guid(self.levels[level].source),"offset":round(z * 1000.),
            "angle":(angle*1e7).round()/1e7,"mirrored":mirrored});
        let definition = self.library.definition(taken.definition);
        let drawn = Drawn::of(definition);
        let part = library::main_guid(self.db.get(self.db.link(v, "part").ok()?));
        self.objects.place(part, (taken.definition, definition), taken.values, ("component", id, item));
        Some(drawn)
    }

    // What the placement says of its outline and its fill in a plan.
    fn plan_symbol(&mut self, id: Id, fields: Option<Data<'_>>, p: &Params, drawn: Drawn) {
        let contour = p.get("gs_cont_pen") as usize;
        // Whether the part draws in the pens of its own rather than all in one.
        let own = fields.is_some_and(|v| v.byte(197) == Ok(1));
        if own && (1..=255).contains(&contour) {
            self.objects.pens.insert(id, contour);
        }
        let background = p.get("gs_back_pen") as usize;
        let filled = !drawn.grounds && p.get("gs_fill_type") == 65. && (1..=255).contains(&background);
        let fill_pen = filled.then_some(background as u8);
        let pen = if own || !drawn.pens { None } else { fields.and_then(instance_pen) };
        use openarchistudio_core::project_layers::{PlanSymbol, Representation, Stories};
        let display = if drawn.symbolic { Representation::Symbolic } else { Representation::ProjectedOverhead };
        let symbol = PlanSymbol { stories: Stories::Home, display, fill_pen, pen, ..Default::default() };
        self.session.model_mut().project_layers.symbols.insert(native_guid(id), symbol);
    }

    pub(super) fn objects(&mut self, placed: Vec<(Id, Id)>) -> Result<()> {
        let db = self.db;
        let known = std::cell::OnceCell::new();
        for &id in db.ids("object") {
            if db.many(db.get(id), "part").len() != 1 && !db.many(db.get(id), "database").is_empty() {
                self.report.skip("object", id, "ambiguous part");
            }
        }
        let mut grids: HashSet<_> = self
            .session
            .model
            .elements
            .iter()
            .filter_map(|(_, e)| match e {
                openarchistudio_core::model::Element::Grid(g) => Some(g.name.clone()),
                _ => None,
            })
            .collect();
        for (id, part) in placed {
            self.progress.check()?;
            self.place_object(id, part, &known, &mut grids);
            self.progress.step(1);
        }
        Ok(())
    }

    fn place_object(&mut self, id: Id, part: Id, known: &std::cell::OnceCell<Anchors>, grids: &mut HashSet<String>) {
        let db = self.db;
        let v = db.get(id);
        let p = match Params::placed(db, id, part, "object") {
            Ok(p) => p,
            Err(e) => {
                self.report.skip("object", id, &e);
                return;
            }
        };
        if grid::is_grid(&p) {
            if db.get(part).id(0) == Ok(rof::EARLIER_PART) {
                self.report.skip("grid", id, "unsupported earlier grid style");
            } else if let Err(why) = self.place_grid(id, part, grids) {
                self.report.skip("grid", id, &why);
            }
            return;
        }
        let fields = earlier::Layout::read(db).map_or(Some(v), |layout| layout.object_fields(v));
        if let Some(fields) = fields
            && let Some(drawn) = self.library_object(id, v, fields, &p)
        {
            self.report.partial(id, "translated library object");
            self.plan_symbol(id, Some(fields), &p, drawn);
            return;
        }
        let cylinder = p.has("radius_1")
            && p.has("length")
            && p.has("dist_x")
            && (p.get("radius_1") * 2. - p.get("b")).abs() < 0.001
            && p.get("length") > 0.;
        let horizontal = cylinder && p.get("dist_x") > 0.001 && p.get("zzyzx") == 0.;
        let placement = || -> Result<_> {
            let level = self.databases.get(&db.link(v, "database")?).ok_or("not a model storey")?;
            let at = placement_at(db, v)?;
            let [x, y, a, z, w, mut d] =
                [v.number(at)?, v.number(at + 8)?, v.number(at + 16)?, v.number(at + 24)?, v.number(at + 32)?, v.number(at + 40)?];
            let [l, r, b, t] = if db.many(v, "bounds").is_empty() {
                let previous = anchor_id(db.get(part), w).ok().and_then(|key| known.get_or_init(|| anchors(db)).get(&key));
                let [u, j] = match previous {
                    Some(anchor) => *anchor,
                    None => input_anchor(&p, w, d),
                }
                .ok_or("no verified insertion anchor")?;
                let width = if w.abs() < 1e-8 { d } else { w };
                let dx = f64::from(u) * width * if v.byte(at - 5)? == 0 { 0.5 } else { -0.5 };
                let dy = f64::from(j) * d * 0.5;
                let (s, c) = a.sin_cos();
                let (cx, cy) = (x + dx * c - dy * s, y + dx * s + dy * c);
                let (hw, hd) = ((width * c.abs() + d * s.abs()) * 0.5, (width * s.abs() + d * c.abs()) * 0.5);
                [cx - hw, cx + hw, cy - hd, cy + hd]
            } else {
                bounds_record(db.one(v, "bounds")?, x, y)?
            };
            let (w, h) = if cylinder && horizontal {
                (w, p.get("b"))
            } else if cylinder && w.abs() < 1e-8 {
                (d, p.get("length"))
            } else {
                (w, p.first(&["fullheight", "zzyzx"], 0.))
            };
            require(w > 0.001 && w < 100. && d > 0.001 && d < 100. && h > 1. && h < 1e5, "component size")?;
            let mirrored = v.byte(at - 5)? != 0;
            let angle = (a.to_degrees() + if mirrored { 180. } else { 0. }).rem_euclid(360.);
            let lo = p.get("ac_bottomlevel");
            let mut offset = z * 1000. + if (p.get("ac_toplevel") - lo - h).abs() < 0.1 { lo } else { 0. };
            if horizontal {
                offset -= h * 0.5;
            }
            let mut centre = [500. * (l + r), 500. * (b + t)];
            if p.get("ifc_subtype") == 33. {
                match p.get("ifc_predefinedtype") as u32 {
                    10 => {
                        if p.get("icornercisterntype") > 0. {
                            d = d.max(t - b - 0.02);
                        }
                        centre = [1000. * (x + a.sin() * d / 2.), 1000. * (y - a.cos() * d / 2.)];
                    }
                    8 => offset += (p.get("h_stand") - p.first(&["frontheightfrombottom"], h * 0.22)).max(0.),
                    5 if p.get("hcountertop") > 0. => offset = z * 1000. + p.get("hcountertop") - h,
                    _ => {}
                }
            }
            let item = json!({"at":centre.map(round),"level":native_guid(self.levels[level].source),"offset":round(offset),"angle":(angle*1e7).round()/1e7,"mirrored":mirrored});
            let span = if angle == 0. && !mirrored { (y - b) * 1000. } else { 0. };
            Ok((item, round(w * 1000.), round(d * 1000.), h, span))
        };
        let (item, w, d, h, span) = match placement() {
            Ok(value) => value,
            Err(why) => {
                self.report.skip("object", id, &why);
                // Retain a size type without inventing a position.
                let [w, d, h] = ["a", "b", "zzyzx"].map(|k| p.get(k));
                if [w, d, h].iter().all(|&x| x > 0. && x <= 1e6) {
                    let mut shape = Shape {
                        source: library::main_guid(db.get(part)),
                        dims: json!({"Width":w,"Depth":d,"Height":h}),
                        ..Shape::default()
                    };
                    shape.block(["-Width / 2", "Width / 2"], ["0", "Height"], ["-Depth / 2", "Depth / 2"], "");
                    self.objects.register("generic", "Габарит", shape, None);
                }
                return;
            }
        };
        let shape = Shape { source: library::main_guid(db.get(part)), dims: json!({"Width":w,"Depth":d,"Height":h}), ..Shape::default() };
        let mut obj = Object { p: &p, shape, w, d, h, surfaces: &self.surfaces };
        let mat = fields.and_then(coat).unwrap_or(p.get("gs_prim_mat") as usize);
        let (category, name) = if cylinder && (horizontal || p.get("dist_x") < 0.001) {
            obj.cylinder(horizontal, mat);
            ("generic", if horizontal { "Цилиндр горизонтальный" } else { "Цилиндр" })
        } else if p.has("drawrubik") && p.get("drawrubik") == 0. && p.get("gs_rotation") == 0. {
            let finish = obj.surface(mat);
            obj.block([0., 1., 0., 1.], 0, 1, finish);
            ("generic", "Блок")
        } else if obj.grille() {
            ("generic", "Решётка")
        } else {
            obj.assemble(span)
        };
        if name == "Габарит" {
            self.objects.proxies += 1;
        }
        self.report.partial(id, if name == "Габарит" { "bounding box" } else { "reconstructed object" });
        let shape = obj.shape;
        self.plan_symbol(id, fields, &p, Drawn { symbolic: !shape.symbols.is_empty(), ..Default::default() });
        self.objects.register(category, name, shape, Some((id, item)));
    }
}

struct Object<'a> {
    p: &'a Params,
    shape: Shape,
    w: f64,
    d: f64,
    h: f64,
    surfaces: &'a HashMap<usize, String>,
}

// Relative coordinates in the object, centred in plan and based at zero in Z.
fn coord(axis: &str, x: impl Into<Value>) -> String {
    let value = x.into();
    if let Some(expr) = value.as_str() {
        return expr.into();
    }
    let t = value.as_f64().unwrap_or_default() - if axis == "Height" { 0. } else { 0.5 };
    if t.abs() < 1e-8 {
        return "0".into();
    }
    format!("{}{axis} * {}", if t < 0. { "-" } else { "" }, (t.abs() * 1e7).round() / 1e7)
}
fn ellipse(x: f64, y: f64, rx: f64, ry: f64) -> Vec<[f64; 2]> {
    (0..24)
        .map(|i| {
            let a = i as f64 * TAU / 24.;
            [x + rx * a.cos(), y + ry * a.sin()]
        })
        .collect()
}
impl Object<'_> {
    fn surface(&mut self, mat: usize) -> &'static str {
        if let Some(name) = self.surfaces.get(&mat) {
            self.shape.dims["Finish"] = json!(name);
            "Finish"
        } else {
            ""
        }
    }

    fn cylinder(&mut self, horizontal: bool, mat: usize) {
        let finish = self.surface(mat);
        let segments = (self.p.get("gs_resol") as usize).clamp(12, openarchistudio_core::object::sketch::MAX_CIRCLE_SEGMENTS);
        let mut form = if horizontal {
            json!({"plane":"yz","circle":{"centre":[0,"Diameter / 2"],"radius":"Diameter / 2"},
                "from":"-Length / 2","to":"Length / 2"})
        } else {
            json!({"circle":{"centre":[0,0],"radius":"Diameter / 2"},"from":0,"to":"Length"})
        };
        form["circle_segments"] = json!("Segments");
        if !finish.is_empty() {
            form["material"] = json!(finish);
        }
        self.shape.dims = json!({"Diameter":self.d,"Length":self.p.get("length"),"Finish":self.shape.dims["Finish"],"Segments":segments});
        if finish.is_empty()
            && let Some(dims) = self.shape.dims.as_object_mut()
        {
            dims.remove("Finish");
        }
        self.shape.forms.push(form);
    }

    fn grille(&mut self) -> bool {
        let p = self.p;
        let (a, b) = (p.get("inumframesa") as usize, p.get("inumframesb") as usize);
        let bar = p.get("thickframe");
        let vertical = p.get("istyle") == 2.;
        let span = if vertical { self.h } else { self.d };
        let counts = 2..=object_definitions::MAX_BARS;
        if !counts.contains(&a) || !counts.contains(&b) || bar <= 1. || bar * a as f64 >= self.w || bar * b as f64 >= span {
            return false;
        }
        self.shape.dims["BarWidth"] = json!(bar);
        self.shape.dims["BarsAcross"] = json!(a);
        self.shape.dims["BarsAlong"] = json!(b);
        let mat = self.finish("Finish", &["gs_frame_mat"]);
        // One closed extrusion for solid operations. Measure the internal
        // bar ends separately, after cutting them with the same operators.
        self.shape.dims["Measure Bar Ends"] = json!(true);
        let (plane, v0, v1, from, to) =
            if vertical { ("xz", "0", "Height", "-Depth / 2", "Depth / 2") } else { ("xy", "-Depth / 2", "Depth / 2", "0", "Height") };
        self.shape.forms.push(json!({
            "plane":plane, "material":mat, "from":from, "to":to,
            "profile":[["-Width / 2",v0],["Width / 2",v0],["Width / 2",v1],["-Width / 2",v1]],
            "lattice":["BarsAcross","BarsAlong","BarWidth"]
        }));
        true
    }
    fn finish(&mut self, name: &'static str, keys: &[&str]) -> &'static str {
        for &k in keys {
            if self.p.has(k)
                && let Some(mat) = self.surfaces.get(&(self.p.get(k) as usize))
            {
                self.shape.dims[name] = json!(mat);
                return name;
            }
        }
        ""
    }
    fn block(&mut self, [x, u, y, v]: [f64; 4], z: impl Into<Value>, top: impl Into<Value>, mat: &str) {
        self.shape.block(
            [&coord("Width", x), &coord("Width", u)],
            [&coord("Height", z), &coord("Height", top)],
            [&coord("Depth", y), &coord("Depth", v)],
            mat,
        );
    }
    fn oval(&mut self, [x, y, rx, ry]: [f64; 4], z: impl Into<Value>, top: impl Into<Value>, mat: &str, vertical: bool) {
        let (plane, b, c) = if vertical { ("xz", "Height", "Depth") } else { ("xy", "Depth", "Height") };
        let profile: Vec<_> = ellipse(x, y, rx, ry).into_iter().map(|[a, t]| [coord("Width", a), coord(b, t)]).collect();
        let mut form = json!({"plane":plane,"profile":profile,"from":coord(c,z),"to":coord(c,top)});
        if !mat.is_empty() {
            form["material"] = json!(mat);
        }
        self.shape.forms.push(form);
    }
    fn rim(&mut self, pts: &[[f64; 2]], base: f64, mat: &str) {
        let mut add = |points: &[[f64; 2]], lo: f64, hi: f64| {
            let profile: Vec<_> = points.iter().map(|&[x, y]| [coord("Width", x), coord("Depth", y)]).collect();
            let mut form = json!({"profile":profile,"from":coord("Height",lo),"to":coord("Height",hi)});
            if !mat.is_empty() {
                form["material"] = json!(mat);
            }
            self.shape.forms.push(form);
        };
        add(pts, base - 0.09, base);
        let inside = |p: [f64; 2]| p.map(|x| 0.5 + (x - 0.5) * 0.8);
        for (&a, &b) in pts.iter().zip(pts.iter().cycle().skip(1)) {
            add(&[a, b, inside(b), inside(a)], base, 1.);
        }
    }
    fn legs(&mut self, top: impl Into<Value>, mat: &str, size: f64, inset: f64) {
        let z = top.into();
        let ends = [inset, 1. - size - inset];
        for x in ends {
            for y in ends {
                self.block([x, x + size, y, y + size], 0, z.clone(), mat);
            }
        }
    }
    // A return stair supplied as a library object has its own local axes,
    // height and materials. Keep it editable as a single object. The first
    // flight climbs along X, with a landing at its far end and an open well.
    fn return_stair(&mut self) -> bool {
        let p = self.p;
        let n = p.get("nrisers1strun") as usize;
        let m = p.get("nrisers2ndrun") as usize;
        if !(2..=64).contains(&n) || n != m || p.get("nrisers") != (n + m) as f64 {
            return false;
        }
        let run = p.get("treaddepth") * n as f64 / self.w;
        let flight = p.get("flightwidth") / self.d;
        let rise = 1. / (n + m) as f64;
        let slab = p.get("stairslabthk") / self.h;
        if !(0.1..0.99).contains(&run)
            || !(0.05..=0.5).contains(&flight)
            || !(rise..0.4).contains(&slab)
            || (p.get("treadheight") - rise * self.h).abs() > 1.
        {
            return false;
        }
        if return_stair::build(self, n) {
            return true;
        }
        let base = self.finish("StructureFinish", &["matbase"]);
        let tread = self.finish("TreadFinish", &["mattread", "matbase"]);
        let metal = self.finish("RailFinish", &["mathandrail", "matpost"]);
        let thickness = (p.get("treadthickness") / self.h).clamp(0.001 * rise, 0.9 * rise);
        let going = run / n as f64;
        let nose = (p.get("nosing") / self.w).min(going * 0.4);
        self.block([run, 1., 0., 1.], 0.5 - slab, 0.5 - thickness, base);
        self.block([run, 1., 0., 1.], 0.5 - thickness, 0.5, tread);
        let tube = p.get("rightrailpostsize").clamp(10., self.d.min(self.w).max(100.) / 10.);
        let (dx, dy, dz) = (tube / self.w, tube / self.d, tube / self.h);
        let mut outside = None;
        for returning in [false, true] {
            let (y, z) = if returning { (1. - flight, 0.5) } else { (0., 0.) };
            let x = |t: f64| if returning { run - t } else { t };
            let mut profile = Vec::with_capacity(n * 2 + 3);
            for j in 0..n {
                let a = going * j as f64;
                let b = going * (j + 1) as f64;
                let top = z + rise * (j + 1) as f64;
                profile.extend([[x(a), top - thickness], [x(b), top - thickness]]);
                let (l, r) = if returning { (x(b), x(a - nose)) } else { (x(a - nose), x(b)) };
                self.block([l, r, y, y + flight], top - thickness, top, tread);
            }
            profile.extend([[x(run), z + 0.5 - slab], [x(2. * run * slab), z]]);
            profile.push([x(0.), z]);
            self.side_profile(&profile, [y, y + flight], base);
            for inner in [false, true] {
                let side = if inner { "left" } else { "right" };
                if p.get(&format!("b{side}rail")) == 0. {
                    continue;
                }
                let h = (if p.get("bsamerails") != 0. { p.get("rightrailheight") } else { p.get(&format!("{side}railheight")) }) / self.h;
                if h <= dz || dy >= flight || dx >= going {
                    continue;
                }
                let yy = if returning ^ inner { y + flight - dy } else { y };
                let section = [yy, yy + dy];
                let rail = z + h + rise;
                let end = rail + 0.5;
                self.side_profile(&[[x(0.), rail - dz], [x(run), end - dz], [x(run), end], [x(0.), rail]], section, metal);
                for i in (0..n).step_by(2) {
                    let s = (i as f64 + 0.5) * going;
                    let a = x(s);
                    self.block([a - dx * 0.5, a + dx * 0.5, yy, yy + dy], z + (i + 1) as f64 * rise, rail + s / (run * 2.), metal);
                }
                if !inner {
                    outside = Some(0.5 + h + rise);
                }
            }
        }
        if let Some(top) = outside {
            for y in [0., 1. - dy] {
                self.block([run, 1., y, y + dy], top - dz, top, metal);
            }
            self.block([1. - dx, 1., dy, 1. - dy], top - dz, top, metal);
            for i in 0..=6 {
                let y = (1. - dy) * f64::from(i) / 6.;
                self.block([1. - dx, 1., y, y + dy], 0.5, top - dz, metal);
            }
        }
        true
    }
    fn side_profile(&mut self, pts: &[[f64; 2]], [a, b]: [f64; 2], mat: &str) {
        let profile: Vec<_> = pts.iter().map(|&[x, z]| [coord("Width", x), coord("Height", z)]).collect();
        let mut form = json!({"plane":"xz","profile":profile,"from":coord("Depth",a),"to":coord("Depth",b)});
        if !mat.is_empty() {
            form["material"] = json!(mat);
        }
        self.shape.forms.push(form);
    }
    fn assemble(&mut self, span: f64) -> (&'static str, &'static str) {
        let p = self.p;
        if p.has("nrisers2ndrun") && self.return_stair() {
            return ("generic", "Лестница с площадкой");
        }
        let code = p.get("ifc_predefinedtype") as u32;
        if p.get("ifc_subtype") == 33. && matches!(code, 1 | 2 | 4 | 5 | 8 | 9 | 10) {
            return ("plumbing", self.plumbing(code, span));
        }
        if p.has("machineheight") || p.has("cooktoptype_m") {
            return ("generic", self.appliance());
        }
        if p.get("gs_bed_height") > 0. {
            return ("furniture", self.bed());
        }
        if let Some(set) = dining::Set::read(p) {
            set.build(self);
            return ("furniture", "Обеденная группа");
        }
        if p.get("gs_seat_height") > 0. && p.has("gs_seat_mat") {
            return ("furniture", self.seat());
        }
        if p.has("gs_top_mat") && p.has("gs_leg_mat") {
            return ("furniture", self.table());
        }
        if ["drawer_num", "icupboarddoors", "inumshelves", "cabinetheight", "freezer_w", "bfreezer"].iter().any(|k| p.has(k)) {
            let fridge = p.has("freezer_w") || p.has("bfreezer");
            return (if fridge { "generic" } else { "casework" }, self.storage(fridge));
        }
        self.block([0., 1., 0., 1.], 0, 1, "");
        ("generic", "Габарит")
    }
    fn table(&mut self) -> &'static str {
        let p = self.p;
        let top = self.finish("TopFinish", &["gs_top_mat"]);
        let leg = self.finish("SupportFinish", &["gs_leg_mat"]);
        let thick = p.first(&["thicktabletop", "gs_table_thickness"], self.h * 0.06);
        self.shape.dims["TopThickness"] = json!(thick.min(self.h * 0.4));
        let z = "Height - TopThickness";
        if (p.get("itypetableend") > 0. || p.get("temp_aa") > 0.) && (self.w - self.d).abs() < 1. {
            self.oval([0.5, 0.5, 0.5, 0.5], z, 1, top, false);
            self.legs(z, leg, 0.05, 0.16);
            return "Круглый стол";
        }
        self.block([0., 1., 0., 1.], z, 1, top);
        let leg_x = p.first(&["legwidth", "gs_leg_width"], (self.w.min(self.d) * 0.14).min(42.));
        let leg_y = p.first(&["legthickness"], leg_x);
        self.shape.dims["LegWidth"] = json!(leg_x);
        self.shape.dims["LegDepth"] = json!(leg_y);
        // Zero is a specified overhang. The outer faces of the supports
        // then coincide with the edge of the top even after resizing.
        let overhang = if p.has("widthoverhang") { p.get("widthoverhang") } else { self.w.min(self.d) * 0.07 };
        self.shape.dims["Overhang"] = json!(overhang);
        for x in ["-Width / 2 + Overhang", "Width / 2 - Overhang - LegWidth"] {
            for y in ["-Depth / 2 + Overhang", "Depth / 2 - Overhang - LegDepth"] {
                self.shape.block([x, &format!("{x} + LegWidth")], ["0", z], [y, &format!("{y} + LegDepth")], leg);
            }
        }
        "Стол"
    }
    // Chair symbols are plan geometry. Their unit profiles are converted
    // to the same Width and Depth expressions as the solids, then rotated
    // and mirrored by the component placement.
    fn seat_symbol(&mut self, kind: u8) {
        let mut path = vec![[0.5, 0.]];
        let mut curve = |c: [f64; 2], d: [f64; 2], end: [f64; 2], steps: usize| {
            let from = path.last().copied().unwrap_or([0.5, 0.]);
            for i in 1..=steps {
                let t = i as f64 / steps as f64;
                let u = 1. - t;
                path.push([0, 1].map(|k| u * u * u * from[k] + 3. * u * t * (u * c[k] + t * d[k]) + t * t * t * end[k]));
            }
        };
        match kind {
            8 => {
                // A wrap-around shell with two breaks at the backrest.
                curve([0.75, 0.], [1., 0.03], [1., 0.33], 8);
                curve([1., 0.48], [0.91, 0.63], [0.78, 0.74], 6);
                curve([0.94, 0.68], [0.97, 0.75], [0.87, 0.87], 6);
                curve([0.78, 0.97], [0.63, 1.], [0.5, 1.], 5);
            }
            4 => {
                curve([0.73, 0.], [0.86, 0.], [0.93, 0.045], 4);
                curve([1., 0.085], [1., 0.12], [1., 0.3], 3);
                curve([1., 0.58], [1., 0.78], [0.94, 0.89], 5);
                curve([0.88, 1.], [0.7, 1.], [0.5, 1.], 5);
            }
            _ => return,
        }
        let count = path.len();
        for i in (1..count - 1).rev() {
            let [x, y] = path[i];
            path.push([1. - x, y]);
        }
        let mut ring: Vec<_> = path.iter().map(|&[x, y]| [coord("Width", x), coord("Depth", y)]).collect();
        if self.p.get("gs_fill_type") == 65. && self.p.get("gs_back_pen") != 0. {
            self.shape.symbols.push(json!({"fill":{"rings":[ring]}, "color":[255,255,255],"visibility":{}}));
        }
        ring.push(ring[0].clone());
        self.shape.symbols.push(json!({"line":ring,"visibility":{}}));
        if kind == 4 {
            let line: Vec<_> = (0..=12)
                .map(|i| {
                    let a = i as f64 / 6. - 1.;
                    [coord("Width", 0.5 + a * 0.473), coord("Depth", 0.84 - 0.045 * a * a)]
                })
                .collect();
            self.shape.symbols.push(json!({"line":line,"visibility":{}}));
        }
    }
    fn seat(&mut self) -> &'static str {
        let p = self.p;
        let frame = self.finish("SupportFinish", &["gs_frame_mat", "legmat"]);
        let seat = self.finish("SeatFinish", &["gs_seat_mat"]);
        let back = self.finish("BackFinish", &["gs_back_mat", "gs_seat_mat"]);
        self.shape.dims["SeatHeight"] = json!((self.h * 0.87).min(p.get("gs_seat_height")));
        let n = p.get("seatnum_a").min(10.);
        if n > 0. {
            let corner = p.get("seatnum_b") > 0.;
            let y = if corner { 0.58 } else { 0. };
            self.block([0.03, 0.97, y, 0.96], 0.08, "SeatHeight * 0.74", frame);
            self.block([0.02, 0.98, 0.85, 1.], "SeatHeight * 0.74", 1, back);
            for i in 0..n as usize {
                let i = i as f64;
                self.block([0.07 + 0.86 * i / n, 0.066 + 0.86 * (i + 1.) / n, y, 0.85], "SeatHeight * 0.74", "SeatHeight", seat);
            }
            for x in [0., 0.93] {
                self.block([x, x + 0.07, y, 0.95], 0.08, 0.91, back);
            }
            if corner {
                self.block([0.71, 0.96, 0., y], 0.08, "SeatHeight", seat);
                self.block([0.94, 1., 0., y], 0.08, 1, back);
                for [x, y] in [[0.05, 0.63], [0.91, 0.63], [0.05, 0.87], [0.91, 0.87], [0.76, 0.035], [0.91, 0.035]] {
                    self.block([x, x + 0.03, y, y + 0.03], 0, 0.08, frame);
                }
                return "Угловой диван";
            }
            self.legs(0.08, frame, 0.025, 0.06);
            return "Диван";
        }
        if p.get("gs_chair_style_m") > 0. && p.get("gs_seat_thk") > 0. && self.w > 1000. {
            for [x, y, w, d] in [[0., 0.7, 0.7, 0.3], [0.7, 0., 0.3, 1.]] {
                self.block([x, x + w, y, y + d], "SeatHeight * 0.86", "SeatHeight", seat);
                for a in [x + 0.025, x + w - 0.07] {
                    for b in [y + 0.025, y + d - 0.07] {
                        self.block([a, a + 0.045, b, b + 0.045], 0, "SeatHeight * 0.86", frame);
                    }
                }
            }
            self.block([0., 0.96, 0.96, 1.], "SeatHeight", 1, back);
            self.block([0.96, 1., 0., 1.], "SeatHeight", 1, back);
            return "Угловая скамья";
        }
        self.seat_symbol(p.get("ichairsymboltype") as u8);
        if armchair::build(&mut self.shape, p, [self.w, self.d, self.h], [frame, seat, back]) {
            return "Кресло с мягкими подлокотниками";
        }
        if p.get("ichairmodelstyle") == 2.
            && p.get("idetlevel3d") == 1.
            && self.w > 84.
            && p.get("gs_seat_height") > 90.
            && self.h > p.get("gs_seat_height") + 45.
        {
            let segments = p.first(&["gs_resol"], 24.) as usize;
            self.shape.dims["SeatHeight"] = json!(p.get("gs_seat_height"));
            folding::build(&mut self.shape, segments, frame, seat, back);
            return "Складной стул";
        }
        let office = p.has("rollmat");
        let z = "SeatHeight * 0.85";
        if office {
            self.oval([0.5, 0.5, 0.055, 0.055], 0.055, z, frame, false);
            self.block([0.02, 0.98, 0.47, 0.53], 0.04, 0.08, frame);
            self.block([0.47, 0.53, 0.02, 0.98], 0.04, 0.08, frame);
            for [x, y] in [[0.05, 0.5], [0.95, 0.5], [0.5, 0.05], [0.5, 0.95]] {
                self.oval([x, y, 0.05, 0.05], 0, 0.045, frame, false);
            }
        } else {
            self.legs(z, frame, 0.075, 0.04);
        }
        self.block([0., 1., 0., 1.], z, "SeatHeight", seat);
        for x in [0.035, 0.9] {
            self.block([x, x + 0.065, 0.865, 0.965], "SeatHeight", 0.95, frame);
        }
        self.block([0.015, 0.985, 0.885, 1.], 0.65, 1, back);
        if p.get("gs_armrest") > 0. || p.has("cushthk") {
            for x in [0., 0.91] {
                self.block([x, x + 0.09, 0.12, 0.92], "SeatHeight", 0.72, frame);
            }
        }
        if office { "Кресло на опоре" } else { "Сиденье со спинкой" }
    }
    fn bed(&mut self) -> &'static str {
        let frame = self.finish("FrameFinish", &["frmat", "gs_frame_mat"]);
        let m = self.finish("MattressFinish", &["mmat", "gs_matrace_mat"]);
        let pillow = self.finish("PillowFinish", &["pillow_mat", "mmat"]);
        let bunk = self.h > self.p.get("gs_bed_height") * 3.;
        self.legs(if bunk { 1. } else { 0.35 }, frame, 0.05, 0.02);
        let layers: &[f64] = if bunk { &[0.22, 0.84] } else { &[0.61] };
        for &z in layers {
            self.block([0., 1., 0., 1.], z - 0.17, z - 0.11, frame);
            self.block([0.025, 0.975, 0.02, 0.945], z - 0.11, z, m);
            let pillows: &[f64] = if self.w >= 1400. { &[0.27, 0.73] } else { &[0.5] };
            for &x in pillows {
                self.block([x - 0.2, x + 0.2, 0.74, 0.92], z, z + 0.07, pillow);
            }
        }
        self.block([0., 1., 0.95, 1.], 0.3, 1, frame);
        if bunk {
            for x in [0.06, 0.9] {
                self.block([x, x + 0.045, 0., 0.05], 0, 1.1, frame);
            }
            for z in [0.14, 0.32, 0.5, 0.68, 0.86, 1.04] {
                self.block([0.1, 0.9, 0., 0.04], z, z + 0.034, frame);
            }
            return "Двухъярусная кровать";
        }
        "Кровать"
    }
    fn storage(&mut self, fridge: bool) -> &'static str {
        let p = self.p;
        let case = self.finish("CaseFinish", &["gs_cabinet_mat", "spmat", "matcabinet", "gs_frame_mat"]);
        let front = self.finish("FrontFinish", &["gs_front_mat", "gs_door_mat", "gs_upper_mat", "gs_cabinet_mat", "matcabinet"]);
        let handle = self.finish("HandleFinish", &["gs_knob_mat", "handle_mat", "vpmat"]);
        if p.get("inumshelves") > 0. {
            let shelf = self.finish("ShelfFinish", &["shmat", "spmat"]);
            self.block([0., 1., 0.97, 1.], 0, 1, case);
            for x in [0., 0.97] {
                self.block([x, x + 0.03, 0., 0.97], 0, 1, case);
            }
            let n = (p.get("inumshelves") + 1.).min(18.);
            for j in 0..=n as usize {
                let z = 0.98 * j as f64 / n;
                self.block([0.03, 0.97, 0., 0.97], z, z + 0.02, shelf);
            }
            if p.get("inumvertpanels") > 0. {
                self.block([0.49, 0.51, 0., 0.97], 0.02, 0.98, case);
            }
            return "Стеллаж";
        }
        self.block([0., 1., 0.09, 1.], 0, 1, case);
        if fridge {
            if p.has("freezer_w") {
                for x in [0., 0.5] {
                    self.block([x + 0.005, x + 0.495, 0.045, 0.09], 0.04, 0.99, front);
                }
                for x in [0.44, 0.53] {
                    self.block([x, x + 0.025, -0.09, 0.045], 0.26, 0.7, handle);
                }
                return "Двухдверный холодильник";
            }
            for [a, b] in [[0.04, 0.71], [0.72, 0.995]] {
                self.block([0.005, 0.995, 0.045, 0.09], a, b, front);
                self.block([0.07, 0.1, 0., 0.045], a + 0.06, b - 0.05, handle);
            }
            return "Холодильник";
        }
        let n = p.first(&["drawer_num", "drawernum"], 1.).min(12.);
        let m = p.first(&["icupboarddoors"], 1.).min(6.);
        for i in 0..n as usize {
            for j in 0..m as usize {
                let (i, j) = (i as f64, j as f64);
                let x = (j + 0.5) / m;
                self.block([j / m + 0.005, (j + 1.) / m - 0.005, 0.04, 0.09], i / n + 0.005, (i + 1.) / n - 0.005, front);
                self.block([x - 0.09 / m, x + 0.09 / m, 0., 0.04], (i + 0.72) / n, (i + 0.8) / n, handle);
            }
        }
        "Корпусная мебель"
    }
    fn appliance(&mut self) -> &'static str {
        let wash = self.p.has("machineheight");
        let body = self.finish("CaseFinish", &["matappliance", "b_mat"]);
        let trim = self.finish("TrimFinish", &["matdoorframe", "p_mat"]);
        let glass = self.finish("GlassFinish", &["matglass", "g_mat"]);
        self.block([0., 1., 0.08, 1.], 0, if wash { 1. } else { 0.97 }, body);
        self.block([0.025, 0.975, 0.025, 0.08], 0.79, 0.94, trim);
        if wash {
            self.oval([0.5, 0.43, 0.365, 0.255], 0.035, 0.08, trim, true);
            self.oval([0.5, 0.43, 0.285, 0.205], 0, 0.035, glass, true);
            return "Стиральная машина";
        }
        self.block([0.045, 0.955, 0.02, 0.08], 0.09, 0.73, trim);
        self.block([0.1, 0.9, 0., 0.02], 0.18, 0.63, glass);
        self.block([0.12, 0.88, -0.08, 0.04], 0.65, 0.69, trim);
        for x in [0.25, 0.75] {
            for y in [0.28, 0.75] {
                self.oval([x, y, 0.16, 0.16], 0.97, 1, trim, false);
            }
        }
        "Плита"
    }
    fn plumbing(&mut self, code: u32, span: f64) -> &'static str {
        let p = self.p;
        let body = self.finish(
            "BodyFinish",
            &["gs_bowl_mat", "gs_basin_mat", "gs_tub_mat", "gs_tub_inside_mat", "gs_sink_mat", "mattray", "gs_cabinet_mat"],
        );
        let trim = self.finish("TrimFinish", &["gs_tap_mat", "gs_drain_mat", "gs_con_mat", "gs_knob_mat", "matframe"]);
        if matches!(code, 2 | 8 | 10) {
            let seat = self.finish("SeatFinish", &["matseatcover", "gs_bowl_mat"]);
            let rails = p.get("igrabbars") > 0.;
            self.oval([0.5, 0.65, 0.31, 0.34], if rails { 0.35 } else { 0. }, 0.51, body, false);
            self.oval([0.5, 0.51, 0.42, 0.46], 0.43, 0.69, body, false);
            self.oval([0.5, 0.5, 0.5, 0.5], 0.64, if code == 8 { 0.74 } else { 0.89 }, body, false);
            if code == 8 {
                self.block([0.09, 0.91, 0.85, 1.], 0.4, 1, body);
                self.oval([0.5, 0.4, 0.32, 0.28], 0.74, 0.755, trim, false);
                return "Писсуар";
            }
            self.oval([0.5, 0.39, 0.45, 0.38], 0.89, 0.95, seat, false);
            if p.get("blid") > 0. {
                self.oval([0.5, 0.39, 0.455, 0.385], 0.95, 1, seat, false);
            } else {
                self.oval([0.5, 0.39, 0.31, 0.28], 0.95, 1, trim, false);
            }
            if code == 2 {
                return "Биде";
            }
            let corner = p.get("icornercisterntype") > 0.;
            if p.get("iflushtype") == 1. && ["cisternwidth", "cisterndepth", "cisternheight"].iter().all(|k| p.get(k) > 0.) {
                let tank = self.finish("TankFinish", &["gs_tank_mat", "gs_bowl_mat"]);
                for k in ["Width", "Depth", "Height"] {
                    self.shape.dims[format!("Tank{k}")] = json!(p.get(&format!("cistern{}", k.to_lowercase())));
                }
                self.block([0.23, 0.77, 0.71, 0.99], 0.47, 1, body);
                let top = "Height + TankHeight";
                if corner {
                    self.shape.forms.push(json!({"profile":[["-TankWidth / 2","Depth / 2 - TankDepth / 2"],[0,"Depth / 2 - TankDepth"],["TankWidth / 2","Depth / 2 - TankDepth / 2"],[0,"Depth / 2"]],"from":"Height","to":top,"material":tank}));
                } else {
                    let x = ["-TankWidth / 2", "TankWidth / 2"];
                    let y = ["Depth / 2 - TankDepth", "Depth / 2"];
                    self.shape.block(x, ["Height", top], y, tank);
                    self.shape.block(x, [top, "Height + TankHeight + TankHeight / 30"], y, seat);
                }
            }
            if rails {
                let rail = self.finish("RailFinish", &["matgrabbar", "gs_con_mat"]);
                let mut length = p.first(&["sgb_length"], 900.);
                if length < span && span < 2. * length {
                    length = span;
                }
                let offset = p.first(&["sgb_dist"], 300.);
                let size = p.first(&["gripbardiameter"], 30.);
                self.shape.dims["RailHeight"] = json!(p.first(&["rearsidegb_distfromfloor"], 900.));
                self.shape.dims["RailLength"] = json!(length);
                self.shape.dims["RailOffset"] = json!(offset);
                self.shape.dims["RailSize"] = json!(size);
                self.shape.dims["SideClearance"] = json!(p.first(&["daxisfromwall"], offset + size));
                let z = ["RailHeight", "RailHeight + RailSize"];
                let y = "Depth / 2 - RailLength";
                self.shape.block(["-RailOffset", "SideClearance"], z, ["Depth * 0.44", "Depth / 2"], rail);
                for x in ["-RailOffset - RailSize", "RailOffset"] {
                    let range = [x, &format!("{x} + RailSize")];
                    self.shape.block(range, z, [y, "Depth / 2"], rail);
                    self.shape.block(range, ["Height * 0.4", "RailHeight"], [y, "Depth / 2 - RailLength + RailSize"], rail);
                }
                return "Унитаз с поручнями";
            }
            return if corner { "Угловой унитаз" } else { "Унитаз" };
        }
        if code == 4 && p.has("icabintype") {
            let glass = self.finish("GlassFinish", &["matglass"]);
            self.block([0., 1., 0., 1.], 0, 0.075, body);
            for x in [0., 0.975] {
                for y in [0., 0.975] {
                    self.block([x, x + 0.025, y, y + 0.025], 0.075, 1, trim);
                }
                self.block([x + 0.008, x + 0.017, 0.025, 0.975], 0.08, 0.99, glass);
            }
            self.block([0.025, 0.975, 0., 0.025], 0.075, 0.99, glass);
            self.block([0.025, 0.975, 0.98, 1.], 0.075, 0.99, glass);
            for y in [0., 0.975] {
                self.block([0.025, 0.975, y, y + 0.025], 0.98, 1, trim);
            }
            return "Душевая кабина";
        }
        if code == 1 && p.get("gs_bathtub_form_m") > 0. {
            let feet = self.finish("FeetFinish", &["gs_leg_mat", "footing_mat"]);
            self.legs(0.26, feet, 0.055, 0.22);
            self.oval([0.5, 0.5, 0.38, 0.38], 0.23, 0.55, body, false);
            self.oval([0.5, 0.5, 0.46, 0.46], 0.52, 0.9, body, false);
            self.rim(&ellipse(0.5, 0.5, 0.5, 0.5), 0.89, body);
            return "Отдельностоящая ванна";
        }
        if code == 1 && p.get("dep") > 0. {
            self.rim(&[[0., 1.], [0., 0.], [0.46, 0.], [0.62, 0.06], [0.81, 0.19], [0.94, 0.38], [1., 0.54], [1., 1.]], 0.1, body);
            self.oval([0.4, 0.6, 0.03, 0.03], 0.1, 0.11, trim, false);
            if p.get("tapheight") > 0. {
                self.block([0.08, 0.14, 0.91, 0.98], 1, "Height + 75", trim);
                self.block([0.08, 0.14, 0.76, 0.98], "Height + 75", "Height + 95", trim);
            }
            return "Угловая ванна";
        }
        let cabinet = p.has("gs_cabinet_mat");
        if cabinet {
            self.block([0.025, 0.975, 0.04, 0.98], 0, 0.85, body);
            for x in [0.035, 0.505] {
                self.block([x, x + 0.46, 0., 0.04], 0.07, 0.82, body);
                self.block([x + 0.17, x + 0.29, 0., 0.018], 0.7, 0.74, trim);
            }
        }
        let (base, lip) = if cabinet { (0.85, 0.89) } else { (0., 0.25) };
        self.block([0., 1., 0., 1.], base, lip, body);
        for x in [0., 0.925] {
            self.block([x, x + 0.075, 0., 1.], lip, 1, body);
        }
        for y in [0., 0.89] {
            self.block([0.075, 0.925, y, y + 0.11], lip, 1, body);
        }
        let double = matches!(code, 5 | 9) && self.w > self.d * 1.95;
        if double {
            self.block([0.465, 0.535, 0.11, 0.89], lip, 1, body);
        }
        let drains: &[f64] = if double { &[0.28, 0.72] } else { &[0.5] };
        for &x in drains {
            self.oval([x, 0.62, 0.03, 0.044], lip, lip + 0.025, trim, false);
        }
        if (p.get("tapheight") > 0. || p.get("itapgroup") > 0.) && matches!(code, 1 | 9) && !double {
            self.block([0.465, 0.535, 0.9, 0.98], 1, "Height + 75", trim);
            self.block([0.47, 0.53, 0.73, 0.98], "Height + 75", "Height + 95", trim);
        }
        if cabinet {
            return "Умывальник с тумбой";
        }
        match code {
            1 => "Ванна",
            4 => "Душевой поддон",
            5 => "Мойка",
            9 if double => "Двойной умывальник",
            _ => "Умывальник",
        }
    }
}
