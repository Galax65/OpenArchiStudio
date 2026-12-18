//! Experimental, read-only import of the observed Archicad 27 project layout.
//! The decoder only produces data. Commands are chosen here and executed on a
//! private session, never parsed from file text or run against the live model.
mod library;
mod object_definitions;
pub use library::source_report;
mod objects;
mod openings;
mod paper;
mod rof;
mod solids;

use crate::{engine::Session, model::Model, progress::Progress};
use object_definitions::{ObjectDefinitions, Params};
use rof::{Data, Id, Records};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

type Result<T> = std::result::Result<T, String>;
fn require(ok: bool, what: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(format!("PLN: {what}")) }
}
fn round(x: f64) -> f64 {
    (x * 1e5).round_ties_even() / 1e5
}
pub fn is_pln(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pln"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_sparse_project_checks_the_directory_and_can_cancel() {
        let file = tempfile::NamedTempFile::new().unwrap();
        file.as_file().set_len((128 << 20) + 1).unwrap();
        let progress = Progress::new();
        let error = records(file.path(), &progress).err().unwrap();
        assert!(error.contains("ROF FDB"), "{error}");
        progress.cancel();
        assert_eq!(records(file.path(), &progress).err().unwrap(), crate::progress::CANCELLED);
    }
}

pub(crate) struct Imported {
    pub model: Arc<Model>,
    pub proxies: usize,
    pub skipped_drawings: usize,
}

fn records(source: &Path, progress: &Progress) -> Result<Records> {
    records_with_cancel(source, progress, &|| false)
}

fn records_with_cancel(source: &Path, progress: &Progress, cancelled: &dyn Fn() -> bool) -> Result<Records> {
    progress.check()?;
    progress.stage("Archicad PLN", 0);
    let input = std::fs::File::open(source).map_err(|e| e.to_string())?;
    rof::decode(input, progress, cancelled)
}

pub(crate) fn read(source: &Path, progress: Arc<Progress>) -> Result<Imported> {
    let db = records(source, &progress)?;
    let mut project = Project::new(&db, &progress)?;
    if let Some(name) = source.file_stem().and_then(|s| s.to_str()) {
        project.session.model_mut().name = name.to_owned();
    }
    project.build()?;
    progress.check()?;
    Ok(Imported { model: project.session.model, proxies: project.objects.proxies, skipped_drawings: project.skipped_drawings })
}

struct Wall {
    id: Value,
    level: i32,
    length: f64,
    surface: usize,
}
struct Level {
    name: String,
    elevation: f64,
}
struct Project<'a> {
    db: &'a Records,
    progress: &'a Progress,
    session: Session,
    levels: BTreeMap<i32, Level>,
    databases: HashMap<Id, i32>,
    surfaces: HashMap<usize, String>,
    materials: HashMap<usize, usize>,
    types: HashSet<String>,
    walls: HashMap<Id, Wall>,
    objects: ObjectDefinitions,
    skipped_drawings: usize,
}

/// Read the same straight-wall section for reconstruction and library previews.
fn wall_section(db: &Records, v: Data<'_>) -> Result<(f64, f64)> {
    let [x, y, u, w] = v.point(140)?;
    let [t, other] = v.point(217)?;
    let [a, b, c, d] = db.one(v, "foot")?.point(55)?;
    require(t == other && (x == u || y == w) && (t - (c - a).min(d - b)).abs() < 0.0001, "wall extent")?;
    let h = v.mm(293)?;
    let height = match db.many(v, "vertical").as_slice() {
        [] => h,
        [key] => {
            let [cut, top] = db.get(*key).point(110)?;
            h - (top - cut)
        }
        _ => return Err("wall constraints".into()),
    };
    require(height > 0. && height <= h, "wall height")?;
    Ok((t, height))
}

struct Storeys {
    databases: HashMap<Id, i32>,
    levels: BTreeMap<i32, Level>,
}

impl Storeys {
    fn read(db: &Records) -> Result<Self> {
        let mut databases = HashMap::new();
        let mut levels = BTreeMap::new();
        for &id in db.ids("story") {
            let v = db.get(id);
            let database = db.link(v, "database")?;
            let i = i32::from(v.short(60)? as i16);
            let name = v.text(64)?;
            require(
                name == db.get(database).text(49)? && !levels.contains_key(&i) && databases.insert(database, i).is_none(),
                "storey mismatch",
            )?;
            levels.insert(i, Level { name, elevation: f64::NAN });
        }
        require(!levels.is_empty(), "no supported Archicad storeys")?;
        if let [table] = db.ids("storeys") {
            let v = db.get(*table);
            let mut cursor = 52;
            for level in levels.values_mut() {
                require(v.text(cursor + 10)? == level.name, "storey table mismatch")?;
                level.elevation = v.mm(cursor)?;
                cursor += 19 + 2 * v.int(cursor + 10)?;
            }
        } else {
            // A wall constrained to the next storey supplies both datums.
            for &id in db.ids("wall") {
                let v = db.get(id);
                if let [vertical] = db.many(v, "vertical").as_slice() {
                    let top = db.get(*vertical).mm(118)?;
                    let i = *databases.get(&db.link(v, "database")?).ok_or("unknown wall storey")?;
                    for (n, z) in [(i, top - v.mm(293)?), (i + 1, top)] {
                        if let Some(level) = levels.get_mut(&n)
                            && level.elevation.is_nan()
                        {
                            level.elevation = z;
                        }
                    }
                }
            }
        }
        Ok(Self { databases, levels })
    }

    fn elevation(&self, db: &Records, item: Data<'_>) -> Result<f64> {
        let database = db.link(item, "database")?;
        self.databases
            .get(&database)
            .and_then(|i| self.levels.get(i))
            .map(|level| level.elevation)
            .filter(|z| z.is_finite())
            .ok_or_else(|| "unknown storey elevation".into())
    }
}

fn building_surface(v: Data<'_>, start: usize) -> Result<usize> {
    v.int(start + 57 + 2 * v.int(start + 37)?)
}

impl<'a> Project<'a> {
    fn new(db: &'a Records, progress: &'a Progress) -> Result<Self> {
        let Storeys { databases, levels } = Storeys::read(db)?;
        let mut session = Session::new();
        for (i, level) in levels.values().enumerate() {
            require(level.elevation.is_finite(), "missing storey elevation")?;
            let mut p = json!({"name":level.name,"elevation":level.elevation});
            let cmd = if i < 2 {
                p["id"] = json!(100000 + i);
                "modify"
            } else {
                "level"
            };
            session.execute(cmd, &p)?;
        }
        Ok(Self {
            db,
            progress,
            session,
            levels,
            databases,
            surfaces: HashMap::new(),
            materials: HashMap::new(),
            types: HashSet::new(),
            walls: HashMap::new(),
            objects: ObjectDefinitions::default(),
            skipped_drawings: 0,
        })
    }
    fn build(&mut self) -> Result<()> {
        let db = self.db;
        let kinds = ["wall", "floor", "stair", "roof", "column", "morph", "beam", "window", "door"];
        let count = kinds.iter().map(|k| db.ids(k).len()).sum::<usize>();
        self.progress.stage("Archicad PLN", (count + db.ids("surface").len() + db.ids("object").len()) as u64);
        self.attributes()?;
        self.objects()?;
        for kind in kinds {
            for &id in db.ids(kind) {
                self.progress.check()?;
                let v = db.get(id);
                let floor = *self.databases.get(&db.link(v, "database")?).ok_or("unknown storey")?;
                self.element(kind, id, v, floor).map_err(|e| format!("PLN · {kind}: {e}"))?;
                self.progress.step(1);
            }
        }
        require(count > 0 || !self.objects.instances.is_empty() || !db.ids("layout").is_empty(), "no supported project elements")?;
        self.objects.install(&mut self.session, self.progress)?;
        self.book()
    }
    fn attributes(&mut self) -> Result<()> {
        for role in ["surface", "building"] {
            for &id in self.db.ids(role) {
                self.progress.check()?;
                let v = self.db.get(id);
                let name = v.text(55)?;
                let start = 59 + 2 * v.int(55)?;
                let index = v.int(start + 2)?;
                require(!name.trim().is_empty(), "empty material name")?;
                if role == "surface" {
                    let channel = |i| v.short(start + i).map(|x| (x + 128) / 257);
                    let color = format!("#{:02x}{:02x}{:02x}", channel(37)?, channel(39)?, channel(41)?);
                    let alpha = v.short(start + 49)?;
                    require(alpha <= 100 && self.surfaces.insert(index, name.clone()).is_none(), "invalid surface")?;
                    self.session.execute("material", &json!({"name":name,"color":color,"transparency":alpha}))?;
                    self.progress.step(1);
                } else {
                    let surface = building_surface(v, start)?;
                    require(self.materials.insert(index, surface).is_none(), "ambiguous material")?;
                }
            }
        }
        Ok(())
    }
    fn base(&self, v: Data<'_>, at: usize) -> Result<usize> {
        self.materials.get(&v.int(at)?).copied().ok_or_else(|| "unknown building material".into())
    }
    fn finish(&self, i: usize) -> Result<&str> {
        self.surfaces.get(&i).map(String::as_str).ok_or_else(|| "unknown surface".into())
    }
    fn element(&mut self, kind: &str, id: Id, v: Data<'_>, floor: i32) -> Result<()> {
        let db = self.db;
        let level = &self.levels[&floor].name;
        let mut p = json!({"level":level});
        let (base, dims) = match kind {
            "wall" => {
                let [x, y, u, w] = v.point(140)?;
                let (t, height) = wall_section(db, v)?;
                p["location"] = json!("exterior-finish");
                p["points"] = json!([[u, w], [x, y]]);
                p["height"] = json!(height);
                (self.base(v, 355)?, vec![t])
            }
            "floor" => {
                let (n, k) = (v.int(337)?, v.int(345)?);
                require((4..200).contains(&n) && (1..=n / 4).contains(&k), "slab contours")?;
                let ends = 365 + 16 * n;
                let mut start = v.int(ends)?;
                require(start == 0 && v.int(ends + 4 * k)? == n, "contour limits")?;
                let mut loops = Vec::new();
                for j in 1..=k {
                    let end = v.int(ends + 4 * j)?;
                    require(end >= start + 4 && end <= n, "slab contour")?;
                    let mut points = (start..end).map(|i| v.point::<2>(365 + 16 * i)).collect::<Result<Vec<_>>>()?;
                    require(points.pop() == points.first().copied(), "open contour")?;
                    loops.push(points);
                    start = end;
                }
                p["boundary"] = json!(loops[0]);
                p["openings"] = json!(loops[1..]);
                (self.base(v, 201)?, vec![v.mm(145)?])
            }
            "roof" => {
                let pts = (0..5).map(|i| v.point::<2>(462 + i * 16)).collect::<Result<Vec<_>>>()?;
                require(pts[0] == pts[4], "roof contour")?;
                let axis = [v.point::<2>(357)?, v.point(373)?];
                let side = pts.windows(2).position(|pair| pair == axis).ok_or("roof axis")?;
                let gables: Vec<_> = (0..4).filter(|&j| j != side).collect();
                p = json!({"level":level,"boundary":pts[..4],"offset":v.mm(340)?,"slope":v.number(349)?,"gables":gables});
                (self.base(v, 189)?, vec![v.mm(141)?])
            }
            "column" | "beam" => {
                let col = kind == "column";
                let segment = db.one(v, if col { "colseg" } else { "beamseg" })?;
                let profile = db.one(segment, "profile")?;
                let [x, y, z, u, w, h] = v.point(if col { 119 } else { 123 })?;
                if col {
                    require(x == u && y == w, "sloping column")?;
                    p = json!({"level":level,"at":[x,y],"height":h-z,"base_offset":z});
                } else {
                    p = json!({"level":level,"points":[[x,y],[u,w]],"offset":z,"end_offset":h,"justify":"top"});
                }
                (self.base(segment, 119)?, vec![profile.mm(79)?, profile.mm(87)?])
            }
            "window" | "door" => return self.opening(v, kind, floor),
            "morph" => return self.solid(v, floor),
            "stair" => return self.stair(v, floor),
            _ => return Err("unsupported element".into()),
        };
        let size = dims.iter().map(f64::to_string).collect::<Vec<_>>().join("x");
        let name = format!("PLN {kind} {size} · {base}");
        if self.types.insert(name.clone()) {
            let mat = self.finish(base)?;
            let mut ty = json!({"category":kind,"name":name});
            if dims.len() == 1 {
                ty["layers"] = json!([{"function":"structure","material":mat,"thickness":dims[0]}]);
            } else {
                ty["width"] = json!(dims[0]);
                ty["depth"] = json!(dims[1]);
                if kind == "beam" {
                    ty["material"] = json!(mat);
                }
            }
            self.session.execute("type", &ty)?;
        }
        p["type"] = json!(name);
        let reply = self.session.execute(kind, &p)?;
        if kind == "wall" {
            let [x, y, u, w] = v.point(140)?;
            self.walls.insert(id, Wall { id: reply["ids"][0].clone(), level: floor, length: (x - u).hypot(y - w), surface: base });
        }
        let surface = if kind == "floor" && v.byte(155)? != 0 { v.int(158)? } else { base };
        if kind == "column" || surface != base {
            let face = if kind == "column" { "all" } else { "top" };
            self.session.execute("paint", &json!({"id":reply["id"],"face":face,"material":self.finish(surface)?}))?;
        }
        Ok(())
    }
    fn stair(&mut self, v: Data<'_>, floor: i32) -> Result<()> {
        let count = self.db.many(v, "riser").len();
        require((4..=256).contains(&count) && count.is_multiple_of(2) && count == self.db.many(v, "tread").len(), "stair runs")?;
        let n = count / 2;
        let [dx, dy] = v.point(9903)?;
        let (width, step) = (v.mm(10031)?, v.mm(2620)?);
        let x1 = dx + v.mm(3325)? - width / 2.;
        let x2 = dx + v.mm(3357)? - width / 2.;
        let y0 = dy + v.mm(3333)?;
        let y1 = y0 + (n - 1) as f64 * step;
        let yl = dy + v.mm(3349)? + width / 2.;
        let mut sketch = Vec::new();
        for j in 0..count {
            let (x, y) = if j < n { (x1, y0 + j as f64 * step) } else { (x2, y1 - (j - n) as f64 * step) };
            let y = (y * 1e4).round() / 1e4;
            sketch.push(json!({"riser":[[x,y],[x+width,y]]}));
        }
        sketch[n - 1]["outline"] = json!([[x1, y1], [x2 + width, y1], [x2 + width, yl], [x1, yl]]);
        let top = &self.levels.get(&(floor + 1)).ok_or("missing upper storey")?.name;
        self.session
            .execute("stair", &json!({"level":self.levels[&floor].name,"top_level":top,"sketch":sketch,"width":width,"railings":false}))?;
        Ok(())
    }
}
