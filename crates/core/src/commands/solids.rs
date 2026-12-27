//! Solid element operations use the same validated transaction as any edit.
use super::*;
use crate::solid_operations::{self, Kind, Link, Operation, Surface};
use std::collections::{BTreeMap, BTreeSet};

const CMD: &str = "solid_operation";

fn side(m: &Model, params: &Value, name: &str) -> Result<Option<Vec<Id>>, String> {
    let Some(value) = params.get(name) else { return Ok(None) };
    let ids = ids_param_with_limit(CMD, m, &json!({"ids": value}), solid_operations::MAX_LINKS)?;
    if ids.is_empty() {
        return Err(bad(CMD, format!("give at least one element in `{name}`")));
    }
    Ok(Some(ids))
}

fn editable(s: &Session, targets: impl Iterator<Item = Id>) -> Result<(), String> {
    let scope = s.group_scope();
    for target in targets {
        if crate::link::is_linked(target) || s.model.is_pinned(target) || scope.as_ref().is_some_and(|group| !group.editable(target)) {
            return Err(bad(CMD, format!("target {target} cannot be edited")));
        }
    }
    Ok(())
}

pub(super) fn solid_operation(s: &mut Session, p: &Value) -> R {
    let m = &s.model;
    let action = string(CMD, p, "action")?.unwrap_or_default();
    let targets = side(m, p, "targets")?;
    let operators = side(m, p, "operators")?;
    let mut links = solid_operations::links(m);
    match action.as_str() {
        "apply" => {
            only(CMD, p, &["action", "targets", "operators", "operation", "surface"])?;
            let (Some(targets), Some(operators)) = (targets, operators) else {
                return Err(bad(CMD, "give both `targets` and `operators`"));
            };
            let operation: Kind = serde_json::from_value(p["operation"].clone()).map_err(|why| bad(CMD, why))?;
            let surface: Surface = match p.get("surface") {
                None => Surface::Operator,
                Some(v) => serde_json::from_value(v.clone()).map_err(|why| bad(CMD, why))?,
            };
            if targets.len().saturating_mul(operators.len()) > solid_operations::MAX_LINKS {
                return Err(bad(CMD, "too many target and operator combinations"));
            }
            editable(s, targets.iter().copied())?;
            for &id in targets.iter().chain(&operators) {
                if !m.elements.get(id).is_some_and(solid_operations::eligible) || crate::link::is_linked(id) {
                    return Err(bad(CMD, format!("element {id} cannot take part in a solid operation")));
                }
            }
            let existing: BTreeMap<_, _> = links.drain(..).map(|link| ((link.target, link.operator), link)).collect();
            for target in targets {
                for &operator in &operators {
                    if target == operator {
                        return Err(bad(CMD, format!("element {target} cannot operate on itself")));
                    }
                    let link = Link { target, operator, operation, surface };
                    match existing.get(&(target, operator)) {
                        Some(old) if *old != link => {
                            return Err(bad(CMD, format!("remove the existing link from {target} to {operator} first")));
                        }
                        Some(_) => {}
                        None => links.push(link),
                    }
                }
            }
            let total = m.solid_operations.values().map(Vec::len).sum::<usize>();
            if total.saturating_add(links.len()) > solid_operations::MAX_LINKS {
                return Err(bad(CMD, "too many solid operations in the project"));
            }
            if !links.is_empty() {
                let m = s.model_mut();
                for link in &links {
                    let target = m.guid(link.target);
                    let operator = m.guid(link.operator);
                    m.solid_operations.entry(target).or_default().push(Operation { operator, operation, surface });
                }
            }
        }
        "list" | "remove" => {
            only(CMD, p, &["action", "targets", "operators", "ids", "operation"])?;
            let operation: Option<Kind> =
                p.get("operation").map(|v| serde_json::from_value(v.clone())).transpose().map_err(|why| bad(CMD, why))?;
            let ids = side(m, p, "ids")?;
            if ids.is_some() && (targets.is_some() || operators.is_some()) {
                return Err(bad(CMD, "use either `ids` or `targets` and `operators`"));
            }
            if action == "remove" && ids.is_none() && targets.is_none() && operators.is_none() {
                return Err(bad(CMD, "removal needs a target, an operator or an element selection"));
            }
            let [ids, targets, operators] = [ids, targets, operators].map(|v| v.map(|ids| ids.into_iter().collect::<BTreeSet<_>>()));
            links.retain(|link| {
                operation.is_none_or(|kind| link.operation == kind)
                    && ids.as_ref().is_none_or(|set| set.contains(&link.target) || set.contains(&link.operator))
                    && targets.as_ref().is_none_or(|set| set.contains(&link.target))
                    && operators.as_ref().is_none_or(|set| set.contains(&link.operator))
            });
            if action == "remove" && !links.is_empty() {
                editable(s, links.iter().map(|link| link.target))?;
                solid_operations::remove(s.model_mut(), &links);
            }
        }
        _ => return Err(bad(CMD, "choose action `apply`, `list` or `remove`")),
    }
    Ok(json!({"count":links.len(), "links":links}))
}
