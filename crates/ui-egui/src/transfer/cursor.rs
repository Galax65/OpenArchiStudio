//! Draw at the actual tip. Fill indicates where the snap landed, independent of theme and scale.
use super::{Held, Transfer};
use crate::style::pal;
use egui::{Color32, CursorIcon, Id as UiId, LayerId, Order, Pos2, Shape, Stroke, Ui, vec2};
use openarchistudio_core::model::{Id, Model};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hit {
    Area,
    Edge,
    Reference,
    Node,
}

impl Held {
    pub(crate) fn cursor(&mut self, ui: &Ui, at: Pos2, mode: Transfer, model: &Model, owner: Option<Id>, hit: Hit) {
        let ctx = ui.ctx();
        if mode == Transfer::Inject {
            self.hover = Some(at);
        }
        if ctx.layer_id_at(at).is_some_and(|id| id.order > ui.layer_id().order) {
            return;
        }
        let target = owner.and_then(|id| model.elements.get(id));
        let blocked = mode == Transfer::Inject
            && (self.project != Some(model.uid)
                || self.reply.as_ref().is_none_or(|r| target.is_some_and(|e| r["category"] != e.category()))
                || owner.is_some_and(|id| model.is_pinned(id)));
        let valid = target.is_some() && !blocked;
        ctx.set_cursor_icon(CursorIcon::None);
        let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, UiId::new("transfer-cursor")));
        let ink = if blocked && target.is_some() { pal().error } else { pal().text };
        let paper = pal().surface;
        let fill = pal().accent_ink;
        let point = |s: f32, n: f32| at + vec2(s + n, n - s) * std::f32::consts::FRAC_1_SQRT_2;
        let line = |a, b, w, c| {
            painter.line_segment([a, b], Stroke::new(w, c));
        };
        let bar = |a, b, r: f32, color, outline| {
            let pts = vec![point(a, -r), point(b, -r), point(b, r), point(a, r)];
            painter.add(Shape::convex_polygon(pts, color, outline));
        };
        let syringe = mode == Transfer::Inject;
        let base = if syringe { 10.0 } else { 5.0 };
        let end = if syringe { 27.0 } else { 22.0 };
        for (c, w) in [(paper, 4.5), (ink, 1.7)] {
            line(at, point(base, 0.), w, c);
            if syringe {
                line(point(end, 0.), point(34., 0.), w, c);
                line(point(34., -4.), point(34., 4.), w, c);
            } else {
                line(point(end, 0.), point(30., 0.), w + 5., c);
            }
            line(point(end, -6.5), point(end, 6.5), w, c);
            bar(base, end, 4., paper, Stroke::new(w, c));
        }
        if valid {
            let last = match hit {
                Hit::Node => end - 1.,
                Hit::Reference | Hit::Area => (base + end) / 2.,
                Hit::Edge => base,
            };
            if hit != Hit::Edge {
                bar(base + 1., last, 2.7, fill, Stroke::NONE);
            }
            if matches!(hit, Hit::Reference | Hit::Edge) {
                for i in (if hit == Hit::Reference { 2 } else { 0 })..4 {
                    let s = base + 2.0 + i as f32 * 3.5;
                    line(point(s, -2.8), point(s + 2., 2.8), 1., ink);
                }
            }
        }
        if syringe {
            for i in 0..3 {
                let s = base + 4. + i as f32 * 4.;
                line(point(s, 4.), point(s, 2.), 1., ink);
            }
        }
        if blocked && target.is_some() {
            let c = at + vec2(23., -5.);
            painter.circle(c, 5., paper, Stroke::new(1.7, ink));
            line(c - vec2(3., 3.), c + vec2(3., 3.), 1.7, ink);
        } else if valid {
            painter.circle(at, 2.25, fill, Stroke::new(1., paper));
        } else {
            painter.circle(at, 1.5, Color32::TRANSPARENT, Stroke::new(1., ink));
        }
    }
}
