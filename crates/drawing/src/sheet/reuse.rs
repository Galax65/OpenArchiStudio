//! Reuse only a placed plan's ink, never its title, a schedule or the sheet's
//! annotations. A layout rename changes the stamp and can change any sheet list.
//! Cut heads in plans read the layout number, which must stay the same.
use super::{Drawing, Element, Id, Ink, Model, Part, View, Viewport, compose};
use crate::ids::Changed;
use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

/// Spans into the displayed drawing and handles to unrotated ink already
/// admitted to the bounded drawing cache. Never retain a model revision.
pub struct PlacedPlans {
    model: Weak<Model>,
    sheet: Id,
    drawing: Weak<Drawing>,
    slots: BTreeMap<Id, Slot>,
    reused: usize,
}

impl PlacedPlans {
    /// Number of placed plans copied from the preceding revision of this sheet.
    pub fn reused(&self) -> usize {
        self.reused
    }
}

/// A preview has no export layer trace. Printing and export use the complete
/// drawing path. Only names and rigid placements can leave the plan ink intact.
pub fn preview(m: &Arc<Model>, sheet: Id, previous: Option<Arc<PlacedPlans>>) -> Option<(Arc<Drawing>, Arc<PlacedPlans>)> {
    let source = previous.and_then(|page| {
        if page.sheet != sheet || page.slots.is_empty() || !same_sources(page.model.upgrade()?.as_ref(), m) {
            return None;
        }
        let drawing = page.drawing.upgrade()?;
        Some((page, drawing))
    });
    let mut update = Update { source, slots: BTreeMap::new(), reused: 0 };
    let (drawing, _) = compose(m, sheet, Some(&mut update))?;
    // A model edit may clear even the previous revision's derived cache.
    // Take handles only after composition, so evicted entries stay evicted.
    for (&id, slot) in &mut update.slots {
        slot.ink = m.derived.drawings.get(m, id);
    }
    let drawing = Arc::new(drawing);
    let plans =
        PlacedPlans { model: Arc::downgrade(m), drawing: Arc::downgrade(&drawing), sheet, slots: update.slots, reused: update.reused };
    Some((drawing, Arc::new(plans)))
}

fn same_sources(old: &Model, m: &Model) -> bool {
    if old.uid != m.uid || !m.clouds.is_empty() {
        return false;
    }
    let Changed::Ids(changed) = m.changed_since(old) else { return false };
    changed.into_iter().all(|id| {
        if m.elements.guid(id) != old.elements.guid(id) {
            return false;
        }
        if let (Some(Element::Viewport(a)), Some(Element::Viewport(b))) = (old.elements.get(id), m.elements.get(id)) {
            let mut was = a.clone();
            was.at = b.at;
            was.angle = b.angle;
            return &was == b;
        }
        let (Some(a), Some(b)) = (old.sheet(id), m.sheet(id)) else {
            // The edit journal may include an unchanged element.
            return old.elements.get(id) == m.elements.get(id);
        };
        let mut was = a.clone();
        was.name.clone_from(&b.name);
        if &was != b {
            return false;
        }
        // Every direct reference must be on paper, outside the cached ink.
        let guid = m.guid(id);
        m.on_sheet(id).into_iter().all(|key| match m.elements.get(key) {
            Some(Element::Viewport(v)) => v.sheet == guid,
            Some(Element::Image(i)) => i.level == guid,
            Some(Element::Text(t)) => t.view == guid,
            Some(Element::Annotation(a)) => a.view == guid,
            Some(Element::DetailLine(l)) => l.view == guid,
            Some(Element::FilledRegion(r)) => r.view == guid,
            Some(Element::RepeatingDetail(r)) => r.view == guid,
            Some(Element::Table(t)) => t.view == guid,
            Some(Element::Schedule(_)) => true,
            _ => false,
        })
    })
}

pub(super) struct Update {
    source: Option<(Arc<PlacedPlans>, Arc<Drawing>)>,
    slots: BTreeMap<Id, Slot>,
    reused: usize,
}

pub(super) struct Slot {
    pub(super) frame: (View, (f32, f32)),
    ink: Option<Arc<Ink>>,
    first: usize,
    len: usize,
    part: Part,
    last: Part,
    before: Vec<String>,
    after: Vec<String>,
}

impl Slot {
    pub(super) fn start(d: &Drawing, frame: (View, (f32, f32))) -> Self {
        Self { frame, ink: None, first: d.prims.len(), len: 0, part: d.part, last: d.part, before: d.notes.clone(), after: Vec::new() }
    }

    pub(super) fn append(&self, source: &Drawing, d: &mut Drawing) {
        for i in self.first..self.first + self.len {
            d.part(source.parts[i]);
            d.push(source.prims[i].clone());
        }
        d.part(self.last);
        d.notes.clone_from(&self.after);
    }
}

impl Update {
    /// Draw a moved or turned placement from its unrotated source. Never
    /// transform last frame's paper coordinates: repeated moves would drift.
    pub(super) fn placed(&self, id: Id) -> Option<Arc<Ink>> {
        let (page, _) = self.source.as_ref()?;
        page.slots.get(&id)?.ink.clone()
    }

    pub(super) fn get(&self, id: Id, vp: &Viewport, d: &Drawing) -> Option<(&Slot, &Drawing)> {
        let (page, source) = self.source.as_ref()?;
        let slot = page.slots.get(&id)?;
        let model = page.model.upgrade()?;
        let Some(Element::Viewport(prior)) = model.elements.get(id) else { return None };
        if (vp.at, vp.angle) != (prior.at, prior.angle) {
            return None;
        }
        let range = slot.first..slot.first.checked_add(slot.len)?;
        (slot.part == d.part
            && slot.before == d.notes
            && source.owners.get(range.clone())?.iter().all(|&owner| owner == Some(id))
            && source.pens.get(range)?.iter().all(Option::is_none))
        .then_some((slot, source.as_ref()))
    }

    pub(super) fn remember(&mut self, id: Id, mut slot: Slot, d: &Drawing, reused: bool) {
        self.reused += usize::from(reused);
        slot.len = d.prims.len() - slot.first;
        if slot.len != 0 {
            slot.last = d.part;
            slot.after.clone_from(&d.notes);
            self.slots.insert(id, slot);
        }
    }

    pub(super) fn stack(&mut self, d: &mut Drawing, m: &Model, start: usize) {
        // The layout sort is stable for a single owner. Follow each first
        // primitive through the same permutation used for export traces.
        let mut starts: Vec<_> = self.slots.iter().map(|(&id, s)| (s.first, id)).collect();
        d.stack_paper(m, start, &mut starts);
        for (slot, (first, _)) in self.slots.values_mut().zip(starts) {
            slot.first = first;
        }
    }
}
