//! Coordinate feedback stays by the pointer while a typed constraint can
//! move the actual endpoint a long way off screen.
use super::*;

pub(super) fn draw(p: &Painter, cursor: Pos2, fields: &[(&str, &str, bool)], focus: Option<usize>, caret: bool, avoid: [Option<Rect>; 2]) {
    let c = pal();
    let fill = canvas_pal().accent;
    let selected = if crate::style::contrast(fill, Color32::WHITE) >= 4.5 { Color32::WHITE } else { Color32::BLACK };
    let font = FontId::proportional(12.5);
    let measure = |s: &str| p.layout_no_wrap(s.to_owned(), font.clone(), c.text).size().x;
    let label = fields.iter().map(|(name, _, _)| measure(name)).fold(0., f32::max);
    let value = fields.iter().map(|(_, value, _)| measure(value)).fold(63., f32::max);
    let clip = p.clip_rect().shrink(4.);
    let size = vec2((label + value + 53.).min(clip.width()), 22. * fields.len() as f32 + 6.);
    if size.x < 70. || size.y > clip.height() {
        return;
    }
    let mut best = None;
    for offset in [vec2(20., 25.), vec2(20., -size.y - 24.), vec2(-size.x - 20., 25.), vec2(-size.x - 20., -size.y - 24.)] {
        let q = cursor + offset;
        let r = Rect::from_min_size(
            pos2(
                q.x.clamp(clip.left(), (clip.right() - size.x).max(clip.left())),
                q.y.clamp(clip.top(), (clip.bottom() - size.y).max(clip.top())),
            ),
            size,
        );
        let penalty = u8::from(r.expand(10.).contains(cursor)) * 4
            + u8::from(avoid[0].is_some_and(|a| a.intersects(r))) * 2
            + u8::from(avoid[1].is_some_and(|a| a.intersects(r)));
        if best.is_none_or(|(old, _)| penalty < old) {
            best = Some((penalty, r));
        }
        if penalty == 0 {
            break;
        }
    }
    let Some((_, r)) = best else { return };
    p.rect_filled(r.translate(vec2(1., 2.)), 3., Color32::from_black_alpha(30));
    p.rect(r, 2., c.surface, Stroke::new(1., c.border), StrokeKind::Inside);
    let p = p.with_clip_rect(r.shrink(1.));
    for (i, &(name, number, locked)) in fields.iter().enumerate() {
        let y = r.top() + 14. + 22. * i as f32;
        let x = r.left() + 14.;
        let on = focus == Some(i);
        let color = if on || locked { c.accent_ink } else { c.text };
        let row = Rect::from_min_max(pos2(x + label + 19., y - 10.), pos2(r.right() - 3., y + 10.));
        if on {
            p.rect_filled(row, 1., fill);
        }
        let pen = Stroke::new(1.35, color);
        let stroke = |a, b| p.line_segment([pos2(x, y) + a, pos2(x, y) + b], pen);
        if name == "X" || name == "Y" {
            let d = if name == "X" { vec2(6., 0.) } else { vec2(0., -6.) };
            stroke(-d, d);
            for s in [-1., 1.] {
                stroke(d, d * 0.4 + d.rot90() * (s * 0.55));
            }
        } else if i == 1 {
            stroke(vec2(-6., 5.), vec2(6., 5.));
            stroke(vec2(-6., 5.), vec2(3., -6.));
            stroke(vec2(1., 5.), vec2(0., 1.5));
            stroke(vec2(0., 1.5), vec2(-1.5, 0.));
        } else {
            stroke(vec2(-6., 0.), vec2(6., 0.));
            for s in [-1., 1.] {
                stroke(vec2(s * 5. - 1., 3.), vec2(s * 5. + 1., -3.));
            }
        }
        p.text(pos2(x + 13., y), Align2::LEFT_CENTER, name, font.clone(), color);
        let end = pos2(row.right() - 8., y);
        let ink = if on { selected } else { color };
        if row.is_positive() {
            p.with_clip_rect(row).text(end, Align2::RIGHT_CENTER, number, font.clone(), ink);
            if caret && on {
                p.line_segment([end + vec2(2., -7.), end + vec2(2., 7.)], Stroke::new(1., ink));
            }
        }
        if locked && !on {
            p.circle_filled(pos2(row.left() + 4., y), 2., c.accent);
        }
    }
}
