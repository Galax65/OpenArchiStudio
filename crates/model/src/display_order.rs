//! Display levels grow towards the reader. A drawing on a layout is one
//! item here, irrespective of how many primitives its source emits.

use crate::model::Element;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Model;
use crate::project_layers::assignable;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

pub(crate) const MIN: u8 = 1;

pub(crate) const MAX: u8 = 14;

fn class(e: &Element) -> u8 {
    match e {
        Element::Viewport(_) | Element::Image(_) => 0,
        Element::Room(_) => 1,
        Element::FilledRegion(_) => 2,
        Element::Component(_) | Element::Stair(_) | Element::Railing(_) => 4,
        Element::DetailLine(_) | Element::RepeatingDetail(_) | Element::Grid(_) | Element::DetailGroup(_) => 5,
        Element::Dimension3D(_)
        | Element::Text(_)
        | Element::Dimension(_)
        | Element::Annotation(_)
        | Element::Tag(_)
        | Element::Spot(_)
        | Element::Table(_)
        | Element::NorthArrow(_) => 7,
        _ => 3,
    }
}

fn standard(e: &Element) -> u8 {
    match e {
        Element::Image(im) if im.front => 11,
        Element::FilledRegion(r) if r.overlay => 7,
        _ => [5, 6, 6, 7, 8, 9, 9, 10][usize::from(class(e))],
    }
}

pub fn sort_key(level: u8, kind: u8) -> u8 {
    level * 8 + kind
}

#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Move {
    Front,
    Forward,
    Backward,
    Back,
}

impl Model {
    pub fn display_level(&self, id: Id) -> Option<u8> {
        let e = self.elements.get(id)?;
        Some(self.project_layers.display_order.get(&self.guid(id)).copied().unwrap_or_else(|| standard(e)))
    }

    pub fn draw_key(&self, id: Id) -> Option<u8> {
        let element = self.elements.get(id)?;
        // Keep a leader and its attached markers with the annotations
        // without changing their level or overriding a higher one.
        let kind = match element {
            Element::DetailLine(l) if l.start_marker.is_some() || l.end_marker.is_some() => 7,
            // In plan, covers sit below the drafting strokes at their
            // own level. Cut columns and annotations still cover axes.
            Element::DetailLine(l) if matches!(self.elements.get(l.view), Some(Element::Level(_) | Element::PlanView(_))) => 6,
            Element::FilledRegion(r)
                if r.overlay && matches!(self.elements.get(r.view), Some(Element::Level(_) | Element::PlanView(_))) =>
            {
                5
            }
            // A page hatch and its boundary precede page linework at
            // the same level. A leader's marker on the model plane
            // still covers its shaft.
            Element::FilledRegion(r) if matches!(self.elements.get(r.view), Some(Element::Sheet(_))) => class(element),
            // A projection cover erases the model, including cuts, but
            // leaves hand-drawn boundaries at the same level visible.
            Element::FilledRegion(r) if r.overlay || self.region_types.get(&r.type_name).is_some_and(|t| t.masking) => {
                match self.elements.get(r.view) {
                    Some(Element::View3D(_) | Element::Section(_) | Element::Elevation(_)) => 4,
                    _ => 6,
                }
            }
            _ => class(element),
        };
        Some(sort_key(self.display_level(id)?, kind))
    }

    fn display_space(&self, id: Id) -> Option<Guid> {
        let e = self.elements.get(id)?;
        match e {
            Element::Viewport(v) => Some(v.sheet),
            Element::Dimension3D(d) => Some(d.view),
            Element::Image(im) => Some(im.view.unwrap_or(im.level)),
            _ => self.annotation_plan(e).or_else(|| self.plan_home(id, None)),
        }
    }

    // Only the other elements sharing the drawing determine how far
    // "front"/"back" have to travel. Offsets within the selection survive,
    // except where one of the fourteen hard limits has been reached.
    pub fn stack_move(&mut self, ids: &[Id], view: Option<Id>, action: Move) {
        let selected: BTreeSet<_> = ids.iter().copied().collect();
        let levels: BTreeMap<_, _> = selected.iter().filter_map(|&id| Some((id, self.display_level(id)?))).collect();
        let offset = match action {
            Move::Forward => 1,
            Move::Backward => -1,
            Move::Front | Move::Back => {
                let mut spaces: BTreeSet<_> = selected.iter().filter_map(|&id| self.display_space(id)).collect();
                if let Some(view) = view {
                    spaces.insert(self.guid(view));
                    spaces.insert(self.plan_source(view));
                    if let Some(level) = self.plan_level(view) {
                        spaces.insert(self.guid(level));
                    }
                }
                // A section or a 3D document still has the model beneath
                // its markup even when the selection is its only 2D element.
                let mut model = None;
                if let Some(view) = view {
                    match self.elements.get(view) {
                        Some(Element::Section(_)) => model = Some(7),
                        Some(Element::View3D(v)) if v.document.is_some() => {
                            let source = v.document.as_ref().map(|d| d.source);
                            model = Some(7);
                            for (&id, element) in self.elements.iter() {
                                if matches!(element,Element::View3D(w) if w.document.as_ref().map(|other|other.source)==source) {
                                    spaces.insert(self.guid(id));
                                }
                            }
                        }
                        _ => {}
                    }
                }
                let peers = self
                    .elements
                    .iter()
                    .filter(|(id, e)| {
                        !selected.contains(*id)
                            && assignable(e)
                            && self.display_space(**id).is_some_and(|g| spaces.contains(&g))
                            && view.is_none_or(|v| self.layer_visible(v, **id))
                    })
                    .filter_map(|(&id, _)| self.display_level(id))
                    .chain(model);
                if matches!(action, Move::Front) {
                    let low = levels.values().min().copied().unwrap_or(MIN);
                    let top = peers.max().unwrap_or(0);
                    (i16::from(top) + 1 - i16::from(low)).max(0)
                } else {
                    let high = levels.values().max().copied().unwrap_or(MAX);
                    let bottom = peers.min().unwrap_or(MAX + 1);
                    (i16::from(bottom) - 1 - i16::from(high)).min(0)
                }
            }
        };
        for (id, level) in levels {
            let target = (i16::from(level) + offset).clamp(i16::from(MIN), i16::from(MAX)) as u8;
            if target != level {
                let guid = self.guid(id);
                self.project_layers.display_order.insert(guid, target);
            }
        }
    }
}
