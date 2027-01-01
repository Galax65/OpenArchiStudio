//! Library object commands. All changes use the same placement, type and
//! modification paths as the editor, under the calling Session transaction.

use super::*;
use crate::object::Category;
use crate::object::ObjectDefinition;
use crate::object::Parameter;
use crate::object::grips::Jamb;
use serde::Deserialize;

pub mod packages;

/// Build a disposable object preview with one selectable element per part. Place them
/// using the regular component rules, then sync and validate once. No undo history
/// or intermediate copies of the growing scratch project are needed.
pub fn with_preview_parts(
    model: Model,
    definitions: impl IntoIterator<Item = (String, ObjectDefinition)>,
    mut placement: Value,
) -> Result<(Model, Vec<Id>), String> {
    let mut scratch = Session::new();
    scratch.model = std::sync::Arc::new(model);
    let mut ids = Vec::new();
    if !placement.is_object() {
        return Err("expected an object placement".into());
    }
    for (name, definition) in definitions {
        placement["object"] = json!(name);
        scratch.model_mut().objects.insert(name, definition);
        let made = work_plane::component(&mut scratch, &placement)?;
        ids.push(made["id"].as_u64().ok_or("missing preview component")?);
    }
    let mut model = std::sync::Arc::unwrap_or_clone(scratch.model);
    model.sync_library();
    model.check()?;
    Ok((model, ids))
}

struct Target<'a> {
    id: Option<Id>,
    key: &'a str,
    object: &'a ObjectDefinition,
    variant: &'a str,
    placement: Option<&'a Element>,
}

impl<'a> Target<'a> {
    fn resolve(c: &str, m: &'a Model, p: &Value) -> Result<Self, String> {
        let id = p.get("id").map(|v| element_id(c, m, v)).transpose()?;
        let placement = id.and_then(|id| m.elements.get(id));
        if id.is_some()
            && !matches!(placement, Some(Element::Component(_) | Element::Door(_) | Element::Window(_) | Element::Annotation(_)))
        {
            return Err(bad(c, "select a placed object"));
        }
        let current = placement.and_then(Element::object_ref);
        let key = if let Some(name) = string(c, p, "object")? {
            m.library_key(&name)?.ok_or_else(|| bad(c, format!("unknown object `{name}`")))?
        } else {
            current.map(|x| x.0).ok_or_else(|| bad(c, "specify an object or a placement id"))?
        };
        let object = m.objects.get(key).ok_or_else(|| bad(c, "missing definition"))?;
        if let Some(e) = placement {
            let compatible = match e {
                Element::Window(_) => object.category == Category::Window,
                Element::Door(_) => object.category == Category::Door,
                Element::Annotation(x) => m.objects.get(&x.object).is_some_and(|old| old.category == object.category),
                Element::Component(x) => {
                    x.object == *key
                        || (x.adaptive.is_none() && !object.category.hosted() && !object.is_paper() && object.adaptive.is_none())
                }
                _ => false,
            };
            if !compatible {
                return Err(bad(c, "the replacement needs a different placement"));
            }
        }
        let requested = string(c, p, "variant")?;
        let variant = match requested.as_deref().or_else(|| current.filter(|(k, _)| *k == key).map(|x| x.1)) {
            Some(name) => object.types.get_key_value(name).ok_or_else(|| bad(c, format!("unknown variant `{name}`")))?.0,
            None => object.types.keys().next().ok_or_else(|| bad(c, "no variants"))?,
        };
        Ok(Self { id, key, object, variant, placement })
    }

    fn same(&self) -> bool {
        self.placement.and_then(Element::object_ref) == Some((self.key, self.variant))
    }

    fn local(&self) -> BTreeMap<String, Value> {
        let Some(params) = self.placement.filter(|_| self.same()).and_then(Element::params) else { return BTreeMap::new() };
        self.fields().filter_map(|a| Some((a.name.clone(), params.get(&a.name)?.clone()))).collect()
    }

    fn fields(&self) -> impl Iterator<Item = &crate::object::Parameter> {
        self.object.variant_inputs().chain(self.object.parameters.iter().filter(|a| a.instance && !a.reporting && a.formula.is_none()))
    }

    fn field(&self, key: &str) -> Option<&Parameter> {
        self.fields().find(|p| p.name == key || p.input.as_ref().is_some_and(|i| i.id == key))
    }

    /// A shared parameter is identified by its GUID even when the displayed names differ.
    /// Never reuse a value for a different shared definition with the same spelling.
    fn replacement_field(&self, source: &Parameter) -> Option<&Parameter> {
        let compatible =
            |q: &&Parameter| q.instance == source.instance && q.kind == source.kind && q.of == source.of && q.shared == source.shared;
        let mut candidates = self.fields().filter(compatible);
        if source.shared.is_some() {
            return candidates.next();
        }
        if let Some(input) = &source.input {
            if let Some(field) = self.fields().filter(compatible).find(|q| q.input.as_ref().is_some_and(|i| i.id == input.id)) {
                return Some(field);
            }
            if input.role.is_some() {
                let mut same_role = self.fields().filter(compatible).filter(|q| q.input.as_ref().is_some_and(|i| i.role == input.role));
                if let Some(field) = same_role.next()
                    && same_role.next().is_none()
                {
                    return Some(field);
                }
            }
        }
        candidates.find(|q| q.name == source.name)
    }

    fn inputs(&self, c: &str, p: &Value) -> Result<BTreeMap<String, Value>, String> {
        let Some(values) = p.get("values") else { return Ok(BTreeMap::new()) };
        let values = values.as_object().ok_or_else(|| bad(c, "values must be an object"))?;
        let mut edits = BTreeMap::new();
        for (key, value) in values {
            let input = self.field(key).ok_or_else(|| bad(c, format!("unknown or read-only input `{key}`")))?;
            let variant_edit = p.get("save_as").is_some_and(Value::is_string) || p["shared"] == true;
            if input.instance && variant_edit {
                return Err(bad(c, format!("{} is specific to one placement", input.name)));
            }
            if !input.instance && !variant_edit && (self.object.is_paper() || self.object.adaptive.is_some()) {
                return Err(bad(c, format!("edit {} in the linked variant or save a new variant", input.name)));
            }
            if edits.insert(input.name.clone(), value.clone()).is_some() {
                return Err(bad(c, format!("duplicate input {key}")));
            }
        }
        let local = if p["shared"] == true { BTreeMap::new() } else { self.local() };
        self.object.check_input_edits(self.variant, &local, &edits).map_err(|why| bad(c, why))?;
        Ok(edits)
    }
}

pub(super) fn compose(s: &mut Session, p: &Value) -> R {
    let c = "object_compose";
    only(c, p, &["ids", "name"])?;
    let name = string(c, p, "name")?.ok_or("missing object name")?;
    let ids = p["ids"]
        .as_array()
        .filter(|v| v.len() <= crate::object::nested::MAX_NESTED_INSTANCES)
        .ok_or("select up to 256 components")?
        .iter()
        .map(|id| element_id(c, &s.model, id))
        .collect::<Result<Vec<_>, _>>()?;
    let mut definition = json!(s.model.object_from_selection(&ids)?);
    definition["name"] = json!(name);
    load(s, &json!({"objects":[definition]}))
}

pub(super) fn info(s: &mut Session, p: &Value) -> R {
    let c = "object_info";
    only(c, p, &["object", "variant", "id", "source"])?;
    let t = Target::resolve(c, &s.model, p)?;
    let (linked, overridden) = s.model.variant_impact(t.key, t.variant);
    let set = &t.object.types[t.variant];
    let local = t.local();
    let states = t
        .placement
        .filter(|_| t.same())
        .and_then(|e| s.model.placement_input_states(e))
        .unwrap_or_else(|| t.object.input_states(t.variant, &local));
    let inputs: Vec<_> = t
        .fields()
        .map(|a| {
            let mut field =
                json!({"name":a.name,"kind":a.kind,"individual":a.instance,"input":a.input,"default":set.get(&a.name).unwrap_or(&a.value)});
            let state = states.get(&a.name);
            let range = a.input_range(state);
            if let Some(min) = range.min {
                field["min"] = json!(min);
            }
            if let Some(max) = range.max {
                field["max"] = json!(max);
            }
            if let Some(state) = state {
                field["locked"] = json!(state.locked);
                field["hidden"] = json!(state.hidden);
                field["controls"] = json!(state.controls);
            }
            field
        })
        .collect();
    let clearance =
        t.id.and_then(|id| s.model.opening_clearance(id, 0., None, None)).map(|(width, other)| json!({"width_mm":width,"neighbour":other}));
    let grips = t.id.filter(|_| t.same()).map(|id| s.model.object_plan_grips(id)).unwrap_or_default();
    let mut result = json!({"object":t.key,"library_id":t.object.library_id,"variant":t.variant,"grips":grips,"variants":t.object.types.keys().collect::<Vec<_>>(),"clearance":clearance,
        "category":t.object.category,"adaptive":t.object.adaptive.is_some(),"inputs": inputs,"local":local,"linked":linked,"overridden":overridden});
    if let Some(id) = t.id.filter(|_| t.same() && !t.object.plan_points.is_empty()) {
        result["plan_points"] = json!(s.model.object_plan_points(id));
    }
    if let Some(source) = &t.object.library_source {
        result["library_source"] = json!(source);
    }
    if flag(c, p, "source")? {
        let id = t.id.ok_or("source values require a placement id")?;
        result["source"]=s.model.source_parameters(id).map_or(Value::Null,|(origin,fields)|{
            let table=|row:&crate::object::source::TableRef|s.model.source_inputs.tables.get(&row.data);
            json!({"origin":origin,"fields":fields,"current":origin.current.as_ref().and_then(table),"program":origin.program.as_ref().and_then(table)})
        });
    }
    Ok(result)
}

fn identify(s: &mut Session, key: &str) -> Result<(), String> {
    if s.model.objects.get(key).is_some_and(|f| f.library_id.is_empty()) {
        let g = s.model.library.guid(&LibKind::Object, key).ok_or_else(|| "missing project object GUID".to_owned())?;
        edit_definition(s, &json!({"name":key,"library_id":format!("project.{g}")}))?;
    }
    Ok(())
}

pub(super) fn place(s: &mut Session, p: &Value) -> R {
    let c = "object_place";
    let mut args = p.as_object().cloned().ok_or_else(|| bad(c, "expected placement settings"))?;
    if ["id", "family", "type", "params"].iter().any(|k| args.contains_key(*k)) {
        return Err(bad(c, "use object, variant and values for a new placement"));
    }
    let t = Target::resolve(c, &s.model, p)?;
    let category = t.object.category;
    if category == Category::TitleBlock {
        only(c, p, &["object", "variant", "sheet", "fit"])?;
        let sheet = p.get("sheet").filter(|s| !s.is_null()).ok_or("choose a sheet for the title block")?;
        let choice = TitleChoice::Named(t.key.to_owned(), string(c, p, "variant")?);
        return place_title_block(s, c, sheet, choice, optional_flag(c, p, "fit")?.unwrap_or(true));
    }
    let adaptive = t.object.adaptive.is_some();
    if category.hosted() {
        only(
            c,
            p,
            &[
                "object",
                "variant",
                "values",
                "at",
                "wall",
                "offset",
                "level",
                "sill",
                "sill_anchor",
                "frame_offset",
                "mark",
                "flip_facing",
                "flip_hand",
                "slanted",
                "surround",
                "plan_pen",
                "model_fill",
                "plan_view",
                "model_view",
            ],
        )?;
    }
    let values = t.inputs(c, p)?;
    let key = t.key.to_owned();
    args.insert("object".to_owned(), json!(key));
    args.insert("variant".to_owned(), json!(t.variant));
    args.insert("values".to_owned(), json!(values));
    if !values.is_empty() {
        identify(s, &key)?;
    }
    let args = Value::Object(args);
    if adaptive && args.get("adaptive").is_some() {
        let placed = adaptive_place(s, &json!({"object":key,"variant":args["variant"],"placements":[args]}))?;
        return Ok(json!({"id":placed["ids"][0]}));
    }
    match category {
        Category::Annotation => annotation(s, &args),
        Category::Door => door(s, &args),
        Category::Window => window(s, &args),
        _ => work_plane::component(s, &args),
    }
}

pub(super) fn edit_object(s: &mut Session, p: &Value) -> R {
    edit(s, p, None)
}

// Keep one modify operation for identical placement patches. Two placements
// with different overrides must still be independently matched and validated.
type Batches = BTreeMap<String, (Value, Vec<Id>)>;

fn edit(s: &mut Session, p: &Value, batches: Option<(&mut Batches, &[Id])>) -> R {
    let c = "object_edit";
    only(c, p, &["object", "variant", "id", "values", "shared", "save_as", "reset", "jamb", "keep_head"])?;
    let t = Target::resolve(c, &s.model, p)?;
    let edits = t.inputs(c, p)?;
    let shared = flag(c, p, "shared")?;
    let reset = flag(c, p, "reset")?;
    let save = string(c, p, "save_as")?.map(|n| n.trim().to_owned());
    // Apply the size and position together. A temporary resize about the
    // centre or from the sill can intersect a neighbour on the fixed side.
    let keep_head = flag(c, p, "keep_head")?;
    let shift = if p.get("jamb").is_some() || keep_head {
        let (Some(id), Some(Element::Door(o) | Element::Window(o))) = (t.id, t.placement) else {
            return Err(bad(c, "jamb or keep_head requires a placed door or window"));
        };
        if !t.same() || shared || reset || save.is_some() || edits.len() != 1 {
            return Err(bad(c, "change only one local dimension of the current opening"));
        }
        let (grip, field, origin, factor) = if let Some(side) = p.get("jamb") {
            if keep_head {
                return Err(bad(c, "choose either jamb or keep_head"));
            }
            let sign = Jamb::deserialize(side).map_err(|_| bad(c, "jamb must be start or end along the wall"))?.sign();
            let grip = s.model.opening_jamb_grip(id, sign).ok_or_else(|| bad(c, "this jamb cannot be dragged"))?;
            (grip, "offset", o.offset, sign / 2.)
        } else {
            let grip = s.model.opening_grip(id, crate::object::InputRole::Height).ok_or_else(|| bad(c, "this sill cannot be dragged"))?;
            (grip, "sill", o.sill, -1.)
        };
        let input = t.field(&grip.input).ok_or_else(|| bad(c, "missing opening dimension input"))?;
        let value = edits
            .get(&input.name)
            .ok_or_else(|| bad(c, if keep_head { "keep_head requires the height input" } else { "jamb requires the width input" }))?;
        let value = if value.is_null() { t.object.types[t.variant].get(&input.name).unwrap_or(&input.value) } else { value };
        let size = value
            .as_f64()
            .filter(|v| (grip.min..=grip.max).contains(v))
            .ok_or_else(|| bad(c, "size outside the available opening range"))?;
        Some((field, origin + factor * (size - grip.value)))
    } else {
        None
    };
    if let Some(name) = &save
        && (shared || name.is_empty() || t.object.types.contains_key(name))
    {
        return Err(bad(c, "give a new, non-empty variant name without shared"));
    }
    if shared && reset {
        return Err(bad(c, "reset applies only to local inputs"));
    }
    if t.id.is_none() && (!shared && save.is_none() || p.get("variant").is_none()) {
        return Err(bad(c, "without a placement specify a variant and use shared or save_as"));
    }
    let key = t.key.to_owned();
    let source = t.variant.to_owned();
    let variant = save.as_ref().unwrap_or(&source).clone();
    let same = t.same();
    let id = t.id;
    let mut patch = BTreeMap::new();
    if let Some(e) = t.placement
        && let Some((old, _)) = e.object_ref()
        && let Some(old_object) = s.model.objects.get(old)
        && let Some(params) = e.params()
    {
        for a in &old_object.parameters {
            if !params.contains_key(&a.name) {
                continue;
            }
            if a.instance {
                if old != key && t.replacement_field(a).is_none_or(|b| b.name != a.name) {
                    patch.insert(a.name.clone(), Value::Null);
                }
            } else if !same || reset || save.is_some() {
                patch.insert(a.name.clone(), Value::Null);
            }
        }
    }
    if shared || save.is_some() {
        let mut set = t.object.types[&source].clone();
        if save.is_some() && !reset {
            set.extend(t.local().into_iter().filter(|(k, _)| t.object.variant_inputs().any(|a| a.name == *k)));
        }
        for (name, value) in edits {
            if value.is_null() {
                if shared {
                    set.insert(name, Value::Null);
                } else if let Some(base) = t.object.types[&source].get(&name) {
                    set.insert(name, base.clone());
                } else {
                    set.remove(&name);
                }
            } else {
                set.insert(name, value);
            }
        }
        edit_definition(s, &json!({"name":key,"types":{variant.clone():set}}))?;
        if save.is_some() {
            crate::parameters::type_parameter(s, &json!({"object":key,"variant":source,"copy_to":variant}))?;
        }
    } else {
        for a in t.fields() {
            if let Some(value) = edits.get(&a.name) {
                let base = t.object.types[&source].get(&a.name).unwrap_or(&a.value);
                let inherits = value == base || (value.is_number() && value.as_f64() == base.as_f64());
                patch.insert(a.name.clone(), if inherits { Value::Null } else { value.clone() });
            }
        }
        if patch.values().any(|v| !v.is_null()) {
            identify(s, &key)?;
        }
    }
    if let Some(id) = id {
        let mut change = json!({});
        if let Some((field, position)) = shift {
            change[field] = json!(position);
        }
        if !same || save.is_some() {
            change["object"] = json!(key);
            change["variant"] = json!(variant);
        }
        if !patch.is_empty() {
            change["values"] = json!(patch);
        }
        if !same || save.is_some() || !patch.is_empty() {
            if let Some((batches, ids)) = batches {
                batches.entry(change.to_string()).or_insert_with(|| (change, Vec::new())).1.extend_from_slice(ids);
            } else {
                change["id"] = json!(id);
                modify(s, &change)?;
            }
        }
    }
    Ok(json!({"id":id,"object":key,"variant":variant,"shared":shared}))
}

/// Reading and committing are separate so a desktop preview never modifies the project.
fn read(s: &Session, p: &Value) -> R {
    let mut report = if let Some(collection) = p.get("collection") {
        if collection != "starter" || p.get("paths").is_some() || p.get("settings").is_some() {
            return Err("choose either the starter collection or paths".into());
        }
        crate::files::starter_collection(&s.model)?
    } else {
        let paths: Vec<PathBuf> = serde_json::from_value(p["paths"].clone()).map_err(|_| "paths must be an array of files or folders")?;
        let reader = s.object_reader.ok_or("no library reader installed")?;
        reader(&paths, &p["settings"], &|| false)?
    };
    let mut totals = BTreeMap::new();
    let materials = report.get_mut("materials").map(Value::take).unwrap_or_default();
    let entries = report["entries"].as_array_mut().ok_or("missing entries")?;
    crate::files::check_library_entries(&s.model, entries, &materials, None, |row, validation| {
        if let Some(result) = validation {
            match result {
                Ok(object) => {
                    if let Some((name, old)) =
                        s.model.objects.iter().find(|(k, f)| {
                            (!object.library_id.is_empty() && object.library_id == f.library_id) || row["name"] == k.as_str()
                        })
                    {
                        row["existing"] = json!(name);
                        row["changed"] = json!(!old.same_object_content(&object));
                        row["added_variants"] = json!(object.types.keys().filter(|v| !old.types.contains_key(*v)).collect::<Vec<_>>());
                        row["project_only_variants"] =
                            json!(old.types.keys().filter(|v| !object.types.contains_key(*v)).collect::<Vec<_>>());
                        row["placements"] =
                            json!(s.model.elements.values().filter(|e| e.object_ref().is_some_and(|(key, _)| key == name)).count());
                    }
                }
                Err(problem) => {
                    row["status"] = json!("unsupported");
                    row.as_object_mut().ok_or("invalid preview")?.remove("definition");
                    row["issues"].as_array_mut().ok_or("missing issues")?.push(json!(problem));
                }
            }
        }
        *totals.entry(row["status"].as_str().unwrap_or_default().to_owned()).or_insert(0usize) += 1;
        Ok(())
    })?;
    report["totals"] = json!(totals);
    if report.get("project").is_some() {
        // Coverage is measured after native validation. The number already
        // placed in the destination can differ from the source PLN count.
        let mut counts = BTreeMap::<String, u64>::new();
        let mut initial = BTreeMap::<&str, u64>::new();
        for row in report["entries"].as_array().ok_or("missing entries")? {
            let n = row.get("source_placements").unwrap_or(&row["placements"]).as_u64().unwrap_or(0);
            *counts.entry(row["status"].as_str().unwrap_or("unsupported").to_owned()).or_default() += n;
            if n > 0
                && let Some(view) = row["features"].get("initial")
            {
                let key = match (view["pieces"] != 0, view["marks"] != 0) {
                    (true, true) => "both",
                    (true, false) => "model_only",
                    (false, true) => "plan_only",
                    (false, false) => "empty",
                };
                *initial.entry(key).or_default() += n;
            }
        }
        if !initial.is_empty() {
            report["project"]["initial"] = json!(initial);
        }
        for status in ["converted", "partial", "static", "unsupported"] {
            report["project"][status] = json!(counts.get(status).copied().unwrap_or(0));
        }
    }
    if !materials.is_null() {
        report["materials"] = materials;
    }
    Ok(report)
}

pub(super) fn scan(s: &mut Session, p: &Value) -> R {
    only("library_scan", p, &["paths", "collection", "settings", "details"])?;
    let details = flag("library_scan", p, "details")?;
    let mut report = read(s, p)?;
    if !details && let Some(map) = report.as_object_mut() {
        map.remove("materials");
    }
    if !details && let Some(entries) = report["entries"].as_array_mut() {
        for fields in entries.iter_mut().filter_map(Value::as_object_mut) {
            fields.remove("definition");
        }
    }
    Ok(report)
}

/// Parts read at a time: the definitions of a whole library are more than one preview holds.
const PARTS_AT_ONCE: usize = 48;

pub(super) fn import(s: &mut Session, p: &Value) -> R {
    let c = "library_import";
    only(c, p, &["paths", "collection", "settings", "allow_partial", "allow_static", "update", "select"])?;
    if p["settings"].get("index").is_some() {
        return Err(bad(c, "the index lists parts and brings none: name them in `guids`"));
    }
    let mut brought = Brought::default();
    match p["settings"]["guids"].as_array() {
        Some(ids) if ids.len() > PARTS_AT_ONCE && p.get("select").is_none() => {
            let mut some = p.clone();
            for ids in ids.chunks(PARTS_AT_ONCE) {
                some["settings"]["guids"] = json!(ids);
                brought.bring(s, &some)?;
            }
        }
        _ => brought.bring(s, p)?,
    }
    let Brought { chosen, loaded, kept, skipped, totals, .. } = brought;
    if let Some(first) = skipped.first().filter(|_| chosen > 0 && loaded.is_empty()) {
        return Err(bad(c, format!("no changes, {} skipped: {first}", skipped.len())));
    }
    if chosen == 0 {
        let reason = skipped.iter().find_map(|row| row["issues"][0].as_str()).unwrap_or("");
        return Err(bad(c, format!("no importable selection: {} {reason}", json!(totals))));
    }
    Ok(json!({"loaded":loaded,"kept":kept,"skipped":skipped,"totals":totals}))
}

/// What an import has done so far.
#[derive(Default)]
struct Brought {
    chosen: usize,
    loaded: Vec<String>,
    kept: Vec<String>,
    skipped: Vec<Value>,
    totals: BTreeMap<String, u64>,
    /// The objects met so far.
    seen: BTreeSet<String>,
}

impl Brought {
    fn bring(&mut self, s: &mut Session, p: &Value) -> Result<(), String> {
        let c = "library_import";
        let partial = flag(c, p, "allow_partial")?;
        let snapshots = flag(c, p, "allow_static")?;
        let update = flag(c, p, "update")?;
        let requested: Option<BTreeSet<String>> = p
            .get("select")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(|_| bad(c, "select must list relative input paths"))?;
        let report = read(s, p)?;
        let mut selected = Vec::new();
        let mut found = BTreeSet::new();
        for row in report["entries"].as_array().ok_or("missing entries")? {
            let path = row["path"].as_str().ok_or("missing source path")?;
            if requested.as_ref().is_some_and(|paths| !paths.contains(path)) {
                continue;
            }
            if requested.is_some() && !found.insert(path.to_owned()) {
                return Err(bad(c, format!("ambiguous path {path}")));
            }
            let status = row["status"].as_str().unwrap_or_default();
            if status == "converted" || (partial && status == "partial") || (snapshots && status == "static") {
                selected.push((path, &row["definition"]));
            } else if requested.is_some() {
                return Err(bad(c, format!("cannot import {path}: {status}, {}", row["issues"])));
            } else {
                self.skipped.push(json!({"path":path,"issues":row["issues"]}));
            }
        }
        if requested.as_ref().is_some_and(|paths| paths != &found) {
            return Err(bad(c, "one or more selected paths are missing"));
        }
        for (status, n) in report["totals"].as_object().into_iter().flatten() {
            *self.totals.entry(status.clone()).or_default() += n.as_u64().unwrap_or(0);
        }
        self.chosen += selected.len();
        self.take(s, &selected, &report["materials"], update, requested.is_none())
    }

    /// Bring in parts, each with what to call it in a report. With `skip`, one that fails leaves the project to the others.
    fn take(&mut self, s: &mut Session, parts: &[(&str, &Value)], materials: &Value, update: bool, skip: bool) -> Result<(), String> {
        for some in parts.chunks(PARTS_AT_ONCE) {
            // Together first: going back over one part takes a copy of the model.
            let (before, seen) = (std::sync::Arc::clone(&s.model), self.seen.clone());
            let done: Result<Vec<_>, _> = some.iter().map(|(_, part)| load_one(s, part, materials, update, &mut self.seen)).collect();
            match done {
                Ok(parts) => parts.into_iter().for_each(|part| self.count(part)),
                Err(e) if !skip => return Err(e),
                Err(_) => {
                    (s.model, self.seen) = (before, seen);
                    for (name, part) in some {
                        let before = std::sync::Arc::clone(&s.model);
                        match load_one(s, part, materials, update, &mut self.seen) {
                            Ok(part) => self.count(part),
                            Err(e) => {
                                s.model = before;
                                self.skipped.push(json!({"path":name,"issues":[e]}));
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn count(&mut self, part: Loaded) {
        match part {
            Loaded::New(name) => self.loaded.push(name),
            Loaded::Kept(name) => self.kept.push(name),
        }
    }
}

pub(super) fn load(s: &mut Session, p: &Value) -> R {
    let c = "object_load";
    only(c, p, &["objects", "update", "materials", "skip_failed"])?;
    let materials = p.get("materials").unwrap_or(&Value::Null);
    if !materials.is_null() && !materials.is_object() {
        return Err(bad(c, "materials must be an object"));
    }
    let update = flag(c, p, "update")?;
    let objects = p["objects"].as_array().filter(|v| !v.is_empty() && v.len() <= 10_000).ok_or("select 1 to 10000 objects")?;
    let skip = flag(c, p, "skip_failed")?;
    let parts: Vec<_> = objects.iter().map(|part| (part["name"].as_str().unwrap_or_default(), part)).collect();
    let mut brought = Brought::default();
    brought.take(s, &parts, materials, update, skip)?;
    let Brought { loaded, kept, skipped, .. } = brought;
    if let Some(first) = skipped.first().filter(|_| loaded.is_empty() && kept.is_empty()) {
        return Err(bad(c, format!("no changes, {} skipped: {first}", skipped.len())));
    }
    let mut done = json!({"loaded":loaded,"kept":kept});
    if skip {
        done["skipped"] = json!(skipped);
    }
    Ok(done)
}

/// A definition's object: brought in, or the one that stood there already.
enum Loaded {
    New(String),
    Kept(String),
}

/// Bring in one definition with the materials it names. `seen` holds the objects this command has met.
fn load_one(s: &mut Session, definition: &Value, materials: &Value, update: bool, seen: &mut BTreeSet<String>) -> Result<Loaded, String> {
    let c = "object_load";
    let definition = openarchistudio_oas::decode_inline(definition.clone()).map_err(|e| bad(c, e))?;
    let name = definition["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("missing object name")?.to_owned();
    let source_id = definition.get("library_id").and_then(Value::as_str).filter(|id| !id.is_empty());
    let known = source_id.and_then(|id| s.model.objects.iter().find(|(_, f)| f.library_id == id).map(|(key, _)| key.clone()));
    let target = known.unwrap_or_else(|| name.clone());
    if seen.contains(&target) {
        return Err(bad(c, format!("multiple definitions for {target}, select one revision")));
    }
    if let Some(old) = s.model.objects.get(&target) {
        if source_id.is_some_and(|id| id != old.library_id) || (source_id.is_none() && !old.library_id.is_empty()) {
            return Err(bad(c, format!("another object already uses the name {target}")));
        }
        if !update {
            seen.insert(target.clone());
            return Ok(Loaded::Kept(target));
        }
    }
    if let Some(materials) = materials.as_object() {
        let mut fields = definition.as_object().cloned().ok_or("invalid definition")?;
        fields.remove("name");
        let f: ObjectDefinition = serde_json::from_value(Value::Object(fields)).map_err(|e| bad(c, e))?;
        for key in f.materials().into_iter().collect::<BTreeSet<_>>() {
            let Some(data) = materials.get(key) else { continue };
            use crate::favorites::{Favorites, MaterialEntry};
            let entry: MaterialEntry = serde_json::from_value(data.clone()).map_err(|e| bad(c, e))?;
            if let Some(existing) = MaterialEntry::of(&s.model, key) {
                if existing != entry {
                    return Err(bad(c, format!("conflicting material {key}")));
                }
                continue;
            }
            let bundle = Favorites { materials: BTreeMap::from([(key.to_owned(), entry)]), ..Default::default() };
            bundle.check()?;
            let entry = &bundle.materials[key];
            let needed: BTreeSet<_> = entry.picture_ids().collect();
            for (id, picture) in &entry.images {
                if !needed.contains(id.as_str()) || s.model.images.get(id).is_some_and(|v| v != picture) {
                    return Err(bad(c, format!("unexpected or conflicting image {id}")));
                }
            }
            entry.bring_into(s.model_mut(), key)?;
            if s.model.materials.get(key) != Some(&entry.material) {
                return Err(bad(c, format!("material {key} needs a missing project parameter")));
            }
        }
    }
    let mut input = json!({"overwrite":if update {"version_and_values"}else{"no"}});
    input["definition"] = definition;
    // Strict definition loading strips action fields. There is no file access from here.
    let result = edit_definition_owned(s, input).map_err(|e| bad(c, format!("{name}: {e}")))?;
    // A refused candidate must not reserve its name when the batch retries
    // individual entries. Only objects that survived the transaction count.
    seen.insert(target);
    Ok(Loaded::New(result["name"].as_str().unwrap_or(&name).to_owned()))
}

pub(super) fn export(s: &mut Session, p: &Value) -> R {
    use crate::project_file;
    use openarchistudio_oas as oas;
    let c = "object_export";
    only(c, p, &["path", "objects", "license", "origin"])?;
    let path = PathBuf::from(string(c, p, "path")?.ok_or("provide an .oas or .oaslib path")?);
    let list = p["objects"].as_array().filter(|v| !v.is_empty() && v.len() <= oas::MAX_OBJECTS).ok_or("choose 1 to 10000 objects")?;
    let package = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case(crate::files::PACKAGE));
    if !package && (!crate::files::is_object(&path) || list.len() != 1) {
        return Err(bad(c, "use .oas for one definition or .oaslib for a collection"));
    }
    let mut defs = Vec::new();
    let mut catalogue = Vec::new();
    let mut seen = BTreeSet::new();
    let mut materials = BTreeMap::new();
    let mut left = oas::MAX_PACKAGE;
    for item in list {
        let query = item.as_str().ok_or("a name or permanent ID is required")?;
        let key = s.model.library_key(query)?.ok_or_else(|| bad(c, format!("unknown object {query}")))?;
        if !seen.insert(key) {
            return Err(bad(c, format!("duplicate object {key}")));
        }
        let record = packages::record(&s.model, key, &s.model.objects[key], package, || {
            let guid = s.model.library.guid(&LibKind::Object, key).ok_or("missing object GUID")?;
            Ok(format!("project.{guid}"))
        })
        .map_err(|e| bad(c, e))?;
        left = left.checked_sub(record.source.to_string().len()).ok_or("library too large")?;
        catalogue.push(record.item);
        materials.extend(record.materials);
        defs.push(record.source);
    }
    let bytes = if package {
        let manifest = json!({"oaslib":oas::PACKAGE_VERSION,"objects":catalogue,
            "origin":string(c,p,"origin")?,"license":string(c,p,"license")?});
        let objects = serde_json::to_vec(&defs).map_err(|e| bad(c, e))?;
        packages::archive(&manifest, &objects, &materials, oas::MAX_PACKAGE).map_err(|e| bad(c, e))?
    } else {
        let formatted = serde_json::to_vec_pretty(&defs[0]).map_err(|e| bad(c, e))?;
        if formatted.len() <= oas::MAX_PACKAGE {
            formatted
        } else {
            // The compact encoding already passed the same byte limit as the reader.
            serde_json::to_vec(&defs[0]).map_err(|e| bad(c, e))?
        }
    };
    project_file::write(&path, &bytes)?;
    Ok(json!({"path":path,"saved":catalogue[0]["name"],"objects":catalogue,"materials":materials.len(),"bytes":bytes.len()}))
}

/// Preview and apply use the same validated edit. A dry run works on a private
/// session, including host and opening checks, and never modifies the caller.
struct Replacement {
    from: String,
    edit: Value,
    missing: Vec<String>,
    ids: Vec<Id>,
}

pub(super) fn replace(s: &mut Session, p: &Value) -> R {
    let c = "object_replace";
    only(c, p, &["ids", "object", "variant", "apply", "allow_loss"])?;
    let commit = flag(c, p, "apply")?;
    let allow = flag(c, p, "allow_loss")?;
    let requested = string(c, p, "object")?;
    let variant = string(c, p, "variant")?;
    let ids = p["ids"].as_array().filter(|v| !v.is_empty() && v.len() <= 10_000).ok_or("choose 1 to 10000 placements")?;
    let mut groups = Vec::<Replacement>::new();
    let mut defaults = BTreeMap::new();
    let mut order = Vec::with_capacity(ids.len());
    let mut seen = BTreeSet::new();
    let mut lost = 0usize;
    for id in ids {
        let old = Target::resolve(c, &s.model, &json!({"id":id}))?;
        if old.object.is_paper() || old.object.adaptive.is_some() {
            return Err(bad(c, "the sheet or adaptive points must be preserved. Change the variant using object_edit"));
        }
        let source_id = old.id.ok_or("placement not found")?;
        if !seen.insert(source_id) {
            return Err(bad(c, "duplicate placement"));
        }
        // The requested destination is constant for this call (or determined by
        // the source definition). Only reuse a match when no placement values
        // can affect it. modify still checks every host and placement.
        let placement = old.placement.ok_or("placement not found")?;
        if placement.params().is_none_or(|p| p.is_empty()) {
            let key = (placement.category(), old.key, old.variant);
            let index = *defaults.entry(key).or_insert(groups.len());
            if let Some(group) = groups.get_mut(index) {
                lost += group.missing.len();
                group.ids.push(source_id);
                order.push((index, source_id));
                continue;
            }
        }
        let object = if let Some(key) = &requested {
            key.clone()
        } else {
            let guid = old
                .object
                .library_id
                .strip_prefix("pln.")
                .and_then(|v| v.split_once('.'))
                .map(|(guid, _)| guid)
                .filter(|s| Guid::parse(s).is_some())
                .ok_or_else(|| bad(c, format!("no PLN source for {id}, specify object")))?;
            format!("gsm.{guid}")
        };
        let mut change = json!({"id":source_id,"object":object});
        if let Some(name) = &variant {
            change["variant"] = json!(name)
        }
        let target = Target::resolve(c, &s.model, &change)?;
        if requested.is_none() && target.object.library_id != object {
            return Err(bad(c, "the matching source is not installed"));
        }
        let mut values = Map::new();
        let mut missing = Vec::new();
        let current = placement.params();
        for field in old.fields() {
            let local = current.and_then(|p| p.get(&field.name));
            if field.instance && (local.is_none() || old.key == target.key) {
                continue;
            }
            // Changing the variant of the same definition keeps only explicit
            // overrides. Copying inherited defaults would pin every size to
            // the old variant and disconnect it from subsequent edits.
            if old.key == target.key {
                if let Some(value) = current.and_then(|p| p.get(&field.name)) {
                    values.insert(field.name.clone(), value.clone());
                }
                continue;
            }
            if let Some(q) = target.replacement_field(field).filter(|q| !values.contains_key(&q.name)) {
                let v = local.or_else(|| old.object.types[old.variant].get(&field.name)).unwrap_or(&field.value);
                values.insert(q.name.clone(), v.clone());
            } else {
                missing.push(field.name.clone());
            }
        }
        lost += missing.len();
        change["values"] = Value::Object(values);
        change["variant"] = json!(target.variant);
        order.push((groups.len(), source_id));
        groups.push(Replacement { from: old.key.to_owned(), missing, edit: change, ids: vec![source_id] });
    }
    if commit && lost > 0 && !allow {
        return Err(bad(c, format!("{lost} unmatched inputs, preview before using allow_loss")));
    }
    let mut draft;
    let session = if commit {
        s
    } else {
        draft = Session::new();
        draft.model = Arc::clone(&s.model);
        &mut draft
    };
    let mut batches = Batches::new();
    for group in &groups {
        edit(session, &group.edit, Some((&mut batches, &group.ids)))?;
    }
    for (mut change, ids) in batches.into_values() {
        for chunk in ids.chunks(MAX_POINTS) {
            change["ids"] = json!(chunk);
            modify(session, &change)?;
        }
    }
    // Build the response after the model changes, without another copy of the
    // entire JSON array. Preserve the caller's order even for interleaved groups.
    let mut result = json!({"applied":commit,"unmapped":lost});
    result["changes"] = order
        .into_iter()
        .map(|(index, id)| {
            let group = &groups[index];
            let mut row = json!({"from":group.from,"unmapped":group.missing});
            row["edit"] = group.edit.clone();
            row["edit"]["id"] = id.into();
            row
        })
        .collect();
    Ok(result)
}

pub(super) fn sources(s: &mut Session, p: &Value) -> R {
    only("library_sources", p, &["port"])?;
    let port = p.get("port").map(|v| serde_json::from_value::<u16>(v.clone()).map_err(|_| "invalid local automation port")).transpose()?;
    let discover = s.object_sources.ok_or("source discovery unavailable")?;
    discover(port)
}
