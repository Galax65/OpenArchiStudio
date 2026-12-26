//! What `render` has for the crates below `openarchistudio-drawing`, which holds the rest of it.

use crate::model::Element;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Model;
pub use openarchistudio_parametric::render::*;

mod labels;
pub use labels::{align_lines, align_paragraphs, component_label, placed_label, symbol_lettering, typed_label};

pub const PAPER: Rgb = Rgb(255, 255, 255);

/// The tags that may be in plan `key` of `level` with no view of their own, by id: those of what is of the level
/// (`Model::level_of`), what points at it, the doors and windows in its walls, the railings on its stairs and ramps, and
/// the annotation in its plan views.
pub fn tags_of_level(m: &Model, lookup: &crate::derived::Lookup, level: Guid) -> std::collections::BTreeSet<Id> {
    // Kept with the model for the state of its elements: a plan asks at each draw, a snap at each move of the pointer.
    let kept = m.derived.level_tags(&m.elements, level, || find_tags_of_level(m, lookup, level));
    #[cfg(any(test, feature = "oracles"))]
    if crate::oracles::held() {
        assert_eq!(*kept, find_tags_of_level(m, lookup, level), "the kept tags of a level aren't those found again");
    }
    (*kept).clone()
}

/// [`tags_of_level`] found.
fn find_tags_of_level(m: &Model, lookup: &crate::derived::Lookup, level: Guid) -> std::collections::BTreeSet<Id> {
    let mut hosts: Vec<Id> = lookup.referrers(&level).collect();
    let mut more = Vec::new();
    for &id in &hosts {
        if matches!(m.elements.get(id), Some(Element::Wall(_) | Element::Stair(_) | Element::Ramp(_) | Element::PlanView(_))) {
            more.extend(lookup.referrers(&m.guid(id)));
        }
    }
    hosts.extend(more);
    hosts
        .into_iter()
        .flat_map(|h| lookup.referrers(&m.guid(h)).collect::<Vec<_>>())
        .filter(|id| matches!(m.elements.get(*id), Some(Element::Tag(t)) if t.view.is_none()))
        .collect()
}

/// A dash, 2 mm on and 1 mm off on the paper.
pub const DASHED: [f32; 2] = [10.0, 5.0];

/// `pattern`'s on and off lengths, pixels of a sheet's drawing, at `k` times them: none, so a solid line, where a repeat would be
/// under two pixels or isn't a number, as a line pattern's is.
pub fn on_paper(pattern: &[f32], k: f32) -> Option<Vec<f32>> {
    let dash: Vec<f32> = pattern.iter().map(|x| x * k).collect();
    let repeat: f32 = dash.iter().sum();
    (repeat.is_finite() && repeat >= 2.0 && dash.iter().all(|x| *x >= 0.0)).then_some(dash)
}

#[cfg(test)]
mod tests {

    use crate::units::Units;

    #[test]
    fn spot_elevations_read_signed_heights_in_the_project_units() {
        let text = |units, z| {
            crate::elevation_types::ElevationFormat { units: Some(units), decimals: None }.text(
                z,
                units,
                None,
                &crate::dims::Signs::default(),
            )
        };
        assert_eq!(
            [text(Units::Millimetres, 0.3), text(Units::Millimetres, 3000.0), text(Units::Millimetres, -600.0)],
            ["±0", "+3000", "-600"]
        );
        assert_eq!([text(Units::Metres, 0.0), text(Units::FeetInches, 3000.0)], ["±0.00", "+9'-10 1/8\""]);
    }
}
