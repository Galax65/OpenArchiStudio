//! Elements of another project brought into this one, as Revit's Insert from File: those asked for, and what they point at
//! that this project hasn't. An element keeps its id where this project has none of it, else gets the next; it keeps its
//! GUID, unless this project has an element of that GUID already (the same project inserted into itself, or a copy of it),
//! when it is a copy, and a copy is a new element with a new GUID. What the inserted elements point at among themselves
//! follows them; what they point at that this project has (by GUID, or a level of the same name not asked for) they point
//! at here. A whole file can reuse compatible levels and brings its library even without elements. A type, material or
//! object this project has by GUID is its own, whatever it's called here; one it has only by name is this project's;
//! one it hasn't comes in, with its GUID. A project parameter is
//! the exception: what a parameter means is in its values, so one of a name taken here by another GUID comes in apart, as
//! `name 2`, unless `same_parameters` says it's the same; and only the parameters what comes in uses come along.

use crate::graphics;
use crate::ids::LINKED;
use crate::library::Entry;
use crate::library::Kind;
use crate::model::Element;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Level;
use crate::model::Material;
use crate::model::Model;
use crate::phasing;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;

/// What an insert made.
#[derive(Debug, Default, PartialEq)]
pub struct Inserted {
    /// Each element brought in: its id in the other project, and its id here.
    pub ids: BTreeMap<Id, Id>,
    /// The elements here that are copies, with a GUID of their own, because this project had theirs.
    pub copies: Vec<Id>,
    /// The types, objects, materials, pictures and parameters brought in, each with its GUID, as `what: name`.
    pub library: Vec<String>,
    /// What was left off an element, and why.
    pub left_out: Vec<String>,
    /// The parameters that go by another name here: what they're called there, and here.
    pub parameters: BTreeMap<String, String>,
}

/// Elements `ids` of `from` (all of them when none), and what they point at that `to` hasn't, brought into `to`. Unchecked:
/// the engine checks the model after the command.
pub fn insert(to: &mut Model, from: &Model, ids: &[Id]) -> Result<Inserted, String> {
    insert_as(to, from, ids, false, &BTreeSet::new())
}

/// [`insert`], the parameters named in `same` taken for this project's of that name, whatever their GUIDs.
pub fn insert_with(to: &mut Model, from: &Model, ids: &[Id], same: &BTreeSet<String>) -> Result<Inserted, String> {
    insert_as(to, from, ids, false, same)
}

/// [`insert`], where with `linked` every element comes in under an id from [`LINKED`] up, which is how a view tells it from
/// the project's own.
pub(crate) fn insert_as(to: &mut Model, from: &Model, ids: &[Id], linked: bool, same: &BTreeSet<String>) -> Result<Inserted, String> {
    if linked {
        to.next_id = to.next_id.max(LINKED);
    }
    let asked: Vec<Id> = if ids.is_empty() { from.elements.keys().copied().collect() } else { ids.to_vec() };
    if let Some(missing) = asked.iter().find(|id| !from.elements.contains_key(**id)) {
        return Err(format!("the other project has no element {missing}"));
    }
    // A project has one project's information: the other's stays behind where this one has its own.
    let has_info = to.project_info().is_some();
    let mut asked: Vec<Id> =
        asked.into_iter().filter(|id| !(has_info && matches!(from.elements.get(*id), Some(Element::ProjectInfo(_))))).collect();
    let whole = ids.is_empty() && !linked;
    let levels_here: HashMap<&str, (Guid, f64)> =
        to.levels().into_iter().map(|(id, l)| (l.name.as_str(), (to.guid(id), l.elevation))).collect();
    let mut instead: HashMap<Guid, Guid> = HashMap::new();
    if whole {
        let kept: BTreeSet<Guid> = from
            .elements
            .values()
            .filter_map(|e| match e {
                Element::Viewport(v) => Some(v.view),
                Element::PlanView(v) if v.primary => Some(v.level),
                _ => None,
            })
            .collect();
        asked.retain(|&id| {
            let (Some(l), Some(g)) = (from.level(id), from.elements.guid(id)) else { return true };
            if let Some(&(here, elevation)) = levels_here.get(l.name.as_str())
                && elevation == l.elevation
                && !to.elements.contains_key(g)
                && !kept.contains(&g)
                && *l == Level::new(l.name.clone(), l.elevation)
            {
                instead.insert(g, here);
                false
            } else {
                true
            }
        });
    }
    // What's asked, and what it points at that this project hasn't, and so on.
    let mut take: BTreeSet<Id> = asked.iter().copied().collect();
    let mut todo = asked.clone();
    while let Some(id) = todo.pop() {
        let operations = crate::solid_operations::assigned(from, id);
        for g in
            from.elements.get(id).map(needs).unwrap_or_default().into_iter().chain(operations.into_iter().map(|op| from.guid(op.operator)))
        {
            let Some(rid) = from.elements.id(g) else { continue };
            if take.contains(&rid) || to.elements.contains_key(g) || instead.contains_key(&g) {
                continue;
            }
            if !whole
                && let Some(l) = from.level(rid)
                && let Some(&(here, _)) = levels_here.get(l.name.as_str())
            {
                instead.insert(g, here);
                continue;
            }
            take.insert(rid);
            todo.push(rid);
        }
    }
    let mut out = Inserted::default();
    // An element whose GUID this project has is a copy: a GUID of its own.
    for &id in &take {
        let Some(g) = from.elements.guid(id) else { continue };
        if to.elements.contains_key(g) {
            let mut fresh = to.elements.fresh();
            while instead.values().any(|v| *v == fresh) {
                fresh = to.elements.fresh();
            }
            instead.insert(g, fresh);
        }
    }
    let mut renames = bring_library(to, from, ids.is_empty() || !take.is_empty(), &mut out)?;
    let param_renames = bring_parameters(to, from, &take, ids.is_empty(), same, &mut out)?;
    // The materials that came in hold their values under the names their parameters have here; what has none here stays behind.
    for (name, x) in &mut to.materials {
        if from.materials.get(name).is_some_and(|y| y.parameters == x.parameters) {
            for (old, new) in &param_renames {
                if let Some(v) = x.parameters.remove(old) {
                    x.parameters.insert(new.clone(), v);
                }
            }
        }
    }
    crate::materials::tidy(to);
    for (old, new) in &param_renames {
        renames.insert((Kind::Parameter, old.clone()), new.clone());
    }
    bring_type_values(to, from, &renames, &mut out.left_out);
    let mut names = Names::of(to, whole);
    for &id in &take {
        let (Some(e), Some(g)) = (from.elements.get(id), from.elements.guid(id)) else { continue };
        let mut e = e.clone();
        e.refs_mut(&mut |r| {
            if let Some(n) = instead.get(r) {
                *r = *n;
            }
        });
        names.free(&mut e, whole);
        e.lib_refs_mut(&mut |kind, name| {
            if let Some(n) = renames.get(&(kind.clone(), name.clone())) {
                *name = n.clone();
            }
        });
        // An object's own parameter of that name is its object's, and stays as it is.
        let theirs = |n: &str| e_object_holds(from, id, n);
        let moves: Vec<(&String, &String)> = param_renames.iter().filter(|(o, _)| !theirs(o)).collect();
        // Through names no value holds, so that two that swap don't land on one another.
        for (i, (old, _)) in moves.iter().enumerate() {
            crate::parameters::rename_values(&mut e, old, &format!("\u{1}{i}"));
        }
        for (i, (_, new)) in moves.iter().enumerate() {
            crate::parameters::rename_values(&mut e, &format!("\u{1}{i}"), new);
        }
        let mut left = phasing_here(to, &mut e);
        left.extend(values_here(to, from, id, &mut e));
        let taken = to.elements.contains_key(id) || to.library.get(id).is_some();
        let new = if linked || taken || id < crate::model::FIRST_ID { to.fresh_id() } else { id };
        let guid = instead.get(&g).copied().unwrap_or(g);
        to.elements.insert_as(new, guid, e)?;
        to.next_id = to.next_id.max(new + 1);
        out.left_out.extend(left.into_iter().map(|why| format!("element {new}: {why}")));
        if guid != g {
            out.copies.push(new);
        }
        out.ids.insert(id, new);
    }
    // A component or a door or a window of an object this project has otherwise (by name, with its own GUID) stands by this
    // project's object: moved by the difference of their origins, so it stays where it stood there (O1).
    let mut moved = Vec::new();
    for (&there, &here) in &out.ids {
        let (Some(a), Some(b)) =
            (from.elements.get(there).and_then(Model::placed_object), to.elements.get(here).and_then(Model::placed_object))
        else {
            continue;
        };
        if let (Some(fa), Some(fb)) = (from.objects.get(a), to.objects.get(b)) {
            let (oa, ob) = (fa.origin(), fb.origin());
            if oa != ob {
                moved.push((here, std::array::from_fn::<f64, 3, _>(|k| ob[k] - oa[k])));
            }
        }
    }
    for (id, by) in moved {
        to.instance_origin_moved(id, by);
    }
    to.import_source_inputs(from, &out.ids);
    for (&there, &here) in &out.ids {
        if let Some(&level) = from.project_layers.display_order.get(&from.guid(there)) {
            let g = to.guid(here);
            to.project_layers.display_order.insert(g, level);
        }
    }
    to.put_selection_groups(from, &out.ids);
    crate::solid_operations::transfer(to, from, &out.ids);
    tidy_graphics(to);
    Ok(out)
}

/// What `e` can't be without: what it points at, but the elements its view's graphics override, which are left behind.
fn needs(e: &Element) -> Vec<Guid> {
    let overridden: BTreeSet<Guid> = graphics::graphics_of_element(e).map(|g| g.elements.keys().copied().collect()).unwrap_or_default();
    e.refs().into_iter().filter(|g| !overridden.contains(g)).collect()
}

/// The names each library entry `from` names goes by here, where they differ: `(kind, name there)` to the name here.
type Renames = HashMap<(Kind, String), String>;

/// The library entries of `from` that `to` hasn't: types, materials, pictures, objects, project parameters, line patterns
/// and line styles come along,
/// each with its GUID. An entry this project has by GUID is its own, under the name it has here (the names in what comes in
/// follow); one it has by name, with another GUID, is this project's. What comes in names entries by the names returned.
fn bring_library(to: &mut Model, from: &Model, bring: bool, out: &mut Inserted) -> Result<Renames, String> {
    let mut renames = Renames::new();
    if !bring {
        return Ok(renames);
    }
    let mut copied = Vec::new();
    for (_, e) in from.library.entries() {
        // Parameters, and the dictionaries they came from, go by what uses them (`bring_parameters`).
        if matches!(e.kind, Kind::Parameter | Kind::Dictionary) {
            continue;
        }
        if let Some((_, here)) = to.library.by_guid(e.guid) {
            if here.kind == e.kind && here.name != e.name {
                renames.insert((e.kind.clone(), e.name.clone()), here.name.clone());
            }
            continue;
        }
        // A group's places are in its own type's members, never another's: a group type whose name this project has for
        // another comes in apart, as `name 2`.
        let name = match to.library.id(&e.kind, &e.name) {
            None => e.name.clone(),
            Some(_) if matches!(e.kind, Kind::DetailGroup | Kind::ModelGroup) => {
                (2..).map(|k| format!("{} {k}", e.name)).find(|n| to.library.id(&e.kind, n).is_none()).unwrap_or_default()
            }
            Some(_) => continue,
        };
        if !copy_definition(to, from, &e.kind, &e.name, &name) {
            continue;
        }
        if name != e.name {
            renames.insert((e.kind.clone(), e.name.clone()), name.clone());
        }
        let id = to.fresh_library_id();
        to.library.insert(id, Entry { kind: e.kind.clone(), name: name.clone(), guid: e.guid })?;
        out.library.push(format!("{}: {}", e.kind.label(), name));
        copied.push((e.kind.clone(), name));
    }
    // An object that came in brings its types and parameters, with their GUIDs.
    let came: BTreeSet<String> = copied.iter().filter(|(k, _)| *k == Kind::Object).map(|(_, n)| n.clone()).collect();
    for (_, e) in from.library.entries().filter(|(_, e)| matches!(e.kind, Kind::ObjectVariant | Kind::ObjectInput)) {
        let of = came.iter().any(|f| e.name.starts_with(&format!("{f}: ")));
        if of && to.library.id(&e.kind, &e.name).is_none() && to.library.by_guid(e.guid).is_none() {
            let id = to.fresh_library_id();
            to.library.insert(id, Entry { kind: e.kind.clone(), name: e.name.clone(), guid: e.guid })?;
        }
    }
    // What came in names the materials, pictures and line patterns it's made of as this project does.
    let here = |kind: &Kind, name: &mut String| {
        if let Some(n) = renames.get(&(kind.clone(), name.clone())) {
            *name = n.clone();
        }
    };
    for (kind, name) in copied {
        match kind {
            Kind::Object => {
                if let Some(f) = to.objects.get_mut(&name) {
                    f.library_refs_mut(&mut |kind, name| here(kind, name));
                }
            }
            Kind::Material => {
                for t in to.materials.get_mut(&name).into_iter().flat_map(Material::pictures_mut) {
                    here(&Kind::Picture, &mut t.image);
                }
                for p in to.materials.get_mut(&name).into_iter().flat_map(Material::fills_mut) {
                    here(&Kind::FillPattern, p);
                }
            }
            Kind::LineStyle => {
                if let Some(p) = to.line_styles.get_mut(&name).and_then(|s| s.pattern.as_mut()) {
                    here(&Kind::LinePattern, p);
                }
            }
            // A title block's logos name pictures as this project does.
            Kind::TitleBlock => {
                for l in to.title_blocks.get_mut(&name).into_iter().flat_map(|t| t.logos.iter_mut()) {
                    here(&Kind::Picture, &mut l.image);
                }
            }
            // A grid type's pattern follows too: a project may hold one of the same name with another GUID, or none.
            Kind::GridType => {
                if let Some(p) = to.grid_types.get_mut(&name).and_then(|t| t.line_pattern.as_mut()) {
                    here(&Kind::LinePattern, p);
                }
            }
            k @ (Kind::DetailGroup | Kind::ModelGroup) => {
                let groups = if k == Kind::DetailGroup { &mut to.detail_groups } else { &mut to.model_groups };
                for m in groups.get_mut(&name).into_iter().flat_map(|g| g.members.iter_mut()) {
                    m.element.lib_refs_mut(&mut |k: &Kind, n: &mut String| here(k, n));
                }
            }
            Kind::FilledRegionType => {
                if let Some(t) = to.region_types.get_mut(&name) {
                    for p in [&mut t.foreground, &mut t.background].into_iter().flatten() {
                        here(&Kind::FillPattern, p);
                    }
                }
            }
            Kind::DistributionSystem => {
                for v in to.distribution_systems.get_mut(&name).into_iter().flat_map(|d| d.voltages_mut()) {
                    here(&Kind::Voltage, v);
                }
            }
            Kind::Type(c) => {
                let t = &mut to.types;
                let layers = match c.as_str() {
                    "wall" => t.wall.get_mut(&name).map(|x| &mut x.layers),
                    "floor" => t.floor.get_mut(&name).map(|x| &mut x.layers),
                    "roof" => t.roof.get_mut(&name).map(|x| &mut x.layers),
                    "ceiling" => t.ceiling.get_mut(&name).map(|x| &mut x.layers),
                    "toposolid" => t.toposolid.get_mut(&name).map(|x| &mut x.layers),
                    "shell" => t.shell.get_mut(&name).map(|x| &mut x.layers),
                    _ => None,
                };
                for l in layers.into_iter().flatten() {
                    here(&Kind::Material, &mut l.material);
                }
                if let Some(m) = (c == "framing").then(|| t.framing.get_mut(&name)).flatten().and_then(|x| x.material.as_mut()) {
                    here(&Kind::Material, m);
                }
                if let Some(r) = (c == "room").then(|| t.room.get_mut(&name)).flatten() {
                    if let Some(floor) = &mut r.floor {
                        here(&Kind::Type("floor".into()), floor);
                    }
                    if let Some(ceiling) = &mut r.ceiling {
                        here(&Kind::Type("ceiling".into()), ceiling);
                    }
                }
                if let Some(r) = t.runs.get_mut(&c).and_then(|r| r.get_mut(&name)) {
                    here(&Kind::Material, &mut r.material);
                }
                if let Some(l) = t.wall.get_mut(&name).filter(|_| c == "wall").and_then(|x| x.curtain.as_mut()) {
                    l.names_mut(&mut |k, n| here(k, n));
                }
                if c == "curtainpanel"
                    && let Some(x) = t.curtain_panel.get_mut(&name)
                {
                    here(&Kind::Material, &mut x.material);
                }
                if c == "mullion"
                    && let Some(x) = t.mullion.get_mut(&name)
                {
                    here(&Kind::Material, &mut x.material);
                }
                if c == "cornermullion"
                    && let Some(x) = t.corner_mullion.get_mut(&name)
                {
                    here(&Kind::Material, &mut x.material);
                }
            }
            _ => {}
        }
    }
    Ok(renames)
}

/// Whether the object element `id` of `from` is of has a parameter `name`, which makes its value of `name` the object's.
fn e_object_holds(from: &Model, id: Id, name: &str) -> bool {
    from.elements
        .get(id)
        .and_then(Element::object_ref)
        .and_then(|(f, _)| from.objects.get(f))
        .is_some_and(|f| f.parameters.iter().any(|q| q.name == name))
}

/// The project parameters of `from` that the elements `take` use (all of them, for a whole project), brought into `to`: by
/// GUID first, so one renamed here or there is still itself; one of a name taken by another GUID kept apart, unless `same`
/// names it. A parameter that's here takes on the categories what comes in holds it for. What each goes by here, where it
/// differs.
fn bring_parameters(
    to: &mut Model,
    from: &Model,
    take: &BTreeSet<Id>,
    whole: bool,
    same: &BTreeSet<String>,
    out: &mut Inserted,
) -> Result<BTreeMap<String, String>, String> {
    // Links run this for every model they draw: one with no parameters has nothing to bring.
    if from.parameters.is_empty() {
        return Ok(BTreeMap::new());
    }
    // What's used, and the categories of what holds a value of each.
    let mut used: BTreeSet<String> = if whole { from.parameters.keys().cloned().collect() } else { BTreeSet::new() };
    let mut holders: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for &id in take {
        let Some(e) = from.elements.get(id) else { continue };
        // A type parameter comes along with an element whose type has a value of it.
        if let Some(g) = crate::parameters::type_guid(from, e) {
            for (name, _) in from.parameters.iter().filter(|(_, p)| p.type_values.contains_key(&g)) {
                used.insert(name.clone());
                holders.entry(name.clone()).or_default().insert(e.category().to_string());
            }
        }
        for name in e.params().into_iter().flat_map(|p| p.keys()) {
            if from.parameters.contains_key(name) && !e_object_holds(from, id, name) {
                used.insert(name.clone());
                holders.entry(name.clone()).or_default().insert(e.category().to_string());
            }
        }
        let mut copy = e.clone();
        copy.lib_refs_mut(&mut |kind, name| {
            if *kind == Kind::Parameter && from.parameters.contains_key(name.as_str()) {
                used.insert(name.clone());
            }
        });
        if let Element::Schedule(sc) = e {
            for text in sc.fields.iter().filter_map(|f| f.formula.as_ref()) {
                used.extend(from.parameters.keys().filter(|n| crate::parameters::formula_names(text, n)).cloned());
            }
        }
    }
    // A material that came in brings the parameters it holds values of.
    for (n, x) in &from.materials {
        if to.materials.get(n).is_some_and(|y| y.parameters == x.parameters) {
            for name in x.parameters.keys().filter(|k| from.parameters.contains_key(*k)) {
                used.insert(name.clone());
                holders.entry(name.clone()).or_default().insert(crate::materials::CATEGORY.to_string());
            }
        }
    }
    let mut renames = BTreeMap::new();
    for name in &used {
        let Some(p) = from.parameters.get(name) else { continue };
        let guid = from.library.guid(&Kind::Parameter, name);
        let known = guid.and_then(|g| match to.library.by_guid(g) {
            Some((_, e)) if e.kind == Kind::Parameter => Some(e.name.clone()),
            _ => to.parameters.iter().find(|(_, q)| q.same_as.contains(&g)).map(|(n, _)| n.clone()),
        });
        let here = match known {
            Some(n) => Some(n),
            None if to.parameters.contains_key(name) && same.contains(name) => {
                if let (Some(q), Some(g)) = (to.parameters.get_mut(name), guid)
                    && !q.same_as.contains(&g)
                {
                    q.same_as.push(g);
                }
                Some(name.clone())
            }
            None => None,
        };
        let here = match here {
            Some(n) => n,
            None => {
                // New here, under its name if that's free.
                let free = std::iter::once(name.clone())
                    .chain((2..).map(|i| format!("{name} {i}")))
                    .find(|n| !to.parameters.contains_key(n))
                    .unwrap_or_else(|| name.clone());
                let mut copy = p.clone();
                copy.same_as.clear();
                // Its values are its types', which come in with what's inserted ([`bring_type_values`]).
                copy.type_values.clear();
                if let Some(d) = copy.dictionary.clone() {
                    match from.dictionaries.get(&d) {
                        Some(r) => {
                            to.dictionaries.entry(d.clone()).or_insert_with(|| r.clone());
                            if let Some(g) = from.library.guid(&Kind::Dictionary, &d)
                                && to.library.id(&Kind::Dictionary, &d).is_none()
                                && to.library.by_guid(g).is_none()
                            {
                                let id = to.fresh_library_id();
                                to.library.insert(id, Entry { kind: Kind::Dictionary, name: d, guid: g })?;
                            }
                        }
                        None => copy.dictionary = None,
                    }
                }
                to.parameters.insert(free.clone(), copy);
                if let Some(g) = guid.filter(|g| to.library.by_guid(*g).is_none()) {
                    let id = to.fresh_library_id();
                    to.library.insert(id, Entry { kind: Kind::Parameter, name: free.clone(), guid: g })?;
                }
                out.library.push(format!("{}: {free}", Kind::Parameter.label()));
                free
            }
        };
        if let Some(q) = to.parameters.get_mut(&here) {
            for c in holders.get(name).into_iter().flatten() {
                if !q.categories.contains(c) {
                    q.categories.push(c.clone());
                }
            }
            q.categories.sort();
        }
        if here != *name {
            out.parameters.insert(name.clone(), here.clone());
            renames.insert(name.clone(), here);
        }
    }
    Ok(renames)
}

/// The values of type parameters of `from`, set on the types they're on as `to` has them. A type's GUID may differ here, so a
/// type is found by its name, after `renames`. A parameter that is an instance one here takes none, and says so.
fn bring_type_values(to: &mut Model, from: &Model, renames: &Renames, why: &mut Vec<String>) {
    to.sync_library();
    for (name, p) in from.parameters.iter().filter(|(_, p)| !p.type_values.is_empty()) {
        let here = renames.get(&(Kind::Parameter, name.clone())).unwrap_or(name).clone();
        for (g, v) in &p.type_values {
            let Some((_, entry)) = from.library.by_guid(*g) else { continue };
            let there = renames.get(&(entry.kind.clone(), entry.name.clone())).unwrap_or(&entry.name);
            let Some(type_here) = to.library.guid(&entry.kind, there) else { continue };
            let Some(q) = to.parameters.get_mut(&here) else { continue };
            if q.scope != crate::model::Scope::Type {
                why.push(format!("`{here}` is an instance parameter here, so type `{there}`'s value {v} was left off"));
            } else if q.holds(v) {
                q.type_values.entry(type_here).or_insert_with(|| v.clone());
            }
        }
    }
}

/// The values `e` holds that its parameter here can't hold, taken off it; why, for each. (The kind there and here can differ
/// even by GUID: each project keeps its copy of the definition.)
fn values_here(to: &Model, from: &Model, id: Id, e: &mut Element) -> Vec<String> {
    let names: Vec<String> = e.params().into_iter().flat_map(|p| p.keys().cloned()).collect();
    let mut why = Vec::new();
    for name in names {
        let Some(q) = to.parameters.get(&name) else { continue };
        if e_object_holds(from, id, &name) {
            continue;
        }
        let Some(params) = e.params_mut() else { continue };
        if q.scope == crate::model::Scope::Type {
            if let Some(v) = params.remove(&name) {
                why.push(format!("`{name}` is a type parameter here, so its value {v} was left off"));
            }
            continue;
        }
        if params.get(&name).is_some_and(|v| !q.holds(v))
            && let Some(v) = params.remove(&name)
        {
            why.push(format!("`{name}` holds {} here, so its value {v} was left off", crate::parameters::kind_word(q.kind)));
        }
    }
    why
}

/// Entry `kind` `name` of `from`, put in `to` as it is there, as `as_name`: whether it was one to put.
fn copy_definition(to: &mut Model, from: &Model, kind: &Kind, name: &str, as_name: &str) -> bool {
    fn one<T: Clone>(to: &mut BTreeMap<String, T>, from: Option<&BTreeMap<String, T>>, (name, as_name): (&str, &str)) -> bool {
        from.and_then(|f| f.get(name)).map(|v| to.insert(as_name.to_string(), v.clone())).is_some()
    }
    let name = (name, as_name);
    let (t, f) = (&mut to.types, &from.types);
    match kind {
        Kind::Type(c) => match c.as_str() {
            "wall" => one(&mut t.wall, Some(&f.wall), name),
            "floor" => one(&mut t.floor, Some(&f.floor), name),
            "toposolid" => one(&mut t.toposolid, Some(&f.toposolid), name),
            "shell" => one(&mut t.shell, Some(&f.shell), name),
            "ceiling" => one(&mut t.ceiling, Some(&f.ceiling), name),
            "roof" => one(&mut t.roof, Some(&f.roof), name),
            "door" => one(&mut t.door, Some(&f.door), name),
            "window" => one(&mut t.window, Some(&f.window), name),
            "column" => one(&mut t.column, Some(&f.column), name),
            "structuralcolumn" => one(&mut t.structural_column, Some(&f.structural_column), name),
            "footing" => one(&mut t.footing, Some(&f.footing), name),
            "railing" => one(&mut t.railing, Some(&f.railing), name),
            "room" => one(&mut t.room, Some(&f.room), name),
            "stair" => one(&mut t.stair, Some(&f.stair), name),
            "curtainpanel" => one(&mut t.curtain_panel, Some(&f.curtain_panel), name),
            "mullion" => one(&mut t.mullion, Some(&f.mullion), name),
            "cornermullion" => one(&mut t.corner_mullion, Some(&f.corner_mullion), name),
            "framing" => one(&mut t.framing, Some(&f.framing), name),
            "openingsurround" => one(&mut t.opening_surround, Some(&f.opening_surround), name),
            run => one(t.runs.entry(run.to_string()).or_default(), f.runs.get(run), name),
        },
        Kind::Material => one(&mut to.materials, Some(&from.materials), name),
        Kind::Picture => one(&mut to.images, Some(&from.images), name),
        Kind::Cloud => one(&mut to.clouds, Some(&from.clouds), name),
        Kind::Cad => one(&mut to.cads, Some(&from.cads), name),
        Kind::Object => one(&mut to.objects, Some(&from.objects), name),
        Kind::Parameter => one(&mut to.parameters, Some(&from.parameters), name),
        Kind::LinePattern => one(&mut to.line_patterns, Some(&from.line_patterns), name),
        Kind::LineStyle => one(&mut to.line_styles, Some(&from.line_styles), name),
        Kind::FillPattern => one(&mut to.fill_patterns, Some(&from.fill_patterns), name),
        Kind::FilledRegionType => one(&mut to.region_types, Some(&from.region_types), name),
        Kind::DetailGroup => one(&mut to.detail_groups, Some(&from.detail_groups), name),
        Kind::ModelGroup => one(&mut to.model_groups, Some(&from.model_groups), name),
        Kind::TextType => one(&mut to.text_types, Some(&from.text_types), name),
        Kind::ReinforcementPreset => one(&mut to.reinforcement, Some(&from.reinforcement), name),
        Kind::DimensionType => one(&mut to.dimension_types, Some(&from.dimension_types), name),
        Kind::SpotCoordinateType => one(&mut to.spot_coordinate_types, Some(&from.spot_coordinate_types), name),
        Kind::SpotElevationType => one(&mut to.spot_elevation_types, Some(&from.spot_elevation_types), name),
        Kind::LevelType => one(&mut to.level_types, Some(&from.level_types), name),
        Kind::SectionType => one(&mut to.section_types, Some(&from.section_types), name),
        Kind::ElevationType => one(&mut to.elevation_types, Some(&from.elevation_types), name),
        Kind::GridType => one(&mut to.grid_types, Some(&from.grid_types), name),
        Kind::Voltage => one(&mut to.voltages, Some(&from.voltages), name),
        Kind::DistributionSystem => one(&mut to.distribution_systems, Some(&from.distribution_systems), name),
        Kind::WireType => one(&mut to.wire_types, Some(&from.wire_types), name),
        Kind::TitleBlock => one(&mut to.title_blocks, Some(&from.title_blocks), name),
        Kind::Standard => match from.standards.get(name.0) {
            Some(definition) => {
                let mut definition = definition.clone();
                definition.name = name.1.to_string();
                definition.name_owned_types(name.1);
                to.standards.insert(name.1.to_string(), definition);
                true
            }
            None => false,
        },
        Kind::PrintSet => one(&mut to.print_sets, Some(&from.print_sets), name),
        Kind::PublishSet => one(&mut to.publish_sets, Some(&from.publish_sets), name),
        Kind::BrowserScheme => one(&mut to.browser_schemes, Some(&from.browser_schemes), name),
        Kind::Dictionary => one(&mut to.dictionaries, Some(&from.dictionaries), name),
        Kind::Classification => one(&mut to.classification.tables, Some(&from.classification.tables), name),
        _ => false,
    }
}

/// The phases and the design option `e` holds that this project hasn't, taken off it: it is made in the first phase, in no
/// option, unless this project has them. Why, for each.
fn phasing_here(to: &Model, e: &mut Element) -> Vec<String> {
    let Some(params) = e.params_mut() else { return Vec::new() };
    let mut why = Vec::new();
    for key in [phasing::CREATED, phasing::DEMOLISHED] {
        if let Some(p) = params.get(key).and_then(|v| v.as_str()).filter(|p| !to.phases.iter().any(|q| q == p)).map(String::from) {
            params.remove(key);
            why.push(format!("`{key}` {p} isn't a phase of this project"));
        }
    }
    if let Some(o) = params.get(phasing::OPTION).and_then(|v| v.as_str()).filter(|o| !phasing::option_exists(to, o)).map(String::from) {
        params.remove(phasing::OPTION);
        why.push(format!("`{}` {o} isn't a design option of this project", phasing::OPTION));
    }
    why
}

/// The names and numbers that must differ, taken: a level's or a view's name, a grid's, a sheet's number.
struct Names {
    views: BTreeSet<String>,
    grids: BTreeSet<String>,
    sheets: BTreeSet<String>,
    scope_boxes: BTreeSet<String>,
}

impl Names {
    fn of(m: &Model, whole: bool) -> Names {
        let mut n = Names { views: BTreeSet::new(), grids: BTreeSet::new(), sheets: BTreeSet::new(), scope_boxes: BTreeSet::new() };
        for (id, e) in &m.elements {
            if whole && let Element::Level(l) = e {
                n.views.insert(l.name.clone());
            }
            match e {
                Element::Grid(g) => n.grids.insert(g.name.clone()),
                Element::ScopeBox(b) => n.scope_boxes.insert(b.name.clone()),
                Element::Sheet(sh) => n.sheets.insert(sh.number.clone()),
                _ => m.view_name(*id).is_some_and(|v| n.views.insert(v.to_string())),
            };
        }
        // The standard schedules are views before they're elements.
        n.views.extend(crate::schedule::VIEWS.iter().map(|(_, name)| m.language.word(name).to_string()));
        n
    }

    /// `e` named or numbered apart from what's taken (a ` 2`, ` 3`… after a name that is), and its name taken.
    fn free(&mut self, e: &mut Element, whole: bool) {
        let (name, taken) = match e {
            Element::Level(l) => (&mut l.name, &mut self.views),
            Element::PlanView(v) if whole && v.primary => (&mut v.name, &mut self.views),
            Element::Section(v) | Element::Elevation(v) => (&mut v.name, &mut self.views),
            Element::View3D(v) => (&mut v.name, &mut self.views),
            Element::Schedule(sc) => (&mut sc.name, &mut self.views),
            Element::PanelSchedule(v) => (&mut v.name, &mut self.views),
            Element::RebarDetail(v) => (&mut v.name, &mut self.views),
            Element::Grid(g) => (&mut g.name, &mut self.grids),
            Element::ScopeBox(b) => (&mut b.name, &mut self.scope_boxes),
            Element::Sheet(sh) => (&mut sh.number, &mut self.sheets),
            _ => return,
        };
        if taken.contains(name.as_str()) {
            let base = name.clone();
            *name = (2..).map(|n| format!("{base} {n}")).find(|n| !taken.contains(n)).unwrap_or_default();
        }
        taken.insert(name.clone());
    }
}

/// Each view's overrides of elements the project hasn't, dropped: what an inserted view overrode that wasn't brought in.
pub fn tidy_graphics(m: &mut Model) {
    let repairs: Vec<_> = m
        .elements
        .iter()
        .filter_map(|(&view, e)| {
            let g = graphics::graphics_of_element(e)?;
            // A numeric placeholder may resolve by ID. Only the element's stored GUID counts here.
            let missing: BTreeSet<Guid> = g
                .elements
                .keys()
                .copied()
                .chain(g.linework.iter().map(|line| line.element))
                .filter(|guid| m.elements.guid(*guid) != Some(*guid))
                .collect();
            (!missing.is_empty()).then_some((view, missing))
        })
        .collect();
    for (view, missing) in repairs {
        if let Some(g) = m.elements.get_mut(view).and_then(graphics::graphics_mut) {
            for guid in &missing {
                g.elements.remove(guid);
            }
            g.linework.retain(|line| !missing.contains(&line.element));
        }
    }
}
