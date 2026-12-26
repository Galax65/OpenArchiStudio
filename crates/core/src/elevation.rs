//! What `elevation` has beside its part in `openarchistudio-model`.

use crate::engine::Session;
use crate::ids::Changed;
use crate::ids::Id;
use crate::model::Element;
use crate::model::Model;
use crate::model::Section;
pub use openarchistudio_exchange::elevation::*;

/// After a command: every elevation it made or changed looks at its reference, however it was moved, turned or edited.
pub(crate) fn keep(s: &mut Session, before: &Model, verified: bool) {
    let turned = |m: &Model, id: Id| match m.elements.get(id) {
        Some(Element::Elevation(v)) if v.reference.is_some() => {
            let mut v = v.clone();
            settle(&mut v).then_some((id, v))
        }
        _ => None,
    };
    let m = &s.model;
    let fixed: Vec<(Id, Section)> = match (verified, m.changed_since(before)) {
        (true, Changed::Ids(ids)) => ids.into_iter().filter_map(|id| turned(m, id)).collect(),
        _ => m.elements.keys().filter_map(|id| turned(m, *id)).collect(),
    };
    for (id, v) in fixed {
        if let Some(Element::Elevation(old)) = s.model_mut().elements.get_mut(id) {
            *old = v;
        }
    }
}
