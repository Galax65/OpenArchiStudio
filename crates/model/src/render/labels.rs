//! Shared lettering for plans, editors and schedule cells.
use super::NoteFrame;
use crate::geom::P2;
use crate::model::Model;

/// Shape a symbol at its actual paper or model size. The returned offsets are in the same units as the type.
pub fn component_label(m: &Model, mark: &crate::object::Mark) -> Option<(crate::text::TextType, crate::text::Layout, f64, f64)> {
    use crate::object::{LabelSize, Mark};
    let Mark::Label { height, text, align, layout, .. } = mark else { return None };
    let mut t = layout.own.as_ref().or_else(|| m.text_types.get(layout.name.as_ref()?))?.clone();
    if layout.size != LabelSize::Type {
        t.size = *height;
    }
    let (shaped, along, down) = if !layout.paragraphs.is_empty() {
        layout.paragraph_layout(&t, text, *align)
    } else if layout.runs.is_empty() && layout.wrap.is_none() {
        typed_label(&t, text, layout.wrap, *align, layout.valign, &layout.spacing)
    } else {
        let runs = &layout.runs;
        let mut shaped = crate::text::note_layout(&t, text, true, runs);
        if let Some(width) = layout.wrap {
            // Replace breakable spaces in place. Character indices, explicit breaks,
            // non-breaking spaces and the ranges of font changes all stay intact.
            let mut letters: Vec<_> = text.chars().collect();
            for line in &shaped.lines {
                let mut start = 0.;
                let mut space = None;
                for (offset, glyph) in line.chars.iter().enumerate() {
                    let i = line.start + offset;
                    if matches!(letters.get(i), Some(' ' | '\t')) {
                        space = Some((i, glyph.x + glyph.advance));
                    } else if glyph.x + glyph.advance - start > width
                        && let Some((j, next)) = space.take()
                    {
                        letters[j] = '\n';
                        start = next;
                    }
                }
            }
            shaped = crate::text::note_layout(&t, &letters.into_iter().collect::<String>(), true, runs);
            shaped.width = shaped.width.max(width);
        }
        let along = align_paragraphs(&mut shaped, *align, runs);
        let down = match layout.valign {
            crate::object::VAlign::Top => 0.,
            crate::object::VAlign::Middle => shaped.height / 2.,
            crate::object::VAlign::Bottom => shaped.height,
        };
        (shaped, along, down)
    };
    Some((t, shaped, along, down))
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

/// A label lettered in text type `t`: its layout, its lines aligned by `align` and wrapped at `wrap`, and its point in the
/// layout's millimetres (x right, y down from its top left): how far along its widest line, and how far down (its top, middle
/// or bottom by `valign`).
pub fn typed_label(
    t: &crate::text::TextType,
    text: &str,
    wrap: Option<f64>,
    align: crate::object::Align,
    valign: crate::object::VAlign,
    letter_spacing: &[f64],
) -> (crate::text::Layout, f64, f64) {
    let shown = match wrap {
        Some(w) => wrap_text(t, text, w),
        None => text.to_string(),
    };
    let mut layout = crate::text::layout(t, &shown, &crate::text::styles(t, &shown, false, &[]));
    if !letter_spacing.is_empty() && wrap.is_none() {
        for (line, spacing) in layout.lines.iter_mut().zip(letter_spacing) {
            let gaps = line.chars.len().saturating_sub(1);
            // Paper labels specify tracking to the end of the last cell.
            // Keep the trailing space in the alignment box. No glyph moves
            // relative to the first, and editable auto-text has no fixed box.
            let trailing = if gaps == 0 { 0. } else { line.width * (1. - 1. / t.tracking) / gaps as f64 + spacing * t.size };
            let mut x = 0.;
            for (i, glyph) in line.chars.iter_mut().enumerate() {
                glyph.x = x;
                if i < gaps {
                    glyph.advance = (glyph.advance + spacing * glyph.size).max(glyph.advance * 0.1);
                }
                x += glyph.advance;
            }
            line.width = (x + trailing).max(0.);
        }
        layout.width = layout.lines.iter().map(|l| l.width).fold(0., f64::max);
    }
    let along = align_lines(&mut layout, align);
    let down = match valign {
        crate::object::VAlign::Top => 0.0,
        crate::object::VAlign::Middle => layout.height / 2.0,
        crate::object::VAlign::Bottom => layout.height,
    };
    (layout, along, down)
}

/// Each line of `layout` moved along its widest as `align` says (a centred line in the middle of it, a right-aligned one at
/// its end), and how far along the widest line the text's point is: 0, the middle or the end.
pub fn align_lines(layout: &mut crate::text::Layout, align: crate::object::Align) -> f64 {
    align_paragraphs(layout, align, &[])
}

/// A paragraph override travels with its characters through edits. The
/// first explicit setting in a line applies to all of its character runs.
pub fn align_paragraphs(layout: &mut crate::text::Layout, align: crate::object::Align, mut runs: &[crate::text::Run]) -> f64 {
    let share = |align| match align {
        crate::object::Align::Left => 0.0,
        crate::object::Align::Center => 0.5,
        crate::object::Align::Right => 1.0,
    };
    let wide = layout.width;
    for line in &mut layout.lines {
        while runs.first().is_some_and(|r| r.to <= line.start) {
            runs = &runs[1..];
        }
        let local = runs.iter().take_while(|r| r.from < line.end).find_map(|r| r.align).unwrap_or(align);
        let offset = (wide - line.width) * share(local);
        let by = offset - line.left;
        line.left = offset;
        for c in &mut line.chars {
            c.x += by;
        }
    }
    wide * share(align)
}

/// `text` broken into lines no wider than `width` in the object's millimetres, keeping the lines it has.
fn wrap_text(t: &crate::text::TextType, text: &str, width: f64) -> String {
    let mut out = String::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && crate::text::layout(t, &candidate, &[]).width > width {
                out.push_str(&line);
                out.push('\n');
                line = word.to_string();
            } else {
                line = candidate;
            }
        }
        out.push_str(&line);
        out.push('\n');
    }
    out.pop();
    out
}
