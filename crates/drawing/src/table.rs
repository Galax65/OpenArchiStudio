//! What `table` has beside its part in `openarchistudio-model`.

use crate::model::Model;
use crate::pen::Pen;
use crate::render::Drawing;
use crate::render::INK;
use crate::render::Prim;
use crate::render::Rgb;
use crate::sheet;
pub use openarchistudio_model::table::*;

/// Draw `t` in `d`: its title, its heading, its rows, its rules and a legend's samples.
pub fn draw(d: &mut Drawing, m: &Model, t: &Table) {
    let sh = shown(m, t);
    let heights = row_heights(t, &sh);
    let width: f64 = sh.widths.iter().sum();
    let total = sh.title_height + heights.iter().sum::<f64>();
    let (x, y) = d.view.px(t.at);
    let k = d.px(sheet::DENSITY as f32);
    let origin = (x, y);
    let point = |dx: f64, dy: f64| (origin.0 + dx as f32 * k, origin.1 + dy as f32 * k);
    let rule = |d: &mut Drawing, a: (f32, f32), b: (f32, f32), pen: Pen| {
        d.stroke(vec![a, b], pen, INK, None, false);
    };
    if !t.title.trim().is_empty() {
        let h = (t.style.title_height * sheet::DENSITY) as f32;
        d.text(&t.title, point(width / 2.0, sh.title_height / 2.0), h, INK);
        rule(d, point(0.0, sh.title_height), point(width, sh.title_height), Pen::MEDIUM);
    }
    // The rows, a heading first when there is one.
    let mut rows: Vec<(Vec<String>, bool)> = Vec::new();
    if !sh.headings.is_empty() {
        rows.push((sh.headings.clone(), true));
    }
    rows.extend(sh.rows.iter().cloned().map(|r| (r, false)));
    let mut top = sh.title_height;
    for (i, ((row, heading), height)) in rows.iter().zip(&heights).enumerate() {
        if *heading && t.style.heading_fill {
            let ring = vec![point(0.0, top), point(width, top), point(width, top + height), point(0.0, top + height)];
            d.push(Prim::Fill { alpha: 255, rings: vec![ring], color: Rgb(238, 238, 238) });
        }
        let mut left = 0.0;
        let heading_rows = usize::from(!sh.headings.is_empty());
        for (c, (text, cw)) in row.iter().zip(&sh.widths).enumerate() {
            let model_row = if i < heading_rows { usize::MAX } else { i - heading_rows };
            if at_covered(&t.merges, model_row, c) {
                continue;
            }
            let span = t.merges.iter().find(|m| m.row == model_row && m.col == c).map_or(1, |m| m.span);
            let merged: f64 = sh.widths.iter().skip(c).take(span).sum();
            {
                let pad = t.style.padding();
                let h = (t.style.text_height * sheet::DENSITY) as f32;
                let lines = wrap(text, merged - 2.0 * pad, t.style.text_height);
                let line_height = t.style.line();
                let block = lines.len() as f64 * line_height;
                let first = ((*height - block) / 2.0).max(pad * 0.5) + line_height / 2.0;
                for (n, line) in lines.iter().enumerate() {
                    let lw = text_width(line, t.style.text_height);
                    let dy = first + n as f64 * line_height;
                    let mut x = left;
                    if sh.legend && !*heading && c == 0 {
                        // A legend's sample: a small framed patch before the name; the name is
                        // centred in the room that is left after it.
                        let sample = 7.0;
                        let box_at = (left + pad * 0.5, top + pad * 0.5);
                        let ring = vec![
                            point(box_at.0, box_at.1),
                            point(box_at.0 + sample, box_at.1),
                            point(box_at.0 + sample, box_at.1 + sample * 0.7),
                            point(box_at.0, box_at.1 + sample * 0.7),
                        ];
                        d.stroke(ring.clone(), Pen::FINE, INK, None, true);
                        d.stroke(vec![ring[0], ring[2]], Pen::HAIRLINE, INK, None, false);
                        let room = (merged - sample - pad).max(lw);
                        x += sample + pad + (room - lw) / 2.0;
                    } else {
                        x += (merged - lw) / 2.0;
                    }
                    d.text(line, point(x + lw / 2.0, top + dy), h, INK);
                }
            }
            if span > 1 {
                left += merged;
            } else {
                left += cw;
            }
        }
        top += height;
    }
    // The frame, the rules under the heading and every row, and the columns.
    let border = point(0.0, 0.0);
    let end = point(width, total);
    d.stroke(vec![border, (end.0, border.1), end, (border.0, end.1)], Pen::HEAVY, INK, None, true);
    let mut top = sh.title_height;
    let heading_rows = usize::from(!sh.headings.is_empty());
    for (i, height) in heights.iter().enumerate() {
        top += height;
        if i + 1 < heights.len() {
            let pen = if i < heading_rows { t.style.heading_pen } else { Pen::FINE };
            rule(d, point(0.0, top), point(width, top), pen);
        }
    }
    // Vertical rules, stopping at a merged cell's span.
    let mut rows: Vec<(Vec<String>, bool)> = Vec::new();
    if !sh.headings.is_empty() {
        rows.push((sh.headings.clone(), true));
    }
    rows.extend(sh.rows.iter().cloned().map(|r| (r, false)));
    let mut top = sh.title_height;
    for (i, ((_, _), height)) in rows.iter().zip(&heights).enumerate() {
        let model_row = if i < heading_rows { usize::MAX } else { i - heading_rows };
        let mut left = 0.0;
        for (c, width) in sh.widths.iter().enumerate().take(sh.widths.len().saturating_sub(1)) {
            left += *width;
            let inside = t.merges.iter().any(|m| m.row == model_row && c >= m.col && c + 1 < m.col + m.span);
            if !inside {
                rule(d, point(left, top), point(left, top + height), Pen::FINE);
            }
        }
        top += height;
    }
}
