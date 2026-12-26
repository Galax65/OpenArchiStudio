//! What `sheet` has for the crates below `openarchistudio-drawing`, which holds the rest of it.

use crate::language::Language;
use crate::model::Element;
use crate::model::Key;
use crate::model::Model;
use crate::model::Viewport;
use openarchistudio_i18n::msg;

/// Paper px per mm in a sheet's drawing: plan lettering 10 px tall comes out 2 mm on paper.
pub const DENSITY: f64 = 5.0;

/// The scale a title block's `{SCALE}` gives: its views' (`1 : 100`), when they share one, else "AS INDICATED", in `language`.
fn scale_value(views: &[&Viewport], language: Language, units: crate::units::Units) -> String {
    match views.split_first() {
        None => String::new(),
        Some((first, rest)) if rest.iter().all(|v| v.scale == first.scale) => units.scale(first.scale),
        Some(_) => language.word(msg!("AS INDICATED")).into(),
    }
}

/// The scale of sheet `id`'s views, as its title block's Scale letters it: theirs (`1 : 100`) when they share one, else "AS
/// INDICATED", in the project's language; nothing for none.
pub fn scale_text(m: &Model, id: impl Key) -> String {
    let guid = m.guid(id);
    let scaled: Vec<&Viewport> = m
        .on_sheet(id)
        .into_iter()
        .filter_map(|v| match m.elements.get(v) {
            Some(Element::Viewport(vp)) if vp.sheet == guid && !matches!(m.elements.get(vp.view), Some(Element::Schedule(_))) => Some(vp),
            _ => None,
        })
        .collect();
    scale_value(&scaled, m.language, m.units)
}
