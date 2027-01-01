//! What one element hands another of its category, Archicad's Parameter Transfer: its settings, never where it is, its shape,
//! what it is attached to or what tells it apart. The eyedropper reads them ([`settings`]) and the syringe gives another
//! element those it doesn't have yet ([`changes`]).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

use crate::ids::{Guid, Id};
use crate::model::{Element, Model, Wall};

/// Fields which must move together, e.g. a variant and its object, or a top link and its height.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Type,
    Height,
    Elevation,
    Reference,
    Appearance,
    Properties,
    Layer,
    Surround,
    Construction,
}

impl Group {
    pub const ALL: [Self; 9] = [
        Self::Type,
        Self::Height,
        Self::Elevation,
        Self::Reference,
        Self::Appearance,
        Self::Properties,
        Self::Layer,
        Self::Surround,
        Self::Construction,
    ];

    pub fn of(field: &str) -> Self {
        match field {
            "type" | "object" | "variant" => Self::Type,
            "height" | TOP_STOREYS | "top_offset" => Self::Height,
            "base_offset" | "sill" | "offset" => Self::Elevation,
            "location" | "reference_offset" | "slant" | "frame_offset" | "slanted" | "justify" => Self::Reference,
            "params" | "values" => Self::Properties,
            "layer" => Self::Layer,
            "surround" => Self::Surround,
            "structural" | "room_bounding" | "system" | "interval" | "material" => Self::Construction,
            _ => Self::Appearance,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Set {
    pub omit: BTreeSet<Group>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tools: BTreeMap<String, BTreeSet<Group>>,
}

pub type Sets = BTreeMap<String, Set>;

impl Set {
    pub const PRESETS: [&'static str; 4] = ["all", "keep_dimensions", "appearance", "properties"];

    pub fn named(sets: &Sets, name: &str) -> Result<Self, String> {
        let omit = match name {
            "all" => return Ok(Self::default()),
            "keep_dimensions" => [Group::Height, Group::Elevation, Group::Reference].into_iter().collect(),
            "appearance" | "properties" => {
                let keep = if name == "appearance" { Group::Appearance } else { Group::Properties };
                Group::ALL.into_iter().filter(|g| *g != keep).collect()
            }
            _ => return sets.get(name).cloned().ok_or_else(|| format!("unknown transfer set `{name}`")),
        };
        Ok(Self { omit, tools: BTreeMap::new() })
    }

    pub fn includes(&self, category: &str, field: &str) -> bool {
        !self.tools.get(category).unwrap_or(&self.omit).contains(&Group::of(field))
    }
}

pub fn validate_sets(sets: &Sets) -> Result<(), String> {
    if sets.len() > 256 {
        return Err("at most 256 transfer sets".into());
    }
    for (name, set) in sets {
        if name.trim().is_empty()
            || name.trim() != name
            || name.len() > 256
            || name.chars().any(char::is_control)
            || Set::PRESETS.contains(&name.as_str())
        {
            return Err(format!("invalid or reserved transfer set name `{name}`"));
        }
        if set.tools.len() > 256
            || set
                .tools
                .keys()
                .any(|k| k.is_empty() || k.len() > 64 || !k.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'))
        {
            return Err(format!("invalid tool in transfer set `{name}`"));
        }
    }
    Ok(())
}

/// Only direct placement commands accept the defaults of a tool.
pub fn placement(command: &str) -> Option<&str> {
    Some(match command {
        "wall" | "column" | "door" | "window" | "component" | "annotation" | "floor" | "roof" | "ceiling" | "beam" | "footing" | "pipe"
        | "duct" | "conduit" | "morph" | "text" | "shell" | "stair" | "railing" | "ramp" | "toposolid" => command,
        "structural_column" => "structuralcolumn",
        "detail_line" => "line",
        "filled_region" => "region",
        "strip_footing" => "stripfooting",
        "cable_tray" => "cabletray",
        _ => return None,
    })
}

/// Values of parameters that name one element: they stay its own.
const IDENTITY: [&str; 2] = ["Element ID", "Mark"];

/// How many storeys up its top is, in place of its `top_level`: on another storey the same count is another level.
pub const TOP_STOREYS: &str = "top_storeys";

/// The settings of `category` besides its type and its parameters, each with what it is where a file leaves it out.
fn extras(category: &str) -> Option<Vec<(&'static str, Value)>> {
    let off = || json!(false);
    Some(match category {
        "wall" => vec![
            ("location", json!("centre")),
            ("reference_offset", json!(0.0)),
            ("slant", json!(0.0)),
            ("room_bounding", json!(true)),
            ("base_offset", json!(0.0)),
            ("top_offset", json!(0.0)),
        ],
        "column" | "structuralcolumn" => {
            vec![("room_bounding", json!(true)), ("base_offset", json!(0.0)), ("top_offset", json!(0.0))]
        }
        "floor" => vec![("offset", json!(0.0)), ("structural", off()), ("pattern_angle", json!(0.0))],
        "ceiling" | "roof" => vec![("offset", json!(0.0))],
        "toposolid" => vec![("interval", json!(1000.0)), ("pattern_angle", json!(0.0))],
        "door" | "window" => vec![("sill", json!(0.0)), ("frame_offset", json!(0.0)), ("slanted", off()), ("surround", Value::Null)],
        "beam" | "stripfooting" => vec![("justify", json!("top"))],
        "pipe" | "duct" | "conduit" | "cabletray" => vec![("justify", json!("top")), ("system", json!(""))],
        "morph" => vec![("material", json!("")), ("surface", Value::Null), ("shadow", json!(crate::object::visibility::Shadow::default()))],
        "text" => vec![("lettering", Value::Null), ("size", Value::Null), ("align", json!("left")), ("readable", off())],
        "line" => vec![("style", json!("")), ("start_marker", Value::Null), ("end_marker", Value::Null)],
        "region" => vec![
            ("line_style", Value::Null),
            ("foreground_pen", Value::Null),
            ("background_pen", Value::Null),
            ("border_pen", Value::Null),
            ("overlay", off()),
            ("pattern_angle", json!(0.0)),
        ],
        // What is no element of the building or of a drawing: a view, a sheet, a file, a group.
        "sheet" | "viewport" | "schedule" | "planview" | "detail" | "view3d" | "link" | "pointcloud" | "cadimport" | "image"
        | "projectinfo" | "modelgroup" | "detailgroup" | "level" => return None,
        _ => Vec::new(),
    })
}

/// The settings of element `id`, by field, each whether the file writes it or not; none for what has none to give.
pub fn settings(m: &Model, id: Id) -> Option<Map<String, Value>> {
    let e = m.elements.get(id)?;
    let extras = extras(e.category())?;
    let Value::Object(all) = serde_json::to_value(e).ok()? else { return None };
    let mut out: Map<String, Value> =
        ["type", "object", "variant"].iter().filter_map(|k| Some(((*k).to_owned(), all.get(*k)?.clone()))).collect();
    for (key, unsaid) in extras {
        out.insert(key.to_owned(), all.get(key).cloned().unwrap_or(unsaid));
    }
    // A room's parameters are what the room is.
    if let Some(params) = e.params().filter(|_| !matches!(e, Element::Room(_))) {
        let shared: Map<String, Value> =
            params.iter().filter(|(k, _)| !IDENTITY.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
        out.insert(params_key(e).to_owned(), Value::Object(shared));
    }
    match e {
        // A project type explicitly clears an object. Leaving the setting out keeps the target's object.
        Element::Door(o) | Element::Window(o) => {
            out.insert("object".into(), json!(o.object));
        }
        Element::Wall(w) => {
            top(m, w.level, w.top_level, height_of(m, w), &mut out);
            // Measured from project zero, its base says nothing on another storey.
            if w.base_unlinked {
                out.remove("base_offset");
            }
        }
        Element::Column(c) | Element::StructuralColumn(c) => {
            let height = match c.top_level {
                Some(t) => m.elevation(t) + c.top_offset - m.elevation(c.level) - c.base_offset,
                None => c.height,
            };
            top(m, c.level, c.top_level, height, &mut out);
        }
        _ => {}
    }
    if !out.is_empty() && crate::project_layers::assignable(e) && m.layer_owner(id) == id {
        out.insert("layer".into(), json!(m.project_layer(id)));
    }
    (!out.is_empty()).then_some(out)
}

fn params_key(e: &Element) -> &'static str {
    match e {
        Element::Component(_) | Element::Annotation(_) | Element::Door(_) | Element::Window(_) => "values",
        _ => "params",
    }
}

fn height_of(m: &Model, w: &Wall) -> f64 {
    match w.top_level {
        Some(t) => m.elevation(t) + w.top_offset - m.own_base(w),
        None => w.height,
    }
}

/// Where a top is: so many storeys up, or at a height. The height is told of both, for a storey with none so far over it.
fn top(m: &Model, level: Guid, to: Option<Guid>, height: f64, out: &mut Map<String, Value>) {
    out.insert("height".into(), json!(height));
    out.insert(TOP_STOREYS.into(), json!(to.and_then(|to| storeys_up(m, level, to))));
}

fn storeys_up(m: &Model, from: Guid, to: Guid) -> Option<usize> {
    let levels = m.levels();
    let at = |g: Guid| levels.iter().position(|(id, _)| m.guid(*id) == g);
    at(to)?.checked_sub(at(from)?).filter(|n| *n > 0)
}

/// The level `storeys` over `level`.
pub fn level_up(m: &Model, level: Guid, storeys: usize) -> Option<Guid> {
    let levels = m.levels();
    let at = levels.iter().position(|(id, _)| m.guid(*id) == level)?;
    levels.get(at.checked_add(storeys)?).map(|(id, _)| m.guid(*id))
}

/// What `modify` is to change of element `id` to give it `given` ([`settings`] of another of its category): only what it hasn't
/// yet. An error names a field that is no setting of its category.
pub fn changes(m: &Model, id: Id, given: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let (Some(e), Some(own)) = (m.elements.get(id), settings(m, id)) else {
        return Err(format!("element {id} has no settings to give it"));
    };
    let mut out = Map::new();
    for (key, value) in given {
        match key.as_str() {
            // Project-layer membership is handled by the command, outside modify.
            "layer" if own.contains_key(key) => continue,
            // A base measured from project zero stays where it is.
            "base_offset" if matches!(e, Element::Wall(w) if w.base_unlinked) => continue,
            k if own.contains_key(k) => {}
            k => return Err(format!("`{k}` is not a setting of a {}", e.category())),
        }
        if own.get(key) == Some(value) || matches!(key.as_str(), "height" | TOP_STOREYS) {
            continue;
        }
        let value = if key == params_key(e) {
            let Some(new) = value.as_object() else { return Err(format!("`{key}` must be an object")) };
            let mut edits = Map::new();
            if let Some(old) = own[key].as_object() {
                for k in old.keys().filter(|k| !new.contains_key(*k)) {
                    edits.insert(k.clone(), Value::Null);
                }
            }
            for (k, v) in new {
                if !IDENTITY.contains(&k.as_str()) && own[key].get(k) != Some(v) {
                    edits.insert(k.clone(), v.clone());
                }
            }
            if edits.is_empty() {
                continue;
            }
            Value::Object(edits)
        } else {
            value.clone()
        };
        out.insert(key.clone(), value);
    }
    let level = match e {
        Element::Wall(w) => Some((w.level, w.top_level)),
        Element::Column(c) | Element::StructuralColumn(c) => Some((c.level, c.top_level)),
        _ => None,
    };
    if let Some((level, now)) = level {
        let to = match given.get(TOP_STOREYS) {
            None => now,
            Some(Value::Null) => None,
            Some(n) => {
                let n = n.as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| *n > 0);
                level_up(m, level, n.ok_or_else(|| format!("`{TOP_STOREYS}` is a count of storeys above 0, or null"))?)
            }
        };
        if to != now {
            out.insert("top_level".into(), json!(to));
        }
        if to.is_none() {
            // At a height of its own the offset from a level has nothing to be from.
            out.remove("top_offset");
            // Unlinking without a replacement height keeps the effective height, not a stale stored value.
            let h = given.get("height").unwrap_or(&own["height"]);
            if to != now || own.get("height") != Some(h) {
                out.insert("height".into(), h.clone());
            }
        }
    }
    Ok(out)
}
