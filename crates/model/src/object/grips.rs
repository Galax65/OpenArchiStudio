//! Placement dimensions in the floor plan. One definition drives both pointer
//! drags and the positions returned to clients by object_info.

use super::{InputRole, Kind, ObjectDefinition, Parameter, Val, WIDTH};
use crate::geom::P2;
use crate::model::{Element, Id, MAX_COORD, Model, Opening};
pub use openarchistudio_parametric::object::grips::*;

/// A nominal dimension can forward a length parameter verbatim. Share the
/// exact binding between plan handles and numeric editors. Numeric constants,
/// expressions and chains of derived values remain read-only.
pub fn dimension_source<'a>(f: &'a ObjectDefinition, p: &'a Parameter) -> &'a Parameter {
    let Some(name) = p.formula.as_deref().map(str::trim) else { return p };
    if p.reporting || p.kind != Kind::Length {
        return p;
    }
    // Parameter names are validated identifiers, never expressions.
    f.parameters.iter().find(|q| q.name == name && q.kind == Kind::Length && !q.reporting && q.formula.is_none()).unwrap_or(p)
}

impl Model {
    pub fn object_plan_grips(&self, id: Id) -> Vec<PlanHandle> {
        self.placement_grips(id).unwrap_or_default()
    }

    fn placement_grips(&self, id: Id) -> Option<Vec<PlanHandle>> {
        let e = self.elements.get(id)?;
        let (key, variant) = e.object_ref()?;
        let def = self.objects.get(key)?;
        if self.is_pinned(id) {
            return None;
        }
        let (origin, x, y) = match e {
            Element::Door(o) | Element::Window(o) => return self.opening_width_grips(id, o, def),
            Element::Component(c)
                if c.adaptive.is_none()
                    && c.host.is_none()
                    && def.parameters.iter().any(|p| p.input.as_ref().is_some_and(|i| i.grip.is_some())) =>
            {
                let frame = self.component_placement(c);
                if !frame.upright {
                    return None;
                }
                let [x, y, _] = frame.axes;
                (P2(frame.origin[0], frame.origin[1]), P2(x[0], x[1]), P2(y[0], y[1]) * if c.mirrored { -1. } else { 1. })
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
                InputRole::Depth => y,
                _ => continue,
            };
            let &Val::Number(value) = values.get(&p.name)? else { continue };
            let min = input.min?;
            let max = input.max?;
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
            let state = input.state(&values);
            if state.locked || !state.listed() {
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

    /// An opening's width is measured symmetrically along the wall. This
    /// supplies both jambs even if the library did not declare handles. A
    /// free-standing object has no such contract about its insertion point.
    fn opening_width_grips(&self, id: Id, o: &Opening, def: &ObjectDefinition) -> Option<Vec<PlanHandle>> {
        let nominal = def.parameters.iter().find(|p| p.name == WIDTH && p.kind == Kind::Length)?;
        let p = dimension_source(def, nominal);
        if p.formula.is_some() || p.reporting {
            return None;
        }
        let input = p.input.as_deref();
        let grip = input.and_then(|i| i.grip);
        if grip.is_none() && (!def.allows_overrides() || self.opening_origin(o)[0] != 0.) {
            return None;
        }
        let depth = self.opening_depth_at(self.wall(o.host)?, o.offset);
        let values = self.derived.opening_values(&self.objects, o, depth).ok()?;
        if let Some(i) = input {
            let state = i.state(&values);
            if state.locked || !state.listed() || !i.choices.is_empty() || i.role.is_some_and(|role| role != InputRole::Width) {
                return None;
            }
        }
        let &Val::Number(value) = values.get(WIDTH)? else { return None };
        let &Val::Number(source) = values.get(&p.name)? else { return None };
        if !value.is_finite() || value <= 0. || value != source {
            return None;
        }
        let step = grip.map_or(1., |g| g.step);
        let min = input.and_then(|i| i.min).filter(|v| *v > 0.).unwrap_or_else(|| step.min(value));
        let gap = self.opening_limit(id, 0., None, None).map_or(MAX_COORD, |(limit, _)| limit);
        let max = input.and_then(|i| i.max).map_or(gap, |v| v.min(gap));
        if max <= min || value < min || value > max {
            return None;
        }
        let (center, along, _) = self.opening_frame(o)?;
        let key = input.map_or(&p.name, |i| &i.id);
        Some(
            [-1., 1.]
                .into_iter()
                .map(|sign| {
                    let outward = along * sign;
                    PlanHandle { input: key.clone(), at: center + outward * (0.5 * value), outward, centered: true, value, min, max, step }
                })
                .collect(),
        )
    }
}
