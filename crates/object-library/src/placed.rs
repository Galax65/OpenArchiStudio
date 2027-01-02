//! The parts a project places, translated with the values it placed them with. Placements that differ only in inputs share one
//! translation. Each value a script reads that is no input of it is the same in all that share it.
use super::*;
use serde_json::{Value, json};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
mod counters;
mod reveals;
pub use reveals::join_reveals;

/// A part's GUID and revision.
type Key = (String, String);
/// The view's parameter tables are separate from the placement parameters.
pub type ModelGlobals<'a> = [openarchistudio_oas::model_options::ProjectLibrary<'a>];

/// Inactive combinations contribute identities and types, never values.
#[derive(Debug, Default)]
pub(super) struct ModelFields {
    panels: BTreeMap<String, PanelFields>,
    // A name alone can only identify a saved, unloaded panel if unique.
    by_name: BTreeMap<String, Option<String>>,
}

#[derive(Debug, Default)]
struct PanelFields {
    names: BTreeMap<String, BTreeSet<(String, String)>>,
}

impl ModelFields {
    pub(super) fn include(&mut self, library: &openarchistudio_oas::model_options::Library) {
        if library.guid.is_empty() {
            return;
        }
        let guid = library.guid.to_ascii_lowercase();
        if !library.name.is_empty() {
            self.by_name
                .entry(library.name.to_ascii_lowercase())
                .and_modify(|id| {
                    if id.as_ref() != Some(&guid) {
                        *id = None;
                    }
                })
                .or_insert_with(|| Some(guid.clone()));
        }
        let panel = self.panels.entry(guid).or_default();
        let revision = library.revision.to_ascii_lowercase();
        for f in &library.fields {
            if f.rows == 0
                && f.columns == 0
                && matches!(f.kind.as_str(), "integer" | "number" | "angle" | "length" | "yesno" | "text")
                && f.valid()
            {
                panel.names.entry(f.name.to_ascii_lowercase()).or_default().insert((f.kind.clone(), revision.clone()));
            }
        }
    }

    pub(super) fn contains(&self, part: &Part, key: &str, kind: &str) -> bool {
        self.panels
            .get(&part.guid.to_ascii_lowercase())
            .and_then(|p| p.names.get(key))
            .is_some_and(|fields| fields.iter().any(|(ty, rev)| ty == kind && (rev.is_empty() || rev.eq_ignore_ascii_case(&part.revision))))
    }

    pub(super) fn saved(&self, name: &str, key: &str) -> Option<(&str, &str, &str)> {
        let guid = self.by_name.get(&name.to_ascii_lowercase())?.as_deref()?;
        let fields = self.panels.get(guid)?.names.get(key)?;
        let (kind, revision) = fields.first()?;
        (fields.len() == 1).then_some((guid, kind, revision))
    }
}

#[derive(Debug)]
pub(super) struct ModelOptions {
    pub(super) revision: String,
    pub(super) fields: BTreeMap<String, (&'static str, f64)>,
    pub(super) text: BTreeMap<String, String>,
}

impl ModelOptions {
    pub(super) fn read(revision: &str, table: &[u8]) -> Result<Self> {
        let mut scripts = source::Scripts::default();
        binary::placed(table, &mut Part::default(), &mut scripts)?;
        let text = scripts
            .constants
            .into_iter()
            .filter_map(|(name, value)| {
                let name = name.strip_prefix("string:")?;
                (!name.contains('[')).then(|| (name.to_owned(), value))
            })
            .collect();
        Ok(Self { revision: revision.to_owned(), fields: scripts.fields, text })
    }
}

/// The table of parameters a project stores for each placement, and what it says of the wall of a door or a window.
pub type Tables = BTreeMap<Key, BTreeMap<u128, (Vec<u8>, Value)>>;
/// A translation, and the values of its inputs in each placement it is of.
pub type Placed = (Value, BTreeMap<u128, BTreeMap<String, Value>>);

/// A number a script reads by name, and the cells of its constants under that name.
type Read<'a> = (Option<&'a (&'static str, f64)>, Vec<(&'a String, &'a String)>);
/// The parameter table and wall context of each instance of one revision.
type TablesById = BTreeMap<u128, (Vec<u8>, Value)>;

/// How many translations one part may need.
const MOST: usize = 64;

/// What the object calls the part's own dimensions.
fn sizes(opening: bool) -> [(&'static str, &'static str); 3] {
    if opening { [("Width", "a"), ("Height", "b"), ("ObjectZ", "zzyzx")] } else { [("Width", "a"), ("Depth", "b"), ("Height", "zzyzx")] }
}

struct Placement {
    ids: Vec<u128>,
    opening: Option<Opening>,
    is_opening: bool,
}

impl Placement {
    fn nominal(&self, name: &str) -> Option<f64> {
        let opening = self.opening.as_ref()?;
        match name {
            "Width" => opening.width_mm,
            "Height" => opening.height_mm,
            _ => None,
        }
        .filter(|mm| mm.is_finite() && *mm > 0.)
    }

    /// What scripts that read `words` make of the wall, apart from the object's own `inputs`.
    fn wall(&self, scripts: &source::Scripts, words: &BTreeSet<String>, live: bool, inputs: &BTreeMap<String, String>) -> Vec<Option<f64>> {
        let Some(o) = &self.opening else { return Vec::new() };
        let read = |names: &[&str], value: Option<f64>| value.filter(|_| names.iter().any(|name| words.contains(*name)));
        let number = |n: Option<u32>| n.map(f64::from);
        let mut values = vec![
            Some(f64::from(u8::from(o.assigned))),
            o.kind.as_ref().map(|kind| f64::from(u8::from(matches!(kind, OpeningKind::Window)))),
            o.reveal_side.map(|side| f64::from(u8::from(side))),
            read(convert::WALL_THICKNESS, o.wall_thickness_mm.filter(|_| !live)),
            read(convert::WALL_REVEAL, o.reveal_mm.filter(|_| !inputs.contains_key(convert::REVEAL))),
            convert::frame_depth(o, scripts),
            read(&["wall_height"], o.wall_height_mm),
            read(&["wido_sill_height"], o.sill_mm),
            read(&["symb_mirrored"], o.flip_hand.map(|hand| f64::from(u8::from(hand)))),
            read(&["wall_bmat"], number(o.building_material)),
            read(&["wall_mat_a", "wall_mat_b", "wall_mat_edge"], number(o.base_surface)),
        ];
        values.extend(Opening::reveal_globals(Some(o)).map(|(name, value)| read(&[name], value)));
        values
    }

    /// What a script reads for `name`, in all its cells.
    fn value<'a>(scripts: &'a source::Scripts, name: &str) -> Read<'a> {
        let cells = |start: String| scripts.constants.range(start.clone()..).take_while(move |(key, _)| key.starts_with(&start));
        let mut found: Vec<_> = [name.to_owned(), format!("string:{name}"), format!("array:{name}")]
            .iter()
            .filter_map(|key| scripts.constants.get_key_value(key))
            .collect();
        found.extend(cells(format!("{name}[")).chain(cells(format!("string:{name}["))));
        (scripts.fields.get(name), found)
    }

    /// The value of input `name` of `kind`, as the object takes it. A material, a line style or a pattern is its number in the project.
    fn input(&self, scripts: &source::Scripts, name: &str, kind: &str) -> Option<Value> {
        if name == convert::REVEAL
            && let Some(opening) = &self.opening
        {
            return Some(json!(opening.reveal_mm.unwrap_or(0.)));
        }
        let own =
            sizes(self.is_opening).iter().find(|(input, _)| *input == name).map(|(_, own)| *own).or_else(|| name.strip_prefix("Input_"))?;
        if kind == "text" {
            return scripts.constants.get(&format!("string:{own}")).map(|s| json!(s));
        }
        if [source::MATERIAL, source::LINE_STYLE, source::FILL_PATTERN].contains(&kind) {
            if kind == source::MATERIAL {
                if let Some(index) = own.strip_prefix("Surface_") {
                    return index.parse::<u32>().ok().map(Value::from);
                }
                if let Some(cell) = own.strip_prefix("Cell_") {
                    let mut parts = cell.splitn(3, '_');
                    let row = parts.next()?.parse::<usize>().ok()?;
                    let column = parts.next()?.parse::<usize>().ok()?;
                    let base = parts.next()?;
                    let key = if column == 0 { format!("{base}[{row}]") } else { format!("{base}[{row}][{column}]") };
                    return scripts.constants.get(&key)?.parse::<u32>().ok().map(Value::from);
                }
            }
            return scripts.constants.get(own)?.parse::<u32>().ok().map(Value::from);
        }
        if scripts.pens.contains(own) {
            return scripts.constants.get(own)?.parse::<i64>().ok().map(Value::from);
        }
        let x = scripts.fields.get(own)?.1;
        Some(match kind {
            "yesno" => json!(x != 0.),
            "integer" => json!(x as i64),
            _ => json!(x),
        })
    }
}

/// Index project files using the same GSM reader and metadata budget as external
/// sources. A project can carry macros that never appear in the placement table.
fn project_parts<'a>(
    catalog: &mut Catalog<'a>,
    files: &[(u128, String, &'a [u8])],
    budget: &mut Budget,
    partial: &mut dyn FnMut(u128, &str),
    cancelled: &dyn Fn() -> bool,
) -> Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    const NIL: &str = "00000000-0000-0000-0000-000000000000";
    let mut previous = BTreeMap::<Key, (u128, usize)>::new();
    let mut local = Vec::<Entry>::new();
    for (id, name, data) in files {
        if cancelled() {
            return Err("cancelled".into());
        }
        budget.items += 1;
        budget.take(0)?;
        if data.len() > MAX_INPUT {
            partial(*id, "embedded GSM size limit");
            continue;
        }
        if name.len() > MAX_PATH
            || name.contains(['/', '\\', ':', '\0'])
            || name.chars().any(char::is_control)
            || !name.rsplit_once('.').is_some_and(|(stem, ext)| !stem.trim().is_empty() && ext.eq_ignore_ascii_case("gsm"))
        {
            partial(*id, "invalid embedded GSM name");
            continue;
        }
        let mut reader = std::io::Cursor::new(*data);
        catalog.add(&mut reader, name.clone(), 0, data.len() as u64, budget)?;
        let mut entry = catalog.entries.pop().ok_or("missing embedded part")?;
        let Some(part) = &entry.part else {
            partial(*id, entry.error.as_deref().unwrap_or("invalid embedded GSM"));
            continue;
        };
        if part.guid == NIL || part.revision == NIL {
            partial(*id, "embedded GSM without GUID or revision");
            continue;
        }
        let key = (part.guid.clone(), part.revision.clone());
        if let Some(&(first, index)) = previous.get(&key) {
            let other = &mut local[index];
            if other.embedded.as_ref().is_some_and(|bytes| bytes.as_ref() == *data) {
                continue;
            }
            // Keep the names reserved for macro lookup, but never read either
            // conflicting body or let an external part replace the pair.
            let issue = "conflicting embedded GSM files with the same GUID and revision";
            if other.error.is_none() {
                partial(first, issue);
                other.error = Some(issue.into());
                other.embedded = None;
            }
            partial(*id, issue);
            entry.error = Some(issue.into());
        } else {
            // The project reader already bounded and retained this payload.
            // Charge the index only for metadata, just like an on-disk GSM.
            entry.embedded = Some(Embedded::Project(data));
            previous.insert(key.clone(), (*id, local.len()));
            catalog.project.insert(key);
        }
        local.push(entry);
    }
    catalog.entries.retain(|entry| entry.part.as_ref().is_none_or(|p| !catalog.project.contains(&(p.guid.clone(), p.revision.clone()))));
    if catalog.entries.len() + local.len() > MAX_ITEMS {
        return Err("library index limit".into());
    }
    catalog.entries.extend(local);
    Ok(())
}

/// Each requested part's translations. A part that isn't in the libraries, or not in that revision, is left out.
pub fn placed_parts(
    paths: &[PathBuf],
    tables: &Tables,
    project: &[(u128, String, &[u8])],
    partial: &mut dyn FnMut(u128, &str),
    cancelled: &dyn Fn() -> bool,
) -> Result<BTreeMap<Key, Vec<Placed>>> {
    with_assets(paths, tables, &mut [], project, partial, LibraryWatch::new(cancelled), None)
}

#[derive(Default)]
pub(super) struct Workers {
    stop: AtomicBool,
    done: AtomicUsize,
    steps: AtomicUsize,
}

impl Workers {
    pub(super) fn statement(&self) -> Result<()> {
        if self.stop.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        self.steps.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

pub(super) fn with_assets(
    paths: &[PathBuf],
    tables: &Tables,
    globals: &mut ModelGlobals<'_>,
    project: &[(u128, String, &[u8])],
    partial: &mut dyn FnMut(u128, &str),
    watch: LibraryWatch<'_>,
    images: Option<&mut BTreeMap<String, Vec<u8>>>,
) -> Result<BTreeMap<Key, Vec<Placed>>> {
    let cancelled = watch.cancelled;
    let lower = |(guid, revision): &Key| (guid.to_ascii_lowercase(), revision.to_ascii_lowercase());
    let ids = tables.keys().map(|key| lower(key).0).collect();
    let existing: Vec<_> = paths.iter().filter(|p| p.exists()).map(PathBuf::as_path).collect();
    if tables.is_empty() && globals.is_empty() || existing.is_empty() && project.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut budget = Budget { bytes: MAX_INPUT, refs: 0, items: 0, exhausted: false };
    let mut catalog = inspect_budgeted(&existing, cancelled, Catalog { selection: Some(ids), ..Default::default() }, &mut budget)?;
    project_parts(&mut catalog, project, &mut budget, partial, cancelled)?;
    for g in globals.iter() {
        if cancelled() {
            return Err("cancelled".into());
        }
        budget.take(g.table.len())?;
        catalog.model_fields.include(&g.library);
        if !g.plan && !g.model {
            continue;
        }
        for (role, active) in [("2DSC", g.plan), ("3DSC", g.model)] {
            if active {
                match ModelOptions::read(&g.library.revision, g.table) {
                    Ok(options) => {
                        catalog.model_options.entry(role).or_default().insert(g.library.guid.to_ascii_lowercase(), options);
                    }
                    Err(why) => partial(g.id, &why),
                }
            }
        }
    }
    // Never use a saved name to bypass a damaged or ambiguous loaded part.
    for entry in &catalog.entries {
        if catalog.model_fields.by_name.is_empty() {
            break;
        }
        if let Some(name) = Path::new(&entry.path).file_stem().and_then(|s| s.to_str()) {
            catalog.model_fields.by_name.remove(&name.to_ascii_lowercase());
        }
    }
    convert::options::describe(&catalog, globals, cancelled)?;
    let mut index = BTreeMap::new();
    for entry in &catalog.entries {
        if let Some(p) = entry.part.as_ref().filter(|p| p.placeable && entry.error.is_none()) {
            index.entry((p.guid.to_ascii_lowercase(), p.revision.to_ascii_lowercase())).or_insert(entry);
        }
    }
    let mut work = Vec::new();
    for (key, table) in tables {
        if let Some(&entry) = index.get(&lower(key)) {
            work.push((key, entry, table));
        }
    }
    // Variants of one part share a search result and run in order. Start
    // the larger groups early so smaller parts can fill the remaining time.
    // The result map and the order inside each group are independent of this.
    work.sort_by_key(|(_, entry, table)| {
        let fields = entry.part.as_ref().and_then(|part| part.parameters).unwrap_or(1).max(1);
        std::cmp::Reverse(u64::from(fields) * table.len().min(MOST) as u64)
    });
    let total = work.iter().map(|(_, _, table)| table.len()).sum::<usize>();
    let workers = Arc::new(Workers::default());
    let next = AtomicUsize::new(0);
    let made = std::sync::Mutex::new(BTreeMap::new());
    let step = || {
        while !workers.stop.load(Ordering::Relaxed)
            && let Some((key, entry, table)) = work.get(next.fetch_add(1, Ordering::Relaxed))
        {
            let own = versions(&catalog, entry, table, &workers);
            if let Ok(mut made) = made.lock() {
                made.insert((*key).clone(), own);
            }
        }
    };
    let mut last = None;
    let mut report = || {
        let current = (workers.done.load(Ordering::Relaxed), workers.steps.load(Ordering::Relaxed));
        if total > 0 && last.replace(current) != Some(current) {
            (watch.converting)(current.0, total, current.1);
        }
    };
    report();
    std::thread::scope(|scope| -> Result<()> {
        let mut running = Vec::new();
        for _ in 0..openarchistudio_oas::library_parallelism().min(work.len()) {
            match convert::worker().spawn_scoped(scope, step) {
                Ok(thread) => running.push(thread),
                Err(_) if running.is_empty() => return Err("not enough memory to read the library".into()),
                Err(_) => break,
            }
        }
        while running.iter().any(|thread| !thread.is_finished()) {
            if cancelled() {
                workers.stop.store(true, Ordering::Relaxed);
            } else {
                report();
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Ok(())
    })?;
    if cancelled() {
        return Err("cancelled".into());
    }
    report();
    let rows = made.into_inner().map_err(|_| "a part could not be read")?;
    if let Some(images) = images {
        let tiles = rows.values().flatten().map(|(row, _)| row);
        *images = container::tile_pictures(&catalog, paths, tiles, cancelled)?;
    }
    Ok(rows)
}

/// What holds an input to some values only.
// Formula bounds are part of the dependency graph even for ordinary inputs.
// Only static bounds may be loosened for a different placed value.
const LIMITS: [&str; 4] = ["choices", "choice_labels", "min", "max"];

/// Let an input be anything where a placement has it at what its list or range leaves out: a project may be older than its library.
fn loosen(definition: &mut Value, placed: &BTreeMap<u128, BTreeMap<String, Value>>) {
    for input in definition.get_mut("parameters").and_then(Value::as_array_mut).into_iter().flatten() {
        let Some(name) = input["name"].as_str().map(str::to_owned) else { continue };
        let Some(about) = input.get_mut("input").and_then(Value::as_object_mut) else { continue };
        let number = |key: &str| about.get(key).and_then(Value::as_f64);
        let (low, high) = (number("min").unwrap_or(f64::MIN), number("max").unwrap_or(f64::MAX));
        let list = about.get("choices").and_then(Value::as_array);
        let near = |a: &Value, x: f64| a.as_f64().is_some_and(|a| a == x);
        let fits = |x: f64| (low..=high).contains(&x) && list.is_none_or(|list| list.iter().any(|a| near(a, x)));
        if !placed.values().filter_map(|values| values.get(&name)?.as_f64()).all(fits) {
            LIMITS.iter().for_each(|key| drop(about.remove(*key)));
        }
    }
}

/// Ignore defaults supplied by every instance. Keep the range and menu
/// for recovered structural inputs: they are part of the proof for this variant.
fn shape(definition: Option<&Value>, placed: &BTreeMap<u128, BTreeMap<String, Value>>, held: &BTreeSet<String>) -> Option<Value> {
    let mut shape = definition?.clone();
    for input in shape["parameters"].as_array_mut().into_iter().flatten() {
        if !input["name"].as_str().is_some_and(|key| held.contains(key))
            && let Some(about) = input.get_mut("input").and_then(Value::as_object_mut)
        {
            LIMITS.iter().for_each(|key| drop(about.remove(*key)));
        }
        if let Some(name) = input["name"].as_str()
            && placed.values().all(|values| values.contains_key(name))
        {
            input["value"] = Value::Null;
        }
    }
    Some(shape)
}

// With UV expressions on every form the nominal material size is only the
// first placement's default. The expressions themselves still have to match.
fn tile_shape(tiles: &Value) -> Value {
    let mut shape = tiles.clone();
    for group in shape.as_array_mut().into_iter().flatten() {
        if group["coordinates"].as_array().is_some_and(|maps| !maps.is_empty() && maps.iter().all(|map| map["uv"].is_array())) {
            for tile in group["tiles"].as_array_mut().into_iter().flatten() {
                tile["size"] = Value::Null;
            }
        }
    }
    shape
}

/// Per worker, only for keeping decoded tables between comparisons. A table
/// above this estimate still translates under the ordinary parser limits.
const KEEP_TABLES: usize = 16 << 20;

struct Table<'a> {
    bytes: &'a [u8],
    walls: Vec<Placement>,
    kept: Option<Rc<source::Scripts>>,
    sizes_mm: BTreeMap<String, f64>,
    charge: usize,
}

/// Only parameter maps are duplicated. Account for the strings themselves
/// and allow for vacant B-tree slots and allocation overhead per record.
fn retained(data: &source::Scripts) -> usize {
    let keys = data.fields.keys().chain(data.named.keys()).chain(&data.pens).chain(&data.names);
    size_of::<source::Scripts>()
        + keys.map(|name| 128 + name.capacity()).sum::<usize>()
        + data.constants.iter().map(|(key, value)| 160 + key.capacity() + value.capacity()).sum::<usize>()
}

impl Table<'_> {
    fn read(&mut self, part: &Part, defaults: &source::Scripts, room: &mut usize) -> Option<Rc<source::Scripts>> {
        if let Some(data) = &self.kept {
            return Some(data.clone());
        }
        // The table supplies only the part's dimensions and the parameter
        // maps. Do not copy the full dependency index on each comparison.
        let mut part = Part { sizes_mm: part.sizes_mm.clone(), ..Part::default() };
        let mut data = defaults.clone();
        binary::placed(self.bytes, &mut part, &mut data).ok()?;
        self.sizes_mm = part.sizes_mm;
        let data = Rc::new(data);
        if self.charge == 0 {
            self.charge = retained(&data);
        }
        if let Some(remaining) = room.checked_sub(self.charge) {
            *room = remaining;
            self.kept = Some(data.clone());
        }
        Some(data)
    }
}

fn versions(catalog: &Catalog, entry: &Entry, tables: &TablesById, workers: &Arc<Workers>) -> Vec<Placed> {
    let Ok(scripts) = source::load(entry) else {
        workers.done.fetch_add(tables.len(), Ordering::Relaxed);
        return Vec::new();
    };
    variants(catalog, entry, tables, workers, scripts, KEEP_TABLES)
}

/// A sampled difference only schedules a replay. All remaining tables still
/// pass the normal comparisons, including those outside the sample.
fn differences(first: &source::Scripts, other: &source::Scripts, varying: &mut BTreeSet<String>) {
    for (name, &(kind, value)) in &first.fields {
        if other.fields.get(name).is_some_and(|&(ty, x)| ty == kind && x != value) {
            varying.insert(name.clone());
        }
    }
}

fn complete(result: &convert::Conversion) -> bool {
    result.definition.is_some()
        && result.features["plan"]["omitted"].is_null()
        && ["plan", "model"].iter().all(|part| result.features[part]["interrupted"].is_null())
}

fn variants(
    catalog: &Catalog,
    entry: &Entry,
    tables: &TablesById,
    workers: &Arc<Workers>,
    mut defaults: source::Scripts,
    mut room: usize,
) -> Vec<Placed> {
    let stopped = || workers.stop.load(Ordering::Relaxed);
    let Some(mut part) = entry.part.clone() else { return Vec::new() };
    let sizes = sizes(part.is_opening());
    let mut same = BTreeMap::<&[u8], BTreeMap<String, Vec<u128>>>::new();
    for (id, (table, wall)) in tables {
        same.entry(table).or_default().entry(wall.to_string()).or_default().push(*id);
    }
    // These are independent of project tables. Attach them only to the
    // script actually passed to the translator, not every wall or variant.
    let by_role = std::mem::take(&mut defaults.by_role);
    let native = defaults.native.take();
    let titles = std::mem::take(&mut defaults.titles);
    let mut left = Vec::new();
    let mut valid = 0;
    for (bytes, walls) in same {
        if stopped() {
            return Vec::new();
        }
        let mut walls: Vec<_> = walls
            .into_iter()
            .filter_map(|(wall, ids)| {
                part.opening = serde_json::from_str(&wall).ok()?;
                if let Some(opening) = &mut part.opening {
                    opening.assigned = !ids.is_empty() && ids.iter().all(|id| *id != 0);
                }
                Some(Placement { ids, is_opening: part.is_opening(), opening: part.opening.take() })
            })
            .collect();
        if walls.is_empty() {
            continue;
        }
        walls.sort_by_key(|own| std::cmp::Reverse(own.ids.len()));
        let mut table = Table { bytes, walls, kept: None, sizes_mm: BTreeMap::new(), charge: 0 };
        // The script cache needs to know only whether more than one
        // valid placement exists. Leave the other tables for their pass.
        if valid < 2 {
            if table.read(&part, &defaults, &mut room).is_none() {
                continue;
            }
            valid += table.walls.len();
        }
        left.push(table);
    }
    let mut made: Vec<Placed> = Vec::new();
    let mut shapes = Vec::new();
    let mut controls: Vec<counters::Controls> = Vec::new();
    let mut like = None;
    let mut recovered = BTreeSet::new();
    let mut sections = convert::Sections::for_variants(valid);
    sections.workers = Some(Arc::clone(workers));
    let mut remaining = tables.len();
    while made.len() < MOST && !stopped() {
        // Same stable order as sorting all (table, wall) pairs by count.
        // max_by_key takes the last tie, so visit table keys in reverse.
        let Some((index, table)) = left.iter_mut().enumerate().rev().max_by_key(|(_, table)| table.walls[0].ids.len()) else { break };
        let Some(data) = table.read(&part, &defaults, &mut room) else {
            left.remove(index);
            continue;
        };
        let first = table.walls.remove(0);
        let mut leader = entry.clone();
        let Some(host) = leader.part.as_mut() else { return Vec::new() };
        host.sizes_mm.clone_from(&table.sizes_mm);
        host.opening.clone_from(&first.opening);
        if let Some(opening) = &host.opening {
            for (name, size) in [("A", opening.width_mm), ("B", opening.height_mm)] {
                host.sizes_mm.extend(size.filter(|mm| mm.is_finite() && *mm > 0.).map(|mm| (name.to_owned(), mm)));
            }
        }
        if made.is_empty() && valid > 1 {
            for other in left.iter_mut().filter(|table| !table.walls.is_empty()).take(8) {
                if stopped() {
                    return Vec::new();
                }
                if let Some(script) = other.read(&part, &defaults, &mut room) {
                    differences(&data, &script, &mut sections.varying);
                }
            }
        }
        let translate = |sections: &mut convert::Sections| {
            sections.counters.clear();
            sections.driven.clear();
            sections.outputs = None;
            let mut script = (*data).clone();
            script.by_role.clone_from(&by_role);
            script.native.clone_from(&native);
            script.titles.clone_from(&titles);
            convert::read_on_worker(catalog, &leader, Some((script, like.as_ref())), sections)
        };
        let mut translated = translate(&mut sections);
        sections.varying.clear();
        let gained = std::mem::take(&mut sections.recovered);
        if !gained.is_empty() {
            // A successful script can still lose an input while fitting its
            // final plan, host or attributes. Accept only real numeric inputs
            // with their original values, otherwise keep the ordinary pass.
            let parameters = translated.0.definition.as_ref().and_then(|d| d["parameters"].as_array());
            let usable = |name: &String| {
                let p = parameters?.iter().find(|p| p["name"] == name.as_str() && p["formula"].is_null())?;
                let value = first.nominal(name).map(Value::from).or_else(|| first.input(&data, name, p["kind"].as_str()?))?;
                (value == p["value"]).then_some(())
            };
            if complete(&translated.0) && gained.iter().all(|name| usable(name).is_some()) {
                recovered.extend(gained);
            } else {
                translated = translate(&mut sections);
            }
        }
        let (mut result, words, held) = translated;
        let mut outputs = sections.outputs.take();
        let inputs: BTreeMap<String, String> = result
            .definition
            .iter()
            .flat_map(|d| d["parameters"].as_array().into_iter().flatten())
            .filter(|p| p["formula"].is_null())
            .filter_map(|p| Some((p["name"].as_str()?.to_owned(), p["kind"].as_str().unwrap_or("length").to_owned())))
            .collect();
        let given = |name: &str| {
            let live = |key: &str| inputs.contains_key(key) && !recovered.contains(key);
            sizes.iter().find(|(_, own)| *own == name).map_or_else(|| live(&format!("Input_{name}")), |(input, _)| live(input))
        };
        // A displayed string may also have selected a macro or a branch. Keep those
        // placements distinct even though the label itself now reads an input.
        let fixed: Vec<_> = data
            .names
            .iter()
            .filter(|name| {
                // A recovered cut offset is proved only at this table's value.
                // Keep comparing it when deciding which variants can be joined.
                if !words.contains(*name) {
                    return false;
                }
                let key = format!("Input_{name}");
                !given(name) || inputs.get(&key).is_some_and(|kind| kind == "text" || held.contains(&key))
            })
            .map(|name| (name, std::cell::OnceCell::new()))
            .collect();
        // The wall's thickness goes on into the object's formulas, or the scripts needed it.
        let live = result.definition.as_ref().is_some_and(|d| d["locals"][0]["formula"] == "Wall Thickness");
        let wall = first.wall(&data, &words, live, &inputs);
        // A script may draw nothing where a pen is none.
        let none = |s: &source::Scripts, name: &String| s.constants.get(name).is_none_or(|pen| pen == "0");
        let pens: Vec<_> = data.pens.iter().filter(|name| words.contains(*name) && given(name)).collect();
        let mut placed = BTreeMap::new();
        let mut record = |own: &Placement, scripts: &source::Scripts| {
            let values: BTreeMap<_, _> = inputs
                .iter()
                .filter_map(|(name, kind)| {
                    let size = own.nominal(name).filter(|_| recovered.contains(name)).map(Value::from);
                    Some((name.clone(), size.or_else(|| own.input(scripts, name, kind))?))
                })
                .collect();
            if outputs.as_ref().is_some_and(|o| !o.agrees(scripts, &values)) {
                outputs = None;
            }
            placed.extend(own.ids.iter().map(|id| (*id, values.clone())));
        };
        record(&first, &data);
        // Compare each decoded table once, then its distinct walls. Do not
        // hold on to the scripts of matched placements until the pass ends.
        for (i, table) in left.iter_mut().enumerate() {
            if stopped() {
                return Vec::new();
            }
            if table.walls.is_empty() {
                continue;
            }
            let other = if i == index {
                data.clone()
            } else {
                let Some(other) = table.read(&part, &defaults, &mut room) else {
                    table.walls.clear();
                    continue;
                };
                if !fixed.iter().all(|(name, value)| Placement::value(&other, name) == *value.get_or_init(|| Placement::value(&data, name)))
                    || !pens.iter().all(|name| none(&other, name) == none(&data, name))
                {
                    continue;
                }
                other
            };
            table.walls.retain(|own| {
                if own.wall(&other, &words, live, &inputs) != wall
                    || ["Width", "Height"].iter().any(|&name| recovered.contains(name) && own.nominal(name) != first.nominal(name))
                {
                    return true;
                }
                record(own, &other);
                false
            });
        }
        left.retain(|table| {
            if table.walls.is_empty() && table.kept.is_some() {
                room += table.charge;
            }
            !table.walls.is_empty()
        });
        remaining -= placed.len();
        workers.done.fetch_add(placed.len(), Ordering::Relaxed);
        if let (Some(outputs), Some(def)) = (outputs, &mut result.definition) {
            outputs.apply(def, &mut placed);
        }
        // Whether all of its scripts is in it, or a part of them only.
        let whole = complete(&result);
        // The scripts may come another way to what is drawn already.
        let tiles = &result.features["surface_tiles"];
        // A recovered switch or count may select a different branch or list.
        // Translate each distinct source value independently and share only
        // when the complete graphs and their admitted domains agree.
        let mut protected = held.clone();
        protected.extend(recovered.iter().cloned());
        let shape = (whole, shape(result.definition.as_ref(), &placed, &protected), tile_shape(tiles));
        if whole {
            like = Some(held);
        }
        let control = counters::Controls::new(
            std::mem::take(&mut sections.counters),
            &data,
            fixed.iter().map(|(key, _)| key.as_str()),
            &sections.driven,
        );
        if let Some(i) = shapes.iter().position(|known| *known == shape) {
            // Different dormant settings must never split an existing object.
            if controls[i] != control {
                controls[i] = counters::Controls::default();
            }
            made[i].1.extend(placed);
            continue;
        }
        shapes.push(shape);
        controls.push(control);
        let mut row = json!({"path":result.path,"whole":whole,"issues":result.issues,"definition":result.definition});
        if whole && !tiles.is_null() {
            row["surface_tiles"] = tiles.clone();
        }
        made.push((row, placed));
    }
    drop(shapes);
    if !stopped() {
        counters::combine(&mut made, &controls);
        // Include invalid tables and placements left out by the variant limit.
        workers.done.fetch_add(remaining, Ordering::Relaxed);
    }
    for (result, placed) in &mut made {
        if let Some(definition) = result.get_mut("definition") {
            loosen(definition, placed);
        }
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_picture_groups_sizes_only_with_identical_normalized_coordinates() {
        let panel = |width| json!([{"tiles":[{"file":"print","size":[width,400]}],"coordinates":[{"uv":[["Width/1000",1]]}]}]);
        let (small, mut large) = (panel(500), panel(700));
        assert_eq!(tile_shape(&small), tile_shape(&large));
        large[0]["coordinates"][0]["uv"][0][0] = json!("Width/2000");
        assert_ne!(tile_shape(&small), tile_shape(&large));
        large[0]["coordinates"] = Value::Null;
        assert_eq!(tile_shape(&large), large);
    }

    #[test]
    fn project_macros_borrow_their_payload_but_still_pay_for_the_index() {
        let mut gsm = [0; 512];
        gsm[..4].copy_from_slice(b"WW.\0");
        gsm[36] = 1;
        gsm[40..52].copy_from_slice(b"MYSMCASGDAEH");
        gsm[52] = 128;
        gsm[56] = 16;
        gsm[72] = 1;
        gsm[88] = 2;
        gsm[132] = 144;
        for at in [128, 144] {
            gsm[at..at + 4].copy_from_slice(b"CSD2");
            gsm[at + 8..at + 12].copy_from_slice(&368u32.to_le_bytes());
        }
        gsm[160..163].copy_from_slice(b"END");
        let name = "joint.gsm";
        let files = [(1, name.to_owned(), &gsm[..127]), (2, name.to_owned(), &gsm[..]), (3, name.to_owned(), &gsm[..])];
        let metadata = 3 * name.len() + 2 * (128 + 16);
        let mut budget = Budget { bytes: metadata, refs: 0, items: 0, exhausted: false };
        let mut catalog = Catalog::default();
        let mut issues = Vec::new();
        project_parts(&mut catalog, &files, &mut budget, &mut |id, _| issues.push(id), &|| false).unwrap();
        assert_eq!(issues, [1]);
        assert_eq!(budget.bytes, 0);
        assert_eq!(catalog.entries.len(), 1);
        let entry = &catalog.entries[0];
        assert!(std::ptr::eq(entry.embedded.as_ref().unwrap().as_ref(), &gsm[..]));
        assert_eq!(source::load(entry).unwrap().by_role["2DSC"], "END");
        budget.bytes = metadata - 1;
        assert!(project_parts(&mut Catalog::default(), &files, &mut budget, &mut |_, _| {}, &|| false).is_err());
        assert!(budget.exhausted);
    }

    #[test]
    fn placement_groups_distinguish_the_jambs_and_switch_only_when_read() {
        let key = |enabled, width, word: &str| {
            let opening = serde_json::from_value(json!({"kind":"window","built_in_reveal":{
                "enabled":enabled, "head_mm":60, "sill_mm":0, "left_mm":width, "right_mm":30
            }}))
            .unwrap();
            let own = Placement { ids: vec![1], opening, is_opening: true };
            own.wall(&source::Scripts::default(), &[word.into()].into(), true, &BTreeMap::new())
        };
        assert_ne!(key(false, 30, "wido_reveal_on"), key(true, 30, "wido_reveal_on"));
        assert_ne!(key(true, 25, "wido_left_jamb"), key(true, 30, "wido_left_jamb"));
        assert_eq!(key(true, 25, "wido_right_jamb"), key(true, 30, "wido_right_jamb"));
        assert_ne!(key(false, 25, "wido_right_jamb"), key(true, 30, "wido_right_jamb"));
        assert_eq!(key(false, 25, "wido_left_jamb"), key(false, 30, "wido_left_jamb"));
    }

    #[test]
    fn placement_table_cache_accounts_for_payloads_and_never_weakens_validation() {
        let part = Part::default();
        let mut defaults = source::Scripts::default();
        defaults.constant("array:labels".into(), "1".into()).unwrap();
        defaults.constant("string:labels[1]".into(), "x".repeat(4096)).unwrap();
        let mut room = retained(&defaults);
        assert!(room >= 4096);
        let empty = [0; 16];
        let new = || Table { bytes: &empty, walls: Vec::new(), kept: None, sizes_mm: BTreeMap::new(), charge: 0 };
        let mut saved = new();
        let first = saved.read(&part, &defaults, &mut room).unwrap();
        assert_eq!(room, 0);
        assert!(Rc::ptr_eq(&first, &saved.read(&part, &defaults, &mut room).unwrap()));
        let mut streamed = new();
        let other = streamed.read(&part, &defaults, &mut room).unwrap();
        assert_eq!(first.constants, other.constants);
        assert!(streamed.kept.is_none());
        let mut bad = Table { bytes: &[1; 16], ..new() };
        assert!(bad.read(&part, &defaults, &mut room).is_none());
        assert!(bad.kept.is_none());
    }

    #[test]
    fn placement_tables_preserve_the_most_common_defaults_without_a_cache() {
        convert::worker()
            .spawn(|| {
                let entry = Entry {
                    path: "Panel.gsm".into(),
                    part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
                    ..Entry::default()
                };
                let table = |length: f64| {
                    let mut bytes = vec![0; 16 + 72];
                    bytes[0] = 1;
                    let record = &mut bytes[16..];
                    record[0] = 2;
                    record[16..24].copy_from_slice(&length.to_le_bytes());
                    record[24..29].copy_from_slice(b"reach");
                    (bytes, Value::Null)
                };
                let tables = TablesById::from([
                    (1, table(0.9)),
                    (2, table(1.3)),
                    (3, table(1.3)),
                    (4, table(1.7)),
                    (5, (vec![1], Value::Null)),
                    (6, (table(0.9).0, json!({"unexpected":1}))),
                ]);
                let mut defaults = source::Scripts::default();
                defaults.scalar("reach", "length", 500.).unwrap();
                defaults.by_role.insert("3DSC".into(), "block reach,1,1".into());
                defaults.by_role.insert("2DSC".into(), "line2 0,0,reach,0".into());
                let workers = Arc::new(Workers::default());
                let read = |room| variants(&Catalog::default(), &entry, &tables, &workers, defaults.clone(), room);
                let kept = read(KEEP_TABLES);
                assert_eq!(workers.done.load(Ordering::Relaxed), tables.len());
                assert!(workers.steps.load(Ordering::Relaxed) > 0);
                assert_eq!(kept, read(0));
                assert_eq!(kept, read(retained(&defaults)));
                assert_eq!(kept.len(), 1);
                let (row, placed) = &kept[0];
                assert_eq!(placed.len(), 4);
                for (id, mm) in [(1u128, 900.), (2, 1300.), (3, 1300.), (4, 1700.)] {
                    assert_eq!(placed[&id]["Input_reach"].as_f64(), Some(mm));
                }
                let parameters = row["definition"]["parameters"].as_array().unwrap();
                assert!(parameters.iter().any(|p| p["name"] == "Input_reach" && p["value"].as_f64() == Some(1300.)));
                let tied = TablesById::from([(1, table(0.9)), (2, table(1.3))]);
                let expected = if tied[&1].0 < tied[&2].0 { 900. } else { 1300. };
                let result = variants(&Catalog::default(), &entry, &tied, &workers, defaults.clone(), 0);
                let parameters = result[0].0["definition"]["parameters"].as_array().unwrap();
                assert!(parameters.iter().any(|p| p["name"] == "Input_reach" && p["value"].as_f64() == Some(expected)));
                workers.stop.store(true, Ordering::Relaxed);
                assert!(read(0).is_empty());
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn placement_varying_measurement_reopens_both_views_and_preserves_its_domain() {
        convert::worker()
            .spawn(|| {
                let entry = Entry {
                    path: "Canopy.gsm".into(),
                    part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
                    ..Entry::default()
                };
                let source = |mm| {
                    let mut script = source::Scripts::default();
                    script.scalar("reach", "length", mm).unwrap();
                    // This setting varies too, but the selected configuration
                    // never draws the second arm.
                    script.scalar("spare", "length", mm / 2.).unwrap();
                    script.by_role.insert("3DSC".into(), "block reach,1,1".into());
                    script.by_role.insert("2DSC".into(), "if 0 then line2 0,0,spare,0\nline2 0,0,reach,0".into());
                    script.by_role.insert("VLSC".into(), "values 'reach' range [0.5, 2]".into());
                    script
                };
                let mut sections = convert::Sections::for_variants(2);
                let fixed = BTreeSet::from(["Input_reach".to_owned(), "Input_spare".to_owned()]);
                let (a, b) = (source(800.), source(1400.));
                differences(&a, &b, &mut sections.varying);
                let read = |script, held: &BTreeSet<String>, sections: &mut convert::Sections| {
                    convert::read_on_worker(&Catalog::default(), &entry, Some((script, Some(held))), sections)
                };
                let (first, _, held) = read(a, &fixed, &mut sections);
                let recovered = std::mem::take(&mut sections.recovered);
                assert_eq!(held, BTreeSet::from(["Input_spare".to_owned()]));
                assert_eq!(recovered, BTreeSet::from(["Input_reach".to_owned()]));
                let (second, _, _) = read(b, &held, &mut sections);
                let placed = |mm| BTreeMap::from([(1, BTreeMap::from([("Input_reach".into(), json!(mm))]))]);
                let a = shape(first.definition.as_ref(), &placed(800.), &recovered).unwrap();
                let mut b = shape(second.definition.as_ref(), &placed(1400.), &recovered).unwrap();
                assert_eq!(a, b);
                for key in ["forms", "symbols"] {
                    assert!(a[key].to_string().contains("Input_reach"));
                }
                assert_eq!(a["parameters"][0]["input"]["min"].as_f64(), Some(500.));
                assert_eq!(a["parameters"][0]["input"]["max"].as_f64(), Some(2000.));
                b["parameters"][0]["input"]["max"] = json!(1500.);
                assert_ne!(shape(Some(&a), &placed(800.), &recovered), shape(Some(&b), &placed(1400.), &recovered));
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn placement_programs_preserve_values_issues_and_the_chosen_controls() {
        convert::worker()
            .spawn(|| {
                let entry = Entry {
                    path: "Panel.gsm".into(),
                    part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
                    ..Entry::default()
                };
                let catalog = Catalog::default();
                let mut sections = convert::Sections::for_variants(2);
                let mut like = None;
                for length in [900., 1300.] {
                    let mut script = source::Scripts::default();
                    script.scalar("reach", "length", length).unwrap();
                    script.by_role.insert("3DSC".into(), "block reach,1,1".into());
                    script.by_role.insert("2DSC".into(), "line_type 9\nline2 0,0,reach,0".into());
                    let read = |cache: &mut convert::Sections| {
                        convert::read_on_worker(&catalog, &entry, Some((script.clone(), like.as_ref())), cache)
                    };
                    let warm = read(&mut sections);
                    let cold = read(&mut convert::Sections::default());
                    assert_eq!(json!(warm), json!(cold));
                    let definition = warm.0.definition.unwrap();
                    let values = definition["parameters"].as_array().unwrap();
                    assert!(values.iter().any(|p| p["name"] == "Input_reach" && p["value"].as_f64() == Some(length)));
                    assert!(warm.0.issues.iter().any(|issue| issue.contains("line_type")));
                    like = Some(warm.2);
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn part_material_placed_indices_follow_their_own_table_and_not_a_matching_value() {
        let own = Placement { ids: vec![1], opening: None, is_opening: false };
        let mut scripts = source::Scripts::default();
        scripts.constants.insert("panel[4][3]".into(), "17".into());
        scripts.constants.insert("panel[4]".into(), "12".into());
        scripts.constants.insert("ac_coat".into(), "61".into());
        let index = |name| own.input(&scripts, name, source::MATERIAL).unwrap();
        assert_eq!(index("Input_Surface_12"), json!(12));
        assert_eq!(index("Input_Cell_4_3_panel"), json!(17));
        assert_eq!(index("Input_Cell_4_0_panel"), json!(12));
        assert_eq!(index("Input_ac_coat"), json!(61));
    }

    #[test]
    fn a_list_a_placement_is_not_on_holds_no_input() {
        let input = |name: &str, about: Value| json!({"name":name,"kind":"length","value":1.,"input":about});
        let mut definition = json!({"parameters":[
            input("on", json!({"id":"on","choices":[1.,2.],"choice_labels":{"und":["a","b"]}})),
            input("off", json!({"id":"off","labels":{"und":"Off"},"choices":[1.,2.],"choice_labels":{"und":["a","b"]}})),
            input("low", json!({"id":"low","min":2.})),
            json!({"name":"plain","value":1.}),
        ]});
        let values = |x: f64| ["on", "off", "low"].into_iter().zip([2., x, x]).map(|(name, x)| (name.to_owned(), json!(x))).collect();
        loosen(&mut definition, &BTreeMap::from([(1, values(2.)), (2, values(1.5))]));
        let about = |i: usize| definition["parameters"][i].get("input").cloned();
        assert_eq!(about(0).unwrap()["choices"], json!([1., 2.]));
        assert_eq!(about(1).unwrap(), json!({"id":"off","labels":{"und":"Off"}}));
        assert_eq!((about(2).unwrap(), about(3)), (json!({"id":"low"}), None));
    }
}
