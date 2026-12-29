//! What `object::grips` has beside its part in `openarchistudio-model`.

use crate::geom::P2;
use crate::model::Id;
use crate::model::Model;
pub use openarchistudio_exchange::object::grips::*;

/// The evaluated handles of one selection. Both editors keep this small snapshot
/// while the pointer moves. A weak reference doesn't keep an undo state alive.
pub struct PlanGrips {
    model: std::sync::Weak<Model>,
    plan: Id,
    id: Id,
    handles: Vec<PlanHandle>,
    drag: Option<Drag>,
}

struct Drag {
    index: usize,
    start: P2,
    preview: (f64, P2, P2),
}

impl PlanGrips {
    pub fn new(session: &crate::engine::Session, plan: Id, id: Id) -> Self {
        let model = &session.model;
        let scope = session.group_scope();
        let handles = if crate::groups::held(model, &[id], scope.as_ref()).is_none() { model.object_plan_grips(id) } else { Vec::new() };
        Self { model: std::sync::Arc::downgrade(model), plan, id, handles, drag: None }
    }

    pub fn matches(&self, session: &crate::engine::Session, plan: Id, id: Id) -> bool {
        self.id == id && self.plan == plan && self.model.as_ptr() == std::sync::Arc::as_ptr(&session.model)
    }

    pub fn handles(&self) -> &[PlanHandle] {
        &self.handles
    }

    /// Where its handles are.
    pub fn points(&self) -> impl Iterator<Item = P2> + '_ {
        self.handles.iter().map(|h| h.at)
    }

    pub fn nearest(&self, point: P2, reach: f64) -> Option<usize> {
        self.handles
            .iter()
            .enumerate()
            .map(|(i, h)| (i, h.at.dist(point)))
            .filter(|(_, d)| *d <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    pub fn begin(&mut self, start: P2, reach: f64) -> bool {
        self.drag = self.nearest(start, reach).map(|index| Drag { index, start, preview: self.handles[index].preview(P2(0., 0.)) });
        self.drag.is_some()
    }

    pub fn update(&mut self, point: P2) {
        if let Some(drag) = &mut self.drag {
            drag.preview = self.handles[drag.index].preview(point - drag.start);
        }
    }

    pub fn preview(&self) -> Option<(f64, P2, P2)> {
        self.drag.as_ref().map(|d| d.preview)
    }

    pub fn cancel(&mut self) -> bool {
        self.drag.take().is_some()
    }

    /// Parameters for one local object_edit. Ignore clicks, cancelled drags and
    /// snapshots invalidated by an edit from another view or collaborator.
    pub fn finish(&mut self, session: &crate::engine::Session, plan: Id, id: Id) -> Option<serde_json::Value> {
        let drag = self.drag.take()?;
        let handle = &self.handles[drag.index];
        let size = drag.preview.0;
        if !self.matches(session, plan, id) || (size - handle.value).abs() <= 1e-6 {
            return None;
        }
        let mut edit = serde_json::json!({"id": id, "values": {(handle.input.clone()): size}});
        if let Some(jamb) = handle.jamb {
            edit["jamb"] = serde_json::json!(jamb);
        }
        Some(edit)
    }
}
