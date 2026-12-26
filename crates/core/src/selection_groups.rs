//! What `selection_groups` has beside its part in `openarchistudio-model`.

use crate::model::Id;
use crate::model::Model;
pub use openarchistudio_exchange::selection_groups::*;

pub(crate) fn keep(s: &mut crate::engine::Session, before: &Model, first: Id, cmd: &str) -> Result<(), String> {
    use crate::ids::Changed;
    if !s.model.project_layers.groups.is_empty() {
        let lost = |id: Id| {
            before.elements.guid(id).filter(|k| s.model.project_layers.groups.parent(*k).is_some() && !s.model.elements.contains_key(*k))
        };
        let removed: Vec<_> = match s.model.elements.changed_since(&before.elements) {
            Changed::Ids(ids) => ids.into_iter().filter_map(lost).collect(),
            Changed::All => before.elements.keys().copied().filter_map(lost).collect(),
        };
        if !removed.is_empty() {
            let a = std::sync::Arc::make_mut(&mut s.model_mut().project_layers.groups);
            for k in removed {
                a.forget(k);
            }
        }
    }
    if s.auto_group && matches!(cmd, "wall" | "beam" | "line" | "detail_line" | "polyline" | "model_line") {
        let ids: Vec<_> =
            (first..s.model.next_id).filter(|&id| s.model.elements.get(id).is_some_and(crate::project_layers::assignable)).collect();
        if ids.len() > 1 {
            s.model_mut().group_elements(&ids)?;
        }
    }
    Ok(())
}
