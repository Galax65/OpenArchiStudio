//! Pipes, ducts, conduits, cable trays, wires and conductors.

use super::*;

pub(super) fn pipe(s: &mut Session, p: &Value) -> R {
    chain(s, p, "pipe")
}

pub(super) fn duct(s: &mut Session, p: &Value) -> R {
    chain(s, p, "duct")
}

pub(super) fn conduit(s: &mut Session, p: &Value) -> R {
    chain(s, p, "conduit")
}

pub(super) fn cable_tray(s: &mut Session, p: &Value) -> R {
    chain(s, p, "cabletray")
}

pub(super) fn wire(s: &mut Session, p: &Value) -> R {
    chain(s, p, "wire")
}

pub(super) fn down_conductor(s: &mut Session, p: &Value) -> R {
    chain(s, p, "downconductor")
}

pub(super) fn ground_conductor(s: &mut Session, p: &Value) -> R {
    chain(s, p, "groundconductor")
}

pub(super) fn cabling(s: &mut Session, p: &Value) -> R {
    chain(s, p, "cable")
}

pub(super) fn chain(s: &mut Session, p: &Value, category: &str) -> R {
    from_catalogue(s, p, category);
    let made = runs_of(&s.model, p, category)?;
    let m = s.model_mut();
    let ids: Vec<Id> = made.into_iter().map(|e| m.insert(e)).collect();
    Ok(json!({"ids": ids}))
}

/// A structural column's or a beam's `type` that the project hasn't got and the catalogue has (`IPE 300`): made, under the
/// name it was given, before the elements of it are (a beam's in the library's steel). The command rolls it back with them.
pub(super) fn from_catalogue(s: &mut Session, p: &Value, category: &str) {
    let Some(name) = p.get("type").and_then(Value::as_str) else { return };
    let has = match category {
        "structuralcolumn" => s.model.types.structural_column.contains_key(name),
        "beam" => s.model.types.runs.get("beam").is_some_and(|t| t.contains_key(name)),
        _ => return,
    };
    let Some((width, depth, profile)) = crate::profiles::catalogue(name).filter(|_| !has) else { return };
    let m = s.model_mut();
    if category == "beam" {
        let material = steel_material(&m.language, &m.materials).unwrap_or_default();
        let t = crate::model::RunType { width, depth, round: false, material, profile: Some(profile), clear_section: None };
        m.types.runs.entry("beam".into()).or_default().insert(name.to_string(), t);
    } else {
        m.types.structural_column.insert(
            name.to_string(),
            ColumnType { steps: Vec::new(), sides: None, material: String::new(), width, depth, round: false, profile: Some(profile) },
        );
    }
}

/// The run category a command makes, if it makes runs (`pipe`, `cable_tray`): `command_of`'s other way.
pub fn run_category_of(command: &str) -> Option<&'static str> {
    crate::model::RUN_CATEGORIES.into_iter().find(|c| command_of(c) == command)
}

/// The command that makes elements of `category`.
pub fn command_of(category: &str) -> &'static str {
    match category {
        "structuralcolumn" => "structural_column",
        "stripfooting" => "strip_footing",
        "beam" => "beam",
        "pipe" => "pipe",
        "duct" => "duct",
        "conduit" => "conduit",
        "cabletray" => "cable_tray",
        "wire" => "wire",
        "downconductor" => "down_conductor",
        "groundconductor" => "ground_conductor",
        "cable" => "cabling",
        "footing" => "footing",
        _ => "column",
    }
}

/// The runs of `category` (a beam, a strip footing) that `p` asks for, one for each segment of its `points`, as the command
/// makes them, not yet in the model: a tool previews what a click would make.
pub fn runs_of(m: &Model, p: &Value, category: &str) -> Result<Vec<Element>, String> {
    let c = command_of(category);
    let mut pts = points(c, p, "points")?;
    if pts.len() < 2 {
        return Err(bad(c, "`points` needs at least 2 points"));
    }
    if flag(c, p, "closed")?
        && let Some(&first) = pts.first()
    {
        pts.push(first);
    }
    let level = level_param(c, m, p, "level")?;
    let type_name = type_param(c, p, m, category)?;
    let offset = num(c, p, "offset")?.unwrap_or(0.0);
    let end_offset = num(c, p, "end_offset")?;
    let rise = num(c, p, "rise")?.unwrap_or_default();
    let plan_arc = num(c, p, "plan_arc")?.unwrap_or_default();
    if plan_arc != 0. && (category != "beam" || pts.len() != 2 || rise != 0. || end_offset.is_some_and(|z| z != offset)) {
        return Err(bad(c, "plan_arc requires one level beam without a vertical rise"));
    }
    if rise != 0.0 && (category != "beam" || pts.len() != 2) {
        return Err(bad(c, "rise requires one beam with two points"));
    }
    let tangent_segments = if p.get("tangent_segments").is_some() {
        let n = whole(c, p, "tangent_segments")?;
        if rise == 0. || !(12..=256).contains(&n) {
            return Err(bad(c, "tangent panels need a curved beam and 12 to 256 divisions per turn"));
        }
        Some(n as u16)
    } else {
        None
    };
    if end_offset.is_some() && pts.len() != 2 {
        return Err(bad(c, "`end_offset` is the height of one run's end: give 2 points"));
    }
    let justify = match string(c, p, "justify")? {
        None => crate::runs::default_justify(category),
        Some(n) => serde_json::from_value(Value::String(n.to_lowercase()))
            .map_err(|_| bad(c, format!("`justify` is top, centre or bottom, not `{n}`")))?,
    };
    let system = string(c, p, "system")?.unwrap_or_default();
    pts.windows(2)
        .map(|seg| match seg {
            [a, b] => Element::of_run(
                category,
                crate::model::Run {
                    rise,
                    plan_arc,
                    tangent_segments,
                    contacts: Vec::new(),
                    solid_cuts: Vec::new(),
                    imported: None,
                    type_name: type_name.clone(),
                    level,
                    start: *a,
                    end: *b,
                    offset,
                    end_offset,
                    justify,
                    join: true,
                    system: system.clone(),
                    params: Default::default(),
                },
            ),
            _ => None,
        })
        .collect::<Option<Vec<Element>>>()
        .ok_or_else(|| bad(c, format!("`{category}` has no runs")))
}

/// The way a stair or a ramp climbs from `start`: toward `end`, else `angle` degrees (east by default).
pub(super) fn climb(c: &str, p: &Value, start: P2) -> Result<f64, String> {
    match (point_opt(c, p, "end")?, num(c, p, "angle")?) {
        (Some(end), _) if end.dist(start) > TOL => Ok(degrees((end.1 - start.1).atan2(end.0 - start.0).to_degrees())),
        (Some(_), _) => Err(bad(c, format!("`end` must be away from `start`: it says which way the {c} climbs"))),
        (None, a) => Ok(a.unwrap_or(0.0)),
    }
}
