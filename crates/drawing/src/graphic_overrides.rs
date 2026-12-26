//! What `graphic_overrides` has beside its part in `openarchistudio-model`.

use crate::graphics;
use crate::model::Element;
use crate::model::Guid;
use crate::model::Model;
use crate::render::Drawing;
use crate::render::Part;
use crate::render::Prim;
use crate::render::Rgb;
pub use openarchistudio_model::graphic_overrides::*;

impl Drawing {
    /// Resolve indexed colours after the view's palette. A drawing may have
    /// its own palette, so the caller re-runs this pass after changing pens.
    pub(crate) fn apply_graphics(&mut self, m: &Model, key: Guid) {
        let rules = m.graphic_rules(key);
        if rules.is_empty() {
            return;
        }
        let k = self.paper_density();
        let scale = self.view.scale as f32;
        let mut last = None;
        let mut selected = Vec::new();
        for ((p, &owner), &part) in self.prims.iter_mut().zip(&self.owners).zip(&self.parts) {
            let Some(id) = owner else { continue };
            let Some(e) = m.elements.get(id) else { continue };
            if last != owner {
                last = owner;
                selected.clear();
                selected.extend(rules.iter().rev().filter_map(|r| r.pick(m, key, id, e)));
            }
            if matches!(part, Part::Picture) {
                continue;
            }
            let drafting = matches!(e, Element::FilledRegion(_));
            let cut = matches!(part, Part::Cut);
            for &r in &selected {
                if r.hide_contours
                    && r.contour_scope.applies(cut, drafting)
                    && matches!(part, Part::Projection | Part::Cut | Part::IndexedPen(_))
                    && graphics::is_model(graphics::category_of(m, e))
                    && matches!(p, Prim::Line { .. })
                {
                    *p = Prim::Fill { alpha: 0, rings: Vec::new(), color: Rgb(0, 0, 0) };
                    break;
                }
                if matches!(part, Part::Pattern) {
                    if !drafting
                        && let Some(ink) = r.foreground.filter(|_| r.foreground_scope.applies(cut, drafting))
                        && let Some(rgb) = ink.rgb(m, key, e)
                    {
                        recolour(p, rgb, None)
                    }
                    continue;
                }
                if drafting && matches!(p, Prim::Fill { .. }) {
                    continue;
                }
                if let Some(line) = &r.line
                    && let Prim::Line { dash, .. } = p
                {
                    if line.is_empty() {
                        *dash = None
                    } else if let Some(pattern) = m.line_patterns.get(line) {
                        *dash = pattern.dash(if pattern.model_size { scale } else { k });
                    }
                }
                let marked = matches!(part, Part::Text | Part::IndexedPen(_) | Part::LinePattern);
                if (marked || matches!(p, Prim::Text { .. } | Prim::Line { .. }))
                    && let Some(ink) = r.pen
                    && let Some(c) = ink.rgb(m, key, e)
                {
                    let width = if !r.color_only
                        && let Ink::Pen(n) = ink
                    {
                        m.pen_sets.sets.get(&m.pen_set(key)).and_then(|s| s.entry(n as u8)).map(|p| p.mm as f32 * k)
                    } else {
                        None
                    };
                    recolour(p, c, width);
                }
            }
        }
    }
}
