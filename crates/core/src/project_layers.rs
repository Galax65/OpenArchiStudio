//! What `project_layers` has beside its part in `openarchistudio-model`.

use crate::model::Changed;
use crate::model::Id;
use crate::model::Model;
pub use openarchistudio_exchange::project_layers::*;

// Locks are scoped to the view in which the user is editing. Validate actual changes,
// including deletions through hosts, before the engine commits its undo step.
pub(crate) fn keep(s: &mut crate::engine::Session, before: &Model, first: Id, cmd: &str) -> Result<(), String> {
    let (view, target) = s.layer_context;
    let active = view.and_then(|id| before.layer_state(id));
    if let Some(state) = active.filter(|c| !c.locked.is_empty())
        && cmd != "layers"
    {
        let changed = match s.model.elements.changed_since(&before.elements) {
            Changed::Ids(ids) => ids,
            Changed::All => before.elements.keys().copied().collect(),
        };
        for id in changed {
            if let Some(old) = before.elements.get(id)
                && assignable(old)
                && state.locked.contains(&before.project_layer(id))
                && s.model.elements.get(id) != Some(old)
            {
                return Err(format!("Layer locked: {}", before.project_layers.catalogue.layers[&before.project_layer(id)].name));
            }
        }
    }
    // Only removal or reassignment of an old GUID can orphan a layer
    // entry. A move generally touches one id, even in a very large project.
    let prune = !s.model.project_layers.same_allocation(&before.project_layers)
        || match s.model.elements.changed_since(&before.elements) {
            Changed::All => true,
            Changed::Ids(ids) => ids.iter().any(|&id| before.elements.guid(id).is_some_and(|g| s.model.elements.guid(id) != Some(g))),
        };
    if prune {
        if !s.model.project_layers.members.is_empty() && s.model.project_layers.members.keys().any(|g| s.model.elements.id(*g).is_none()) {
            let m = s.model_mut();
            m.project_layers.members.retain(|g, _| m.elements.id(*g).is_some());
        }
        if s.model.project_layers.display_order.keys().any(|g| s.model.elements.id(*g).is_none()) {
            let m = s.model_mut();
            m.project_layers.display_order.retain(|g, _| m.elements.id(*g).is_some());
        }
        if s.model.project_layers.overrides.element_filters.keys().any(|g| s.model.elements.id(*g).is_none()) {
            let m = s.model_mut();
            m.project_layers.overrides.element_filters.retain(|g, _| m.elements.id(*g).is_some());
        }
        if s.model.project_layers.overrides.drawing_filters.keys().any(|g| s.model.elements.id(*g).is_none()) {
            let m = s.model_mut();
            m.project_layers.overrides.drawing_filters.retain(|g, _| m.elements.id(*g).is_some());
        }
        if s.model.project_layers.overrides.assigned.keys().any(|g| s.model.elements.id(*g).is_none()) {
            let m = s.model_mut();
            m.project_layers.overrides.assigned.retain(|g, _| m.elements.id(*g).is_some());
        }
    }
    // Duplicating a view preserves the source annotations' layers, including hidden ones.
    if view.is_none() || first >= s.model.next_id || matches!(cmd, "layers" | "duplicate_view") {
        return Ok(());
    }
    let mut add = Vec::new();
    for id in first..s.model.next_id {
        let Some(_) = s.model.elements.get(id).filter(|e| assignable(e)) else { continue };
        if s.model.layer_owner(id) != id {
            if active.is_some_and(|c| c.locked.contains(&s.model.project_layer(id))) {
                return Err("Layer of host wall is locked".into());
            }
            continue;
        }
        let layer = target.filter(|k| s.model.project_layers.catalogue.layers.contains_key(k)).unwrap_or_else(|| s.model.project_layer(id));
        if active.is_some_and(|c| c.locked.contains(&layer) || c.hidden.contains(&layer)) {
            return Err(format!("Layer hidden or locked: {}", s.model.project_layers.catalogue.layers[&layer].name));
        }
        if target.is_some() {
            add.push((s.model.guid(id), layer));
        }
    }
    if !add.is_empty() {
        s.model_mut().project_layers.members.extend(add);
    }
    Ok(())
}
