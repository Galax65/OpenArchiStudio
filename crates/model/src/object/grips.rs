//! Placement dimensions in the floor plan. One definition drives both pointer
//! drags and the positions returned to clients by object_info.

use super::InputRole;
use super::Val;
use crate::geom::P2;
use crate::model::Element;
use crate::model::Id;
use crate::model::Model;
pub use openarchistudio_parametric::object::grips::*;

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
            // Keep the centre computed from every dimension, even one without a movable handle.
            if input.state(&values).locked {
                continue;
            }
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
