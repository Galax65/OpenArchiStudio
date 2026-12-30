//! Construction display and library settings of a vertical section or
//! elevation. The same wall cut must remain open with either reduced
//! display mode. The outline switch applies to the floor plan only.

use super::{Look, Model};
use crate::model_options::Showing;
use std::borrow::Cow;

pub(super) fn drawing(m: &Model, view: impl crate::ids::Key) -> (Cow<'_, Model>, Look) {
    let look = look(m, Look::of(m, view));
    (model(m, &look), look)
}

/// Hide just the inserts in the drawing look. Keeping them in the model
/// preserves host cuts, custom reveals and dimension references.
pub(super) fn look(m: &Model, look: Look) -> Look {
    let display = m.model_options.construction(look.model_options_id.or(m.model_options.model));
    if display.doors.showing == Showing::Full && display.windows.showing == Showing::Full && display.skylights.showing == Showing::Full {
        return look;
    }
    let hidden = m
        .elements
        .iter()
        .filter_map(|(&id, e)| {
            let reduced = if m.plan_symbol(id).is_some_and(|s| s.skylight) {
                display.skylights.showing != Showing::Full
            } else {
                display.aperture(e)?.showing != Showing::Full
            };
            (reduced && look.shows(id)).then_some(id)
        })
        .collect();
    look.without(&hidden)
}

/// Reuse wall solids unless the view changes cuts, member detail or library geometry.
pub(super) fn model<'a>(m: &'a Model, look: &Look) -> Cow<'a, Model> {
    m.with_geometry_options(look.model_options_id)
}
