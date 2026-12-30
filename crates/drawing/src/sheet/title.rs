//! Custom titles are drawn after the viewport ink. A cached or frozen
//! drawing never owns its lettering, position or displayed scale.
use super::*;
use crate::{model::ViewportTitle, object::Align, text::Layout};

pub(super) struct Title {
    name: Layout,
    scale: Option<Layout>,
    at: P2,
    end: f64,
    rule: Option<(u8, P2, P2)>,
    pen: u8,
}

impl Title {
    pub(super) fn new(m: &Model, vp: &Viewport, style: &ViewportTitle, across: f64, up: f64) -> Self {
        let centre = P2(0., up) + style.offset;
        let half = style.width.map_or(across, |w| w / 2.);
        let end = centre.0 + half;
        let rule = style.line_pen.map(|p| (p, P2(centre.0 - half, centre.1), P2(end, centre.1)));
        let lettering = style.lettering();
        let write = |text: &str| crate::text::layout(&lettering, text, &[]);
        let name = if style.text.is_empty() { write(&viewport_title(m, vp.view, vp.detail_number)) } else { write(&style.text) };
        let scale = style.show_scale.then(|| write(&m.units.scale(vp.scale).replace(" : ", ":")));
        let x = match style.align {
            Align::Right => end - name.width,
            Align::Center => centre.0 - name.width / 2.,
            _ => centre.0 - half,
        };
        // Reserve half a cap height between the two runs while leaving
        // a short name exactly centred, even if the scale changes.
        let x = scale.as_ref().map_or(x, |s| x.min(end - s.width - style.size * 0.5 - name.width));
        let at = P2(x, centre.1 + 1.07 * style.size);
        Self { name, scale, at, end, rule, pen: style.pen }
    }

    pub(super) fn include(&self, frame: &mut [f64; 4]) {
        let mut add = |P2(x, y): P2| {
            frame[0] = frame[0].min(x);
            frame[1] = frame[1].min(y);
            frame[2] = frame[2].max(x);
            frame[3] = frame[3].max(y);
        };
        add(self.at);
        add(self.at + P2(self.name.width, -self.name.height));
        if let Some(s) = &self.scale {
            add(P2(self.end, self.at.1));
            add(P2(self.end - s.width, self.at.1 - s.height));
        }
        if let Some((_, a, b)) = self.rule {
            add(a);
            add(b);
        }
    }

    pub(super) fn draw(&self, d: &mut Drawing, m: &Model, centre: P2) {
        // The layout pass leaves all viewport-owned primitives alone,
        // because the drawing itself already uses its own pen set.
        let palette = m.pens_of(m.pen_sets.layout);
        let ink = |d: &mut Drawing, begin: usize, index| {
            let k = d.paper_density();
            if let Some(entry) = palette.entry(index) {
                for prim in &mut d.prims[begin..] {
                    crate::pen_sets::apply(prim, entry, k, true);
                }
                d.pens[begin..].fill(None);
            }
        };
        let begin = d.prims.len();
        if let Some((pen, a, b)) = self.rule {
            d.part(Part::IndexedPen(pen));
            d.line(&[a + centre, b + centre], Pen::PROJECTION, INK, false);
            ink(d, begin, pen);
        }
        let begin = d.prims.len();
        let mut write = |layout: &Layout, x| {
            let at = d.view.px(centre + P2(x, self.at.1));
            render::lettering(d, layout, render::NoteFrame { at, k: DENSITY as f32, angle: 0. }, INK);
        };
        write(&self.name, self.at.0);
        if let Some(scale) = &self.scale {
            write(scale, self.end - scale.width);
        }
        ink(d, begin, self.pen);
        d.part(Part::Projection);
    }
}
