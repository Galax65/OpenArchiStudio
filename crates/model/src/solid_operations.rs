//! Ordered, associative operations. Persistent edges refer to GUIDs. Public queries
//! use element IDs, including for the cuts embedded in the original host records.
use crate::model::{Element, Guid, Id, Model};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub use crate::solid_results::evaluate;

/// Bound the product of the two selections before allocating links.
pub const MAX_LINKS: usize = 65_536;
const MAX_DEPTH: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Subtract,
    SubtractUp,
    SubtractDown,
    Intersect,
    Union,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    Target,
    Operator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    pub operator: Guid,
    pub operation: Kind,
    pub surface: Surface,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Link {
    pub target: Id,
    pub operator: Id,
    pub operation: Kind,
    pub surface: Surface,
}

pub(crate) type Identity = crate::shared::Identity<BTreeMap<Guid, Vec<Operation>>>;

/// The categories supported by view3d::lazy_solids. The evaluator checks the
/// actual body, since a particular instance may have no volume.
pub fn eligible(element: &Element) -> bool {
    matches!(
        element,
        Element::Wall(_)
            | Element::Floor(_)
            | Element::Roof(_)
            | Element::Ceiling(_)
            | Element::Toposolid(_)
            | Element::Column(_)
            | Element::StructuralColumn(_)
            | Element::Footing(_)
            | crate::model::run_arm!(_)
            | Element::Rebar(_)
            | Element::FramingMember(_)
            | Element::Mass(_)
            | Element::Component(_)
            | Element::Shell(_)
            | Element::Morph(_)
            | Element::Stair(_)
            | Element::Ramp(_)
            | Element::Railing(_)
            | Element::Door(_)
            | Element::Window(_)
    )
}

fn cuts(e: &Element) -> (&[Guid], &[Guid]) {
    match e {
        Element::Wall(w) => (&w.solid_cuts, &[]),
        Element::Floor(f) => (&f.solid_cuts, &f.upward_cuts),
        Element::Component(c) => (&c.solid_cuts, &[]),
        Element::Shell(s) => (&s.solid_cuts, &[]),
        Element::Morph(s) => (&s.solid_cuts, &[]),
        crate::model::run_arm!(r) => (&r.solid_cuts, &[]),
        _ => (&[], &[]),
    }
}

fn edit_cuts(e: &mut Element, mut edit: impl FnMut(Kind, &mut Vec<Guid>)) {
    match e {
        Element::Wall(w) => edit(Kind::Subtract, &mut w.solid_cuts),
        Element::Floor(f) => {
            edit(Kind::Subtract, &mut f.solid_cuts);
            edit(Kind::SubtractUp, &mut f.upward_cuts);
        }
        Element::Component(c) => edit(Kind::Subtract, &mut c.solid_cuts),
        Element::Shell(s) => edit(Kind::Subtract, &mut s.solid_cuts),
        Element::Morph(s) => edit(Kind::Subtract, &mut s.solid_cuts),
        crate::model::run_arm!(r) => edit(Kind::Subtract, &mut r.solid_cuts),
        _ => {}
    }
}

fn explicit(m: &Model, target: Id) -> &[Operation] {
    m.solid_operations.get(&m.guid(target)).map_or(&[], Vec::as_slice)
}

fn resolved(m: &Model, target: Id) -> impl Iterator<Item = Link> + '_ {
    explicit(m, target)
        .iter()
        .filter_map(move |op| Some(Link { target, operator: m.elements.id(op.operator)?, operation: op.operation, surface: op.surface }))
}

/// Only the operations on top of the host's own cuts, in application order.
pub fn assigned(m: &Model, target: Id) -> Vec<Link> {
    resolved(m, target).collect()
}

/// Native host cuts precede operations applied to the resulting body.
pub fn links(m: &Model) -> Vec<Link> {
    let mut result = Vec::new();
    for (&target, element) in m.elements.iter() {
        let (below, up) = cuts(element);
        for (ids, operation) in [(below, Kind::Subtract), (up, Kind::SubtractUp)] {
            result.extend(
                ids.iter().filter_map(|&g| Some(Link { target, operator: m.elements.id(g)?, operation, surface: Surface::Target })),
            );
        }
        if !m.solid_operations.is_empty() {
            result.extend(resolved(m, target));
        }
    }
    result
}

/// Reject cycles before evaluating any solid. Remember the longest path below
/// each node, so a shared suffix cannot hide an overlong second path.
fn depth(m: &Model, id: Id, remaining: usize, seen: &mut BTreeMap<Id, usize>) -> Result<usize, String> {
    if remaining == 0 {
        return Err(format!("solid operation chain exceeds {MAX_DEPTH} elements at {id}"));
    }
    if let Some(&height) = seen.get(&id) {
        return match height {
            0 => Err(format!("circular solid operation at element {id}")),
            h if h > remaining => Err(format!("solid operation chain exceeds {MAX_DEPTH} elements at {id}")),
            h => Ok(h),
        };
    }
    seen.insert(id, 0);
    let e = m.elements.get(id).ok_or_else(|| format!("missing solid operation element {id}"))?;
    let (a, b) = cuts(e);
    let mut height = 1;
    for &guid in a.iter().chain(b).chain(explicit(m, id).iter().map(|op| &op.operator)) {
        let child = m.elements.id(guid).ok_or_else(|| format!("missing solid operator {guid}"))?;
        height = height.max(1 + depth(m, child, remaining - 1, seen)?);
    }
    seen.insert(id, height);
    Ok(height)
}

fn endpoint(m: &Model, guid: Guid) -> Result<Id, String> {
    let id = m
        .elements
        .id(guid)
        .filter(|&id| m.elements.guid(id) == Some(guid))
        .ok_or_else(|| format!("missing solid operation element {guid}"))?;
    if !m.elements.get(id).is_some_and(eligible) {
        return Err(format!("element {id} cannot take part in a solid operation"));
    }
    Ok(id)
}

/// Check new associations against the complete model during import.
pub fn check(m: &Model) -> Result<(), String> {
    check_graph(m)?;
    check_bodies(m)
}

/// Validate edges before any built-in host cut can visit a new operator.
pub(crate) fn check_graph(m: &Model) -> Result<(), String> {
    if m.solid_operations.is_empty() {
        return Ok(());
    }
    let mut count = 0usize;
    for (&guid, operations) in m.solid_operations.iter() {
        let target = endpoint(m, guid)?;
        if operations.is_empty() {
            return Err(format!("empty solid operations for element {target}"));
        }
        count = count.saturating_add(operations.len());
        if count > MAX_LINKS {
            return Err(format!("more than {MAX_LINKS} solid operations"));
        }
        let (cuts, upward) = cuts(m.elements.get(target).ok_or("missing target")?);
        let mut used: BTreeSet<_> = cuts.iter().chain(upward).copied().collect();
        for op in operations {
            let operator = endpoint(m, op.operator)?;
            if !used.insert(op.operator) {
                return Err(format!("repeated solid operator {operator} for target {target}"));
            }
        }
    }
    let mut seen = BTreeMap::new();
    for &g in m.solid_operations.keys() {
        depth(m, endpoint(m, g)?, MAX_DEPTH, &mut seen)?;
    }
    Ok(())
}

pub(crate) fn check_bodies(m: &Model) -> Result<(), String> {
    for &g in m.solid_operations.keys() {
        let id = endpoint(m, g)?;
        crate::solid_results::validate(m, id).map_err(|why| format!("solid operations for element {id}: {why}"))?;
    }
    Ok(())
}

/// Remove just the selected edges, preserving the order of every remaining cut.
pub fn remove(m: &mut Model, selected: &[Link]) {
    let mut by_target = BTreeMap::<Id, BTreeSet<(Guid, Kind)>>::new();
    for link in selected {
        by_target.entry(link.target).or_default().insert((m.guid(link.operator), link.operation));
    }
    for (id, gone) in by_target {
        let target = m.guid(id);
        if let Some(ops) = m.solid_operations.get_mut(&target) {
            ops.retain(|op| !gone.contains(&(op.operator, op.operation)));
            if ops.is_empty() {
                m.solid_operations.remove(&target);
            }
        }
        if let Some(e) = m.elements.get_mut(id) {
            edit_cuts(e, |kind, v| v.retain(|g| !gone.contains(&(*g, kind))));
        }
    }
}

/// Deletion and clipboard subsets keep only edges whose two ends remain.
pub fn retain(m: &mut Model, keep: impl Fn(&Guid) -> bool) {
    if !m.solid_operations.is_empty() {
        m.solid_operations.retain(|target, ops| {
            ops.retain(|op| keep(&op.operator));
            keep(target) && !ops.is_empty()
        });
    }
}

/// Copying just a target in the same project preserves its existing operators.
/// Copying both ends makes an independent edge between the new elements.
pub fn duplicate(m: &mut Model, mapping: &BTreeMap<Guid, Guid>) {
    for (&source, &target) in mapping {
        if let Some(ops) = m.solid_operations.get(&source).cloned() {
            m.solid_operations.insert(target, remap(ops, |g| Some(mapping.get(&g).copied().unwrap_or(g))));
        }
        if let Some(e) = m.elements.get_mut(target) {
            edit_cuts(e, |_, cuts| {
                for op in cuts {
                    if let Some(&new) = mapping.get(op) {
                        *op = new;
                    }
                }
            });
        }
    }
}

fn remap(ops: Vec<Operation>, mut convert: impl FnMut(Guid) -> Option<Guid>) -> Vec<Operation> {
    ops.into_iter().filter_map(|op| Some(Operation { operator: convert(op.operator)?, ..op })).collect()
}

/// Paste and Insert from File share the actual map of imported element IDs.
pub fn transfer(to: &mut Model, from: &Model, ids: &BTreeMap<Id, Id>) {
    for (&source, &target) in ids {
        let Some(ops) = from.solid_operations.get(&from.guid(source)) else { continue };
        let changed = remap(ops.clone(), |g| {
            from.elements.id(g).and_then(|id| ids.get(&id)).map(|&id| to.guid(id)).or_else(|| (to.elements.guid(g) == Some(g)).then_some(g))
        });
        if !changed.is_empty() {
            let guid = to.guid(target);
            to.solid_operations.insert(guid, changed);
        }
    }
}
