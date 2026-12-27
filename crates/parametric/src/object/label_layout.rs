//! Shared layout in the units of the given text type, before view or object transforms.

/// Shape a symbol at its actual paper or model size. The returned offsets are in the same units as the type.
pub fn shaped_label(
    types: &std::collections::BTreeMap<String, crate::text::TextType>,
    mark: &crate::object::Mark,
) -> Option<(crate::text::TextType, crate::text::Layout, f64, f64)> {
    use crate::object::{LabelSize, Mark};
    let Mark::Label { height, text, align, layout, .. } = mark else { return None };
    let mut t = layout.own.as_ref().or_else(|| types.get(layout.name.as_ref()?))?.clone();
    if layout.size != LabelSize::Type {
        t.size = *height;
    }
    let (shaped, along, down) = if !layout.paragraphs.is_empty() {
        layout.paragraph_layout(&t, text, *align)
    } else if layout.runs.is_empty() && layout.wrap.is_none() {
        typed_label(&t, text, layout.wrap, *align, layout.valign, &layout.spacing)
    } else {
        let runs = &layout.runs;
        let mut shaped = wrapped_layout(&t, text, runs, layout.wrap);
        if let Some(width) = layout.wrap {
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
    let mut layout = wrapped_layout(t, text, &[], wrap);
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

/// Break after ordinary spaces and tabs. A word joiner adjacent to the
/// proposed break prevents it. Non-breaking spaces are never candidates.
pub(super) fn breakable_at(letters: &[char], i: usize) -> bool {
    matches!(letters.get(i), Some(' ' | '\t')) && !matches!(letters.get(i + 1), Some('\u{2060}' | '\u{feff}'))
}

/// Measure once, preserving character indices for all runs. Only shape a
/// second time if a space actually turns into a line break.
fn wrapped_layout(t: &crate::text::TextType, text: &str, runs: &[crate::text::Run], wrap: Option<f64>) -> crate::text::Layout {
    let shape = |value: &str| crate::text::note_layout(t, value, !runs.is_empty(), runs);
    let initial = shape(text);
    let Some(width) = wrap.filter(|w| *w < initial.width) else { return initial };
    let mut letters: Vec<_> = text.chars().collect();
    let mut changed = false;
    for line in &initial.lines {
        let mut start = 0.;
        let mut space = None;
        let mut content = false;
        for glyph in &line.chars {
            let right = glyph.x + glyph.advance;
            if matches!(glyph.ch, ' ' | '\t') {
                if content && breakable_at(&letters, glyph.index) {
                    space = Some((glyph.index, right));
                }
            } else {
                content = true;
                if right - start > width
                    && let Some((j, next)) = space.take()
                {
                    letters[j] = '\n';
                    changed = true;
                    start = next;
                }
            }
        }
    }
    if changed { shape(&letters.into_iter().collect::<String>()) } else { initial }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::{Align, VAlign};

    #[test]
    fn plan_text_wrapping_keeps_indent_tabs_and_unbreakable_measurements() {
        let t = crate::text::TextType::default();
        let text = "  А  Б\tВ\n100\u{a0}мм 10\u{202f}м";
        let draw = |width| typed_label(&t, text, Some(width), Align::Left, VAlign::Top, &[]).0;
        let lines =
            |layout: crate::text::Layout| layout.lines.iter().map(|l| l.chars.iter().map(|c| c.ch).collect::<String>()).collect::<Vec<_>>();
        assert_eq!(lines(draw(1000.)), ["  А  Б\tВ", "100\u{a0}мм 10\u{202f}м"]);
        let narrow = draw(0.1);
        assert_eq!(narrow.lines.last().unwrap().start, 16);
        assert_eq!(lines(narrow), ["  А ", "Б", "В", "100\u{a0}мм", "10\u{202f}м"]);
    }

    #[test]
    fn plan_text_joiner_guards_the_space_before_a_styled_value() {
        let t = crate::text::TextType::default();
        let runs = [crate::text::Run { from: 5, to: 6, bold: Some(true), ..Default::default() }];
        let layout = wrapped_layout(&t, "A \u{2060}B C", &runs, Some(0.1));
        assert_eq!(layout.lines.len(), 2);
        assert_eq!(layout.lines[0].chars[2].advance, 0.);
        assert_eq!(layout.lines[1].start, 5);
        assert!(layout.lines[1].chars[0].style.bold);
    }
}
