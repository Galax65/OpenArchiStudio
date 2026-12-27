//! The parts a project places, translated with the values it placed them with. Placements that differ only in inputs share one
//! translation. Each value a script reads that is no input of it is the same in all that share it.
use super::*;
use serde_json::{Value, json};

/// A part's GUID and revision.
type Key = (String, String);
/// The table of parameters a project stores for each placement, and what it says of the wall of a door or a window.
pub type Tables = BTreeMap<Key, BTreeMap<u128, (Vec<u8>, Value)>>;
/// A translation, and the values of its inputs in each placement it is of.
pub type Placed = (Value, BTreeMap<u128, BTreeMap<String, Value>>);

/// A number a script reads by name, and the cells of its constants under that name.
type Read<'a> = (Option<&'a (&'static str, f64)>, Vec<(&'a String, &'a String)>);

/// How many translations one part may need.
const MOST: usize = 64;

/// What the object calls the part's own dimensions.
fn sizes(entry: &Entry) -> [(&'static str, &'static str); 3] {
    if entry.part.as_ref().is_some_and(Part::is_opening) {
        [("Width", "a"), ("Height", "b"), ("ObjectZ", "zzyzx")]
    } else {
        [("Width", "a"), ("Depth", "b"), ("Height", "zzyzx")]
    }
}

struct Placement {
    ids: Vec<u128>,
    entry: Entry,
    scripts: source::Scripts,
}

impl Placement {
    fn opening(&self) -> Option<&Opening> {
        self.entry.part.as_ref()?.opening.as_ref()
    }

    /// What scripts that read `words` make of the wall, apart from the object's own `inputs`.
    fn wall(&self, words: &BTreeSet<String>, live: bool, inputs: &BTreeMap<String, String>) -> Vec<Option<f64>> {
        let Some(o) = self.opening() else { return Vec::new() };
        let read = |names: &[&str], value: Option<f64>| value.filter(|_| names.iter().any(|name| words.contains(*name)));
        let number = |n: Option<u32>| n.map(f64::from);
        let mut values = vec![
            Some(f64::from(u8::from(o.assigned))),
            o.kind.as_ref().map(|kind| f64::from(u8::from(matches!(kind, OpeningKind::Window)))),
            o.reveal_side.map(|side| f64::from(u8::from(side))),
            read(convert::WALL_THICKNESS, o.wall_thickness_mm.filter(|_| !live)),
            read(convert::WALL_REVEAL, o.reveal_mm.filter(|_| !inputs.contains_key(convert::REVEAL))),
            convert::frame_depth(o, &self.scripts),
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
    fn value(&self, name: &str) -> Read<'_> {
        let cells = |start: String| self.scripts.constants.range(start.clone()..).take_while(move |(key, _)| key.starts_with(&start));
        let mut found: Vec<_> = [name.to_owned(), format!("string:{name}"), format!("array:{name}")]
            .iter()
            .filter_map(|key| self.scripts.constants.get_key_value(key))
            .collect();
        found.extend(cells(format!("{name}[")).chain(cells(format!("string:{name}["))));
        (self.scripts.fields.get(name), found)
    }

    /// The value of input `name` of `kind`, as the object takes it. A material, a line style or a pattern is its number in the project.
    fn input(&self, name: &str, kind: &str) -> Option<Value> {
        if name == convert::REVEAL
            && let Some(opening) = self.opening()
        {
            return Some(json!(opening.reveal_mm.unwrap_or(0.)));
        }
        let own =
            sizes(&self.entry).iter().find(|(input, _)| *input == name).map(|(_, own)| *own).or_else(|| name.strip_prefix("Input_"))?;
        if kind == "text" {
            return self.scripts.constants.get(&format!("string:{own}")).map(|s| json!(s));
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
                    return self.scripts.constants.get(&key)?.parse::<u32>().ok().map(Value::from);
                }
            }
            return self.scripts.constants.get(own)?.parse::<u32>().ok().map(Value::from);
        }
        if self.scripts.pens.contains(own) {
            return self.scripts.constants.get(own)?.parse::<i64>().ok().map(Value::from);
        }
        let x = self.scripts.fields.get(own)?.1;
        Some(match kind {
            "yesno" => json!(x != 0.),
            "integer" => json!(x as i64),
            _ => json!(x),
        })
    }
}

/// Index project files using the same GSM reader and metadata budget as external
/// sources. A project can carry macros that never appear in the placement table.
fn project_parts(
    catalog: &mut Catalog,
    files: &[(u128, String, &[u8])],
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
            if other.embedded.as_deref() == Some(*data) {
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
            budget.take(data.len())?;
            entry.embedded = Some(std::sync::Arc::from(*data));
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
    let lower = |(guid, revision): &Key| (guid.to_ascii_lowercase(), revision.to_ascii_lowercase());
    let ids = tables.keys().map(|key| lower(key).0).collect();
    let paths: Vec<_> = paths.iter().filter(|p| p.exists()).map(PathBuf::as_path).collect();
    if tables.is_empty() || paths.is_empty() && project.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut budget = Budget { bytes: MAX_INPUT, refs: 0, items: 0, exhausted: false };
    let mut catalog = inspect_budgeted(&paths, cancelled, Catalog { selection: Some(ids), ..Default::default() }, &mut budget)?;
    project_parts(&mut catalog, project, &mut budget, partial, cancelled)?;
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
    let (next, stop) = (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicBool::new(false));
    let made = std::sync::Mutex::new(BTreeMap::new());
    let step = || {
        while !stop.load(std::sync::atomic::Ordering::Relaxed)
            && let Some((key, entry, table)) = work.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
        {
            let own = versions(&catalog, entry, table, &stop);
            if let Ok(mut made) = made.lock() {
                made.insert((*key).clone(), own);
            }
        }
    };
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
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Ok(())
    })?;
    if cancelled() {
        return Err("cancelled".into());
    }
    made.into_inner().map_err(|_| "a part could not be read".into())
}

/// What holds an input to some values only.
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

/// A translation without the defaults its placements all have values for, nor what holds them to some values.
fn shape(definition: Option<&Value>, placed: &BTreeMap<u128, BTreeMap<String, Value>>) -> Option<Value> {
    let mut shape = definition?.clone();
    for input in shape["parameters"].as_array_mut().into_iter().flatten() {
        if let Some(about) = input.get_mut("input").and_then(Value::as_object_mut) {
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

fn versions(
    catalog: &Catalog,
    entry: &Entry,
    tables: &BTreeMap<u128, (Vec<u8>, Value)>,
    stop: &std::sync::atomic::AtomicBool,
) -> Vec<Placed> {
    let mut same = BTreeMap::<(&[u8], String), Vec<u128>>::new();
    for (id, (table, wall)) in tables {
        same.entry((table, wall.to_string())).or_default().push(*id);
    }
    let Ok(scripts) = source::load(entry) else { return Vec::new() };
    let mut left: Vec<_> = same
        .into_iter()
        .filter_map(|((table, wall), ids)| {
            let mut own = Placement { ids, entry: entry.clone(), scripts: scripts.clone() };
            let part = own.entry.part.as_mut()?;
            binary::placed(table, part, &mut own.scripts).ok()?;
            part.opening = serde_json::from_str(&wall).ok()?;
            if let Some(opening) = &mut part.opening {
                opening.assigned = !own.ids.is_empty() && own.ids.iter().all(|id| *id != 0);
                for (name, size) in [("A", opening.width_mm), ("B", opening.height_mm)] {
                    part.sizes_mm.extend(size.filter(|mm| mm.is_finite() && *mm > 0.).map(|mm| (name.to_owned(), mm)));
                }
            }
            Some(own)
        })
        .collect();
    // The commonest first, for its values are the object's own.
    left.sort_by_key(|own| std::cmp::Reverse(own.ids.len()));
    let mut made: Vec<Placed> = Vec::new();
    let mut shapes = Vec::new();
    let mut like = None;
    let mut sections = convert::Sections::for_variants(left.len());
    while !left.is_empty() && made.len() < MOST && !stop.load(std::sync::atomic::Ordering::Relaxed) {
        let first = left.remove(0);
        let given = Some((first.scripts.clone(), like.as_ref()));
        let (result, words, held) = convert::read_on_worker(catalog, &first.entry, given, &mut sections);
        let inputs: BTreeMap<String, String> = result
            .definition
            .iter()
            .flat_map(|d| d["parameters"].as_array().into_iter().flatten())
            .filter(|p| p["formula"].is_null())
            .filter_map(|p| Some((p["name"].as_str()?.to_owned(), p["kind"].as_str().unwrap_or("length").to_owned())))
            .collect();
        let sizes = sizes(entry);
        let given = |name: &str| {
            sizes
                .iter()
                .find(|(_, own)| *own == name)
                .map_or_else(|| inputs.contains_key(&format!("Input_{name}")), |(input, _)| inputs.contains_key(*input))
        };
        // A displayed string may also have selected a macro or a branch. Keep those
        // placements distinct even though the label itself now reads an input.
        let fixed: Vec<_> = first
            .scripts
            .names
            .iter()
            .filter(|name| {
                words.contains(*name) && (!given(name) || inputs.get(&format!("Input_{name}")).is_some_and(|kind| kind == "text"))
            })
            .cloned()
            .collect();
        // The wall's thickness goes on into the object's formulas, or the scripts needed it.
        let live = result.definition.as_ref().is_some_and(|d| d["locals"][0]["formula"] == "Wall Thickness");
        let wall = first.wall(&words, live, &inputs);
        // A script may draw nothing where a pen is none.
        let none = |own: &Placement, name: &String| own.scripts.constants.get(name).is_none_or(|pen| pen == "0");
        let pens: Vec<_> = first.scripts.pens.iter().filter(|name| words.contains(*name) && given(name)).cloned().collect();
        let alike = |own: &Placement| {
            fixed.iter().all(|name| own.value(name) == first.value(name))
                && pens.iter().all(|name| none(own, name) == none(&first, name))
                && own.wall(&words, live, &inputs) == wall
        };
        let (same, others) = left.into_iter().partition::<Vec<_>, _>(alike);
        left = others;
        let mut placed = BTreeMap::new();
        for own in std::iter::once(&first).chain(&same) {
            let values: BTreeMap<_, _> = inputs.iter().filter_map(|(name, kind)| Some((name.clone(), own.input(name, kind)?))).collect();
            placed.extend(own.ids.iter().map(|id| (*id, values.clone())));
        }
        // Whether all of its scripts is in it, or a part of them only.
        let whole = result.definition.is_some()
            && result.features["plan"]["omitted"].is_null()
            && ["plan", "model"].iter().all(|part| result.features[part]["interrupted"].is_null());
        if whole {
            like = Some(held);
        }
        // The scripts may come another way to what is drawn already.
        let tiles = &result.features["surface_tiles"];
        let shape = (whole, shape(result.definition.as_ref(), &placed), tiles.clone());
        if let Some(i) = shapes.iter().position(|known| *known == shape) {
            made[i].1.extend(placed);
            continue;
        }
        shapes.push(shape);
        let mut row = json!({"path":result.path,"whole":whole,"issues":result.issues,"definition":result.definition});
        if whole && !tiles.is_null() {
            row["surface_tiles"] = tiles.clone();
        }
        made.push((row, placed));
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
    fn placement_groups_distinguish_the_jambs_and_switch_only_when_read() {
        let key = |enabled, width, word: &str| {
            let opening = serde_json::from_value(json!({"kind":"window","built_in_reveal":{
                "enabled":enabled, "head_mm":60, "sill_mm":0, "left_mm":width, "right_mm":30
            }}))
            .unwrap();
            let entry = Entry { part: Some(Part { opening, ..Part::default() }), ..Entry::default() };
            let own = Placement { ids: vec![1], entry, scripts: source::Scripts::default() };
            own.wall(&[word.into()].into(), true, &BTreeMap::new())
        };
        assert_ne!(key(false, 30, "wido_reveal_on"), key(true, 30, "wido_reveal_on"));
        assert_ne!(key(true, 25, "wido_left_jamb"), key(true, 30, "wido_left_jamb"));
        assert_eq!(key(false, 25, "wido_right_jamb"), key(true, 30, "wido_right_jamb"));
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
        let mut own = Placement { ids: vec![1], entry: Entry::default(), scripts: source::Scripts::default() };
        own.scripts.constants.insert("panel[4][3]".into(), "17".into());
        own.scripts.constants.insert("panel[4]".into(), "12".into());
        own.scripts.constants.insert("ac_coat".into(), "61".into());
        let index = |name| own.input(name, source::MATERIAL).unwrap();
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
