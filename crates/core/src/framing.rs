//! What `framing` has beside its part in `openarchistudio-model`.

use crate::commands::bad;
use crate::engine::Session;
use crate::model::Element;
use crate::model::Id;
use crate::model::Model;
pub use openarchistudio_exchange::framing::*;
use serde_json::Value;
use serde_json::json;

pub mod edit;

/// The walls, floors and roofs `ids` names: refused for anything else.
fn hosts_of(c: &str, m: &Model, p: &Value) -> Result<Vec<Id>, String> {
    let ids = crate::commands::ids_param(c, m, p)?;
    if let Some((id, e)) = ids
        .iter()
        .filter_map(|id| Some((*id, m.elements.get(*id)?)))
        .find(|(_, e)| !matches!(e, Element::Wall(_) | Element::Floor(_) | Element::Roof(_)))
    {
        return Err(bad(c, format!("{} {id} isn't a wall, a floor or a roof: only walls, floors and roofs are framed", e.category())));
    }
    Ok(ids)
}

/// `frame`: walls (their types: every wall of each), floors and roofs given a framing type, the project's default one (made, if it has none) unless `type`
/// names another; floors their joists' direction too, where `angle` is given (a roof's rafters run up its slopes).
pub(crate) fn frame(s: &mut Session, p: &Value) -> Result<Value, String> {
    let c = "frame";
    crate::commands::only(c, p, &["id", "ids", "type", "angle"])?;
    let ids = hosts_of(c, &s.model, p)?;
    let given = crate::commands::string(c, p, "type")?;
    // One of the types a new project starts with, which an older project lacks: made as a new project has it.
    if let Some(n) = given.clone()
        && !s.model.types.framing.contains_key(&n)
        && let Some(preset) = preset(&s.model, &n)
    {
        s.model_mut().types.framing.insert(n, preset);
    }
    if let Some(n) = given.as_ref().filter(|n| !s.model.types.framing.contains_key(*n)) {
        let names: Vec<&str> = s.model.types.framing.keys().map(String::as_str).collect();
        return Err(bad(
            c,
            format!("there is no framing type `{n}` (there are: {}); make it with `type` {{category: framing, name}}", names.join(", ")),
        ));
    }
    let angle = match p.get("angle") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_f64()
                .filter(|a| a.is_finite() && a.abs() <= 3600.0)
                .ok_or_else(|| bad(c, "`angle` is the way a floor's joists run, degrees from +x (east), a number from -3600 to 3600"))?,
        ),
    };
    let m = s.model_mut();
    if given.is_none()
        && m.types.framing.is_empty()
        && let Some(t) = preset(m, DEFAULT_TYPE)
    {
        m.types.framing.insert(DEFAULT_TYPE.into(), t);
    }
    let name = given.or_else(|| m.default_type("framing").map(String::from)).unwrap_or_else(|| DEFAULT_TYPE.into());
    // A wall's framing is its type's; a floor's and a roof's is their own, unless their type frames them and they don't.
    let wall_types: std::collections::BTreeSet<String> = ids.iter().filter_map(|id| m.wall(*id)).map(|w| w.type_name.clone()).collect();
    for t in &wall_types {
        mark_framed(m, t);
        if let Some(wt) = m.types.wall.get_mut(t) {
            wt.framing = Some(name.clone());
        }
    }
    sync_wall_types(m);
    for id in &ids {
        match m.elements.get_mut(*id) {
            Some(Element::Wall(_)) => {}
            Some(Element::Floor(f)) => {
                f.framing = Some(name.clone());
                if angle.is_some() {
                    f.framing_angle = angle;
                }
            }
            Some(Element::Roof(r)) => r.framing = Some(name.clone()),
            _ => {}
        }
    }
    let (mut total, mut warnings) = (0, Vec::new());
    // Every wall of the types framed: one that can't be (curved, too long) is left unframed, and said.
    let walls: Vec<Id> = m
        .elements
        .iter()
        .filter_map(|(id, e)| match e {
            Element::Wall(w) if wall_types.contains(&w.type_name) => Some(*id),
            _ => None,
        })
        .collect();
    for id in ids.iter().filter(|id| m.wall(**id).is_none()).chain(&walls) {
        let who = named(m, *id);
        match of(m, *id) {
            Ok(Some(f)) => {
                total += f.members.len();
                warnings.extend(f.warnings.into_iter().map(|w| format!("{who}: {w}")));
            }
            Ok(None) => {}
            Err(e) if m.wall(*id).is_some() => warnings.push(format!("{who} isn't framed: {e}")),
            Err(e) => return Err(bad(c, format!("{who}: {e}"))),
        }
    }
    Ok(json!({"ids": ids, "type": name, "wall_types": wall_types, "members": total, "warnings": warnings}))
}

/// `unframe`: walls (their types: every wall of each), floors and roofs framed no more.
pub(crate) fn unframe(s: &mut Session, p: &Value) -> Result<Value, String> {
    let c = "unframe";
    crate::commands::only(c, p, &["id", "ids"])?;
    let ids = hosts_of(c, &s.model, p)?;
    let m = s.model_mut();
    let wall_types: std::collections::BTreeSet<String> = ids.iter().filter_map(|id| m.wall(*id)).map(|w| w.type_name.clone()).collect();
    for t in &wall_types {
        if let Some(wt) = m.types.wall.get_mut(t) {
            wt.framing = None;
        }
    }
    for id in &ids {
        match m.elements.get_mut(*id) {
            Some(Element::Wall(_)) => {}
            Some(Element::Floor(f)) => f.framing = None,
            Some(Element::Roof(r)) => r.framing = None,
            _ => {}
        }
    }
    Ok(json!({"ids": ids}))
}

/// `framing`: a framed host's members and its cut list.
pub(crate) fn query(s: &mut Session, p: &Value) -> Result<Value, String> {
    let c = "framing";
    crate::commands::only(c, p, &["id"])?;
    let m = &s.model;
    let ids = hosts_of(c, m, p)?;
    let [id] = ids[..] else { return Err(bad(c, "`id`, one wall, floor or roof, is required")) };
    let who = named(m, id);
    let f = of(m, id).map_err(|e| bad(c, format!("{who}: {e}")))?.ok_or_else(|| bad(c, format!("{who} isn't framed: `frame` it")))?;
    let cuts: Vec<Value> = f
        .cut_list()
        .into_iter()
        .map(|r| json!({"role": r.role, "section": r.section, "plies": r.plies, "length": r.length, "stock": r.stock, "count": r.count}))
        .collect();
    let mut out = json!({
        "units": "mm", "host": f.host, "id": id, "type": f.type_name, "layer": f.layer, "material": f.material,
        "origin": [f.origin.0, f.origin.1], "x_axis": [f.x_axis.0, f.x_axis.1], "depth_axis": [f.depth_axis().0, f.depth_axis().1],
        "members": f.members.iter().map(|m| member_json(&f, m)).collect::<Vec<_>>(), "cut_list": cuts, "warnings": f.warnings,
    });
    if let Some(w) = m.wall(id).filter(|w| !w.framing_edits.is_empty()) {
        out["edits"] = serde_json::to_value(&w.framing_edits).unwrap_or(Value::Null);
    }
    if let Some(span) = f.span {
        let supports: Vec<Id> = f.supports.iter().filter_map(|g| m.elements.id(*g)).collect();
        out["supports"] = json!(supports);
        out["span"] = json!(mm(span));
    }
    match m.elements.get(id) {
        Some(Element::Floor(_)) => out["angle"] = json!(mm(f.x_axis.1.atan2(f.x_axis.0).to_degrees())),
        // A roof's slopes, each with its frame (its members' `frame`) and how steep it is.
        Some(Element::Roof(r)) => {
            let faces = roof::faces(m, r).unwrap_or_default();
            out["faces"] = json!(
                faces
                    .iter()
                    .map(
                        |f| json!({"index": f.index, "origin": [f.origin.0, f.origin.1], "x_axis": [f.x.0, f.x.1], "slope": mm(f.slope())})
                    )
                    .collect::<Vec<_>>()
            );
        }
        _ => {}
    }
    Ok(out)
}
