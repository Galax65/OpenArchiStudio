//! Shared lettering for plans, editors and schedule cells.
use super::NoteFrame;
use crate::geom::P2;
use crate::model::Model;

/// Shape a symbol at its actual paper or model size. The returned offsets are in the same units as the type.
pub fn component_label(m: &Model, mark: &crate::object::Mark) -> Option<(crate::text::TextType, crate::text::Layout, f64, f64)> {
    crate::object::label_layout::shaped_label(&m.text_types, mark)
}

/// Place the layout in a y-down view. The two scales convert a model or paper
/// millimetre to the target units, e.g. pixels on screen or model millimetres in a cell.
pub fn placed_label(
    m: &Model,
    mark: &crate::object::Mark,
    at: (f32, f32),
    model_scale: f32,
    paper_scale: f32,
    view_angle: f64,
) -> Option<(crate::text::TextType, crate::text::Layout, NoteFrame)> {
    let crate::object::Mark::Label { layout, .. } = mark else { return None };
    let (t, shaped, along, down) = component_label(m, mark)?;
    let k = if layout.size == crate::object::LabelSize::Model { model_scale } else { paper_scale };
    let angle = -(layout.angle.unwrap_or_default() + view_angle).to_radians() as f32;
    let anchor = NoteFrame { at, k, angle };
    Some((t, shaped, NoteFrame { at: anchor.px((-along, -down)), ..anchor }))
}

/// The strokes used in a component thumbnail or when no text type is available.
pub fn symbol_lettering(mark: &crate::object::Mark) -> Vec<Vec<P2>> {
    use crate::object::{Mark, VAlign};
    let Mark::Label { at, height, text, align, layout } = mark else { return Vec::new() };
    let (s, c) = layout.angle.unwrap_or_default().to_radians().sin_cos();
    let shift = match layout.valign {
        VAlign::Top => -0.5,
        VAlign::Middle => 0.,
        VAlign::Bottom => 0.5,
    } * height;
    let mut lines = crate::object::lettering(text, *at, *height, *align);
    for p in lines.iter_mut().flatten() {
        let P2(x, y) = *p - *at;
        *p = *at + P2(x * c - (y + shift) * s, x * s + (y + shift) * c);
    }
    lines
}

pub use crate::object::label_layout::{align_lines, align_paragraphs, typed_label};
