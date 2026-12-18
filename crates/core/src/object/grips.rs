//! Placement dimensions in the floor plan. One definition drives both pointer
//! drags and the positions returned to clients by object_info.
use super::{Input, InputRole, Val};
use crate::geom::P2;
use crate::model::{Element, Id, Model};
use serde::{Deserialize, Serialize};

/// Position of the local zero along a dimension, before rotation or reflection.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanGrip {
    pub origin: Origin,
    /// Drag increment in millimetres. Does not limit typed values.
    pub step: f64,
}

impl PlanGrip {
    pub(super) fn check(self, input: &Input, name: &str) -> Result<(), String> {
        if !matches!(input.role, Some(InputRole::Width | InputRole::Depth))
            || !input.min.zip(input.max).is_some_and(|(lo, hi)| lo.is_finite() && hi.is_finite() && lo > 0. && hi > lo)
            || !self.step.is_finite()
            || self.step <= 0.
            || !input.choices.is_empty()
        {
            return Err(format!("invalid plan grip for {name}: use a width or depth with positive limits and step, without choices"));
        }
        Ok(())
    }
}

/// A handle in model coordinates. A positive displacement along 'outward'
/// increases the dimension. The object stays at its insertion point.
#[derive(Clone, Debug, Serialize)]
pub struct PlanHandle {
    pub input: String,
    pub at: P2,
    pub outward: P2,
    pub centered: bool,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

impl PlanHandle {
    /// Size and new endpoints for an offset from the mouse-down position.
    /// No edit happens until the existing object_edit command accepts the value.
    pub fn preview(&self, delta: P2) -> (f64, P2, P2) {
        let factor = if self.centered { 2. } else { 1. };
        let raw = self.value + delta.dot(self.outward) * factor;
        let size = if !raw.is_finite() || (raw - self.value).abs() < 1e-6 {
            self.value
        } else if raw <= self.min {
            self.min
        } else if raw >= self.max {
            self.max
        } else {
            (self.min + ((raw - self.min) / self.step).round() * self.step).clamp(self.min, self.max)
        };
        let at = self.at + self.outward * ((size - self.value) / factor);
        (size, at, at - self.outward * size)
    }
}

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
        (self.matches(session, plan, id) && (size - handle.value).abs() > 1e-6)
            .then(|| serde_json::json!({"id": id, "values": {(handle.input.clone()): size}}))
    }
}

impl Model {
    pub fn object_plan_grips(&self, id: Id) -> Vec<PlanHandle> {
        self.placement_grips(id).unwrap_or_default()
    }

    fn placement_grips(&self, id: Id) -> Option<Vec<PlanHandle>> {
        let e = self.elements.get(id)?;
        let (key, variant) = e.object_ref()?;
        let def = self.objects.get(key)?;
        if self.is_pinned(id) || !def.parameters.iter().any(|p| p.input.as_ref().is_some_and(|i| i.grip.is_some())) {
            return None;
        }
        let (origin, x, y, clearance) = match e {
            Element::Component(c) if c.adaptive.is_none() && c.host.is_none() => {
                let frame = self.component_placement(c);
                if !frame.upright {
                    return None;
                }
                let [x, y, _] = frame.axes;
                (P2(frame.origin[0], frame.origin[1]), P2(x[0], x[1]), P2(y[0], y[1]) * if c.mirrored { -1. } else { 1. }, None)
            }
            Element::Door(o) | Element::Window(o) => {
                let (at, along, _) = self.opening_frame(o)?;
                (at, along, along.perp(), Some(self.opening_limit(id, 0., None, None).map_or(f64::INFINITY, |(gap, _)| gap)))
            }
            _ => return None,
        };
        let values = def.values(variant, e.params()?).ok()?;
        let mut handles = Vec::new();
        let mut center = origin;
        for p in &def.parameters {
            let Some(input) = &p.input else { continue };
            let Some(grip) = input.grip else { continue };
            let axis = match input.role? {
                InputRole::Width => x,
                InputRole::Depth if clearance.is_none() => y,
                _ => continue,
            };
            let &Val::Number(value) = values.get(&p.name)? else { continue };
            let min = input.min?;
            let max = input.max?.min(clearance.unwrap_or(f64::INFINITY));
            if max <= min || value < min || value > max {
                continue;
            }
            let sides: &[f64] = match grip.origin {
                Origin::Center => &[-1., 1.],
                Origin::Start => {
                    center = center + axis * (0.5 * value);
                    &[1.]
                }
                Origin::End => {
                    center = center - axis * (0.5 * value);
                    &[-1.]
                }
            };
            for &sign in sides {
                handles.push(PlanHandle {
                    input: input.id.clone(),
                    at: origin,
                    outward: axis * sign,
                    centered: grip.origin == Origin::Center,
                    value,
                    min,
                    max,
                    step: grip.step,
                });
            }
        }
        for handle in &mut handles {
            handle.at = center + handle.outward * (handle.value * 0.5);
        }
        Some(handles)
    }
}
