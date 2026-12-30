//! What `pen_sets` has beside its part in `openarchistudio-model`.

use crate::model::Element;
use crate::model::Model;
use crate::render::Drawing;
use crate::render::Prim;
pub use openarchistudio_model::pen_sets::*;

impl Drawing {
    pub(crate) fn apply_set(&mut self, m: &Model, key: u32, layout: bool) {
        // Without a set, only what somebody gave a pen has one: the standard pens'. The rest keeps its line weights and colours.
        let given = !m.pen_sets.sets.contains_key(&key);
        let set = m.pen_sets.sets.get(&key).unwrap_or_else(|| standard());
        let book = &m.pen_sets;
        use crate::render::Part;
        let indexed = |p: &Part| matches!(p, Part::IndexedPen(_) | Part::PaperPen(_) | Part::Hatch { pen: 1.., .. });
        if given && book.numbers.is_empty() && book.outlines.is_empty() && !self.parts.iter().any(indexed) {
            return;
        }
        let k = self.paper_density();
        let mut prev = None;
        let mut number = None;
        let mut viewport = false;
        let mut fillable = false;
        let mut boundary = None;
        let mut text = false;
        for (i, ((p, &owner), &weight)) in self.prims.iter_mut().zip(&self.owners).zip(&self.pens).enumerate() {
            if prev != owner {
                prev = owner;
                number = owner.and_then(|id| m.element_pen(id));
                boundary = owner.and_then(|id| m.pen_sets.outlines.get(&m.guid(id)).copied());
                fillable = owner.is_some_and(|id| {
                    matches!(
                        m.elements.get(id),
                        Some(Element::FilledRegion(_) | Element::Text(_) | Element::DetailLine(_) | Element::Dimension3D(_))
                    )
                });
                text = owner.is_some_and(|id| matches!(m.elements.get(id), Some(Element::Text(_))));
                viewport = layout && owner.is_some_and(|id| matches!(m.elements.get(id), Some(Element::Viewport(_))));
            }
            if viewport || self.parts.get(i) == Some(&crate::render::Part::Paper) {
                continue;
            }
            if let Some(Part::IndexedPen(index) | Part::PaperPen(index) | Part::Hatch { pen: index, .. }) = self.parts.get(i) {
                if let Some(pen) = set.entry(*index).filter(|_| !given || text) {
                    apply(p, pen, k, true);
                }
                continue;
            }
            // An unnumbered stroke still belongs to the line style, including
            // any custom RGB, scale-dependent weight or graphic override.
            let index = if matches!(p, Prim::Line { .. }) && !self.parts.get(i).is_some_and(|part| part.is_pattern()) {
                boundary.or(number)
            } else {
                number
            };
            if let Some(pen) = index.and_then(|i| set.entry(i)) {
                apply(p, pen, k, fillable || weight.is_some());
            }
        }
    }
}
