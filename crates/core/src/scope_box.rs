//! What `scope_box` has beside its part in `openarchistudio-model`.

use crate::engine::Session;
use crate::geom;
use crate::geom::P2;
use crate::geom::micron;
use crate::ids::Changed;
use crate::ids::Guid;
use crate::ids::Id;
use crate::model::Element;
use crate::model::Model;
pub use openarchistudio_exchange::scope_box::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeSet;

/// After a command: every scope box it made or changed wound counter-clockwise, and every grid, level and view on one it
/// made or changed, or on a box it changed, held to its box ([`follow`]). Without the command's changes to go by, all of them.
pub(crate) fn keep(s: &mut Session, before: &Model, verified: bool) {
    let m = &s.model;
    let changed: Vec<Id> = match (verified, m.changed_since(before)) {
        (true, Changed::Ids(ids)) => ids.into_iter().collect(),
        _ => m.elements.keys().copied().collect(),
    };
    // Its outline counter-clockwise, as the rules for a box and its edges' numbers take it.
    let wound: Vec<(Id, ScopeBox)> = changed
        .iter()
        .filter_map(|id| match m.elements.get(*id) {
            Some(Element::ScopeBox(b)) if geom::area(&b.outline) < 0.0 => {
                let mut b = b.clone();
                b.outline.reverse();
                Some((*id, b))
            }
            _ => None,
        })
        .collect();
    if !wound.is_empty() {
        let m = s.model_mut();
        for (id, b) in wound {
            m.elements.insert(id, Element::ScopeBox(b));
        }
    }
    let m = &s.model;
    let boxes: Vec<Guid> =
        changed.iter().filter(|id| matches!(m.elements.get(**id), Some(Element::ScopeBox(_)))).map(|id| m.guid(*id)).collect();
    let mut on: BTreeSet<Id> =
        changed.iter().copied().filter(|id| m.elements.get(*id).is_some_and(|e| followed(e).next().is_some())).collect();
    // A section or an elevation on a box the command turned, and didn't turn itself, turns with it about its middle, so it
    // stays square to its sides where it stood on it.
    let mut turned_with: Vec<(Id, Element)> = Vec::new();
    if !boxes.is_empty() {
        let lookup = m.lookup();
        let own: BTreeSet<Id> = changed.iter().copied().collect();
        for g in &boxes {
            let (Some(id), Some(Element::ScopeBox(now))) = (m.elements.id(*g), m.elements.get(*g)) else { continue };
            let Some(Element::ScopeBox(was)) = before.elements.get(id) else { continue };
            let Some(by) = turned_by(was, now) else { continue };
            let (from, to) = (was.middle(), now.middle());
            let carry = |p: P2| micron(to + turned(p - from, by));
            for r in lookup.referrers(g) {
                if let (false, Some(Element::Section(v) | Element::Elevation(v))) = (own.contains(&r), m.elements.get(r))
                    && v.scope_box == Some(*g)
                {
                    let mut e = m.elements.get(r).cloned().unwrap_or(Element::Section(v.clone()));
                    if let Element::Section(v) | Element::Elevation(v) = &mut e {
                        (v.start, v.end) = (carry(v.start), carry(v.end));
                    }
                    turned_with.push((r, e));
                }
            }
        }
        on.extend(boxes.iter().flat_map(|g| lookup.referrers(g)));
    }
    if !turned_with.is_empty() {
        let m = s.model_mut();
        for (id, e) in turned_with {
            m.elements.insert(id, e);
        }
    }
    let m = &s.model;
    let moved: Vec<(Id, Element)> = on.into_iter().filter_map(|id| Some((id, follow(m, m.elements.get(id)?)?))).collect();
    if moved.is_empty() {
        return;
    }
    let m = s.model_mut();
    for (id, e) in moved {
        m.elements.insert(id, e);
    }
}

/// `scope_box`: a new scope box, the rectangle of two corners turned about its middle, between two heights.
pub(crate) fn command(s: &mut Session, p: &Value) -> Result<Value, String> {
    use crate::commands::{bad, num, only, point_opt, string};
    let c = "scope_box";
    if p.get("outline").is_some_and(|v| !v.is_null()) || p.get("sketch").is_some_and(|v| !v.is_null()) {
        return Err(bad(
            c,
            "a scope box is a rectangle: give its corners `min` and `max`, and `rotation` to turn it, not an outline or a sketch",
        ));
    }
    only(c, p, &["name", "min", "max", "rotation", "bottom", "top"])?;
    let m = &s.model;
    let (Some(lo), Some(hi)) = (point_opt(c, p, "min")?, point_opt(c, p, "max")?) else {
        return Err(bad(c, "give its corners `min` [x, y] and `max` [x, y]; `rotation` turns it about its middle"));
    };
    let rotation = num(c, p, "rotation")?.unwrap_or(0.0);
    if !rotation.is_finite() {
        return Err(bad(c, format!("`rotation` is {rotation}; give degrees, counter-clockwise")));
    }
    let outline = rectangle(lo, hi, rotation);
    let levels = m.levels();
    let lowest = levels.iter().map(|(_, l)| l.elevation).fold(f64::INFINITY, f64::min);
    let highest = levels.iter().map(|(_, l)| l.elevation).fold(f64::NEG_INFINITY, f64::max);
    let (lowest, highest) = if lowest.is_finite() { (lowest, highest) } else { (0.0, 0.0) };
    let bottom = num(c, p, "bottom")?.unwrap_or(lowest - BELOW);
    let top = num(c, p, "top")?.unwrap_or(highest + ABOVE);
    let name = match string(c, p, "name")? {
        Some(n) => n,
        None => {
            let word = m.language.word(openarchistudio_i18n::msg!("Scope Box"));
            let taken = names(m);
            (1..).map(|k| format!("{word} {k}")).find(|n| !taken.contains(n)).unwrap_or_default()
        }
    };
    let b = ScopeBox { name: name.clone(), outline, bottom, top, hidden_in: Vec::new(), shown_in: Vec::new() };
    let [lo, hi] = b.bounds();
    let id = s.model_mut().insert(Element::ScopeBox(b));
    Ok(json!({"id": id, "name": name, "bounds": [lo, hi]}))
}

/// `scope_box_edge`: one edge of a scope box moved out (or in) square to itself, by a distance or to a point.
pub(crate) fn edge_command(s: &mut Session, p: &Value) -> Result<Value, String> {
    use crate::commands::{bad, id_opt, num, only, point_opt};
    let c = "scope_box_edge";
    only(c, p, &["id", "edge", "offset", "to"])?;
    let m = &s.model;
    let g = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, the scope box, is required"))?;
    let id = m.elements.id(g).ok_or_else(|| bad(c, format!("no element {g:?}")))?;
    let Some(Element::ScopeBox(b)) = m.elements.get(id) else {
        return Err(bad(c, format!("{id} isn't a scope box")));
    };
    let n = b.outline.len();
    let k = p.get("edge").and_then(Value::as_u64).and_then(|k| usize::try_from(k).ok()).filter(|k| *k < n).ok_or_else(|| {
        bad(c, format!("`edge` is the number of one of its {n} edges, 0 to {}: edge k runs from corner k to the next", n - 1))
    })?;
    let offset = match (num(c, p, "offset")?, point_opt(c, p, "to")?) {
        (Some(_), Some(_)) => return Err(bad(c, "give `offset` or `to`, not both")),
        (Some(d), None) if d.is_finite() && d.abs() <= crate::model::MAX_COORD => d,
        (Some(d), None) => return Err(bad(c, format!("`offset` is {d}; give mm, out of the box positive"))),
        // To a point: as far out as the point stands past the edge's line.
        (None, Some(q)) => {
            let (a, b2) = (b.outline[k], b.outline[(k + 1) % n]);
            (q - a).dot((b2 - a).unit().perp() * -1.0)
        }
        (None, None) => return Err(bad(c, "give `offset` (mm, out of the box positive) or `to` [x, y]")),
    };
    let outline = b.edge_moved(k, offset).ok_or_else(|| bad(c, format!("edge {k} of scope box {id} can't be moved")))?;
    let mut new = b.clone();
    new.outline = outline;
    let [lo, hi] = new.bounds();
    s.model_mut().elements.insert(id, Element::ScopeBox(new));
    Ok(json!({"id": id, "edge": k, "offset": offset, "bounds": [lo, hi]}))
}
