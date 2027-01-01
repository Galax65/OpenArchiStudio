//! Placement dimensions in the floor plan. One definition drives both pointer
//! drags and the positions returned to clients by object_info.

use super::{HEIGHT, InputRole, Kind, ObjectDefinition, Parameter, Val, WIDTH};
use crate::geom::P2;
use crate::model::{Element, Id, MAX_COORD, Model, Opening};
pub use openarchistudio_parametric::object::grips::*;
use serde_json::Value;
use std::collections::BTreeMap;

/// One editable opening dimension, evaluated on the host. A continuous
/// handle is unsuitable for a list of discrete choices or a locked field.
#[derive(Clone)]
pub struct OpeningGrip {
    pub input: String,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

impl OpeningGrip {
    pub fn resized(&self, change: f64) -> f64 {
        grip_size(self.value, change, self.min, self.max, self.step)
    }

    /// The command identifies the moving jamb in the wall's coordinates.
    /// Host-side and hinge flips change the symbol, not those coordinates.
    pub fn jamb_edit(&self, id: Id, sign: f64, width: f64) -> serde_json::Value {
        serde_json::json!({"id":id, "jamb":Jamb::from_sign(sign), "values":{(self.input.clone()):width}})
    }
}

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

/// Common lookup for object settings and drag handles, including localized dimension names.
pub fn nominal_dimension<'a>(f: &'a ObjectDefinition, model: &Model, field: &str) -> Option<&'a Parameter> {
    // The host cuts its wall from these two exact parameters, even when an
    // auxiliary dimension elsewhere in the part has a matching role.
    if f.category.hosted() && matches!(field, "Width" | "Height") {
        return f.parameters.iter().find(|p| p.name == field && p.kind == Kind::Length);
    }
    let role = match field {
        "Width" => InputRole::Width,
        "Depth" => InputRole::Depth,
        "Height" => InputRole::Height,
        _ => return None,
    };
    let localized = model.language.word(field);
    let mut fallback = None;
    for p in f.parameters.iter().filter(|p| p.kind == Kind::Length) {
        match p.input.as_ref().and_then(|i| i.role) {
            Some(r) if r == role => return Some(p),
            None if p.name == localized || (fallback.is_none() && p.name == field) => fallback = Some(p),
            _ => {}
        }
    }
    fallback
}

impl Model {
    /// A narrower imported opening can lower the maximum rise of an arch,
    /// which can in turn limit a second detail. Fit only untouched auxiliary
    /// lengths. The ordinary placement check still validates the entire result.
    pub fn fit_opening_inputs(&self, opening: &Opening, draft: &mut BTreeMap<String, Value>, explicit: impl Fn(&str) -> bool) {
        let Some(f) = opening.object.as_ref().and_then(|key| self.objects.get(key)) else { return };
        if !f.library_id.starts_with("pln.") || ![WIDTH, HEIGHT].iter().any(|name| opening.params.get(*name) != draft.get(*name)) {
            return;
        }
        let Some(base) = f.types.get(&opening.type_name) else { return };
        let Some(wall) = self.wall(opening.host) else { return };
        let dependent = f
            .parameters
            .iter()
            .filter(|p| {
                p.kind == Kind::Length
                    && !matches!(p.name.as_str(), WIDTH | HEIGHT)
                    && !p.reporting
                    && p.formula.is_none()
                    && p.input.as_ref().is_some_and(|i| i.dynamic_range() && i.choices.is_empty() && i.role.is_none())
                    && !explicit(&p.name)
            })
            .collect::<Vec<_>>();
        if dependent.is_empty() {
            return;
        }
        let depth = self.opening_depth_at(wall, opening.offset);
        let seeds = self.model_options.view_seeds(f);
        // Bound the work even for cyclic ranges. A conflict is left to validation.
        for _ in 0..dependent.len().min(8) {
            let states = f.input_states_seeded(&opening.type_name, draft, depth, &seeds);
            let mut changed = false;
            for p in &dependent {
                let Some(state) = states.get(&p.name).filter(|s| s.hidden && !s.locked) else { continue };
                let default = base.get(&p.name).unwrap_or(&p.value);
                let Some(value) = draft.get(&p.name).unwrap_or(default).as_f64() else { continue };
                let adjusted = value.max(state.range.min.unwrap_or(value)).min(state.range.max.unwrap_or(f64::INFINITY));
                if adjusted != value && adjusted.is_finite() {
                    if Some(adjusted) == default.as_f64() {
                        draft.remove(&p.name);
                    } else {
                        draft.insert(p.name.clone(), Value::from(adjusted));
                    }
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    pub fn object_plan_grips(&self, id: Id) -> Vec<PlanHandle> {
        self.placement_grips(id).unwrap_or_default()
    }

    /// An upright free object's editable dimension, respecting the same
    /// local inputs and constraints as the object's settings.
    pub fn component_grip(&self, id: Id, field: &str) -> Option<OpeningGrip> {
        let Element::Component(c) = self.elements.get(id)? else { return None };
        if self.is_pinned(id) || c.host.is_some() || c.adaptive.is_some() || !self.component_placement(c).upright {
            return None;
        }
        let def = self.objects.get(&c.object)?;
        let nominal = nominal_dimension(def, self, field)?;
        let p = dimension_source(def, nominal);
        let input = p.input.as_deref();
        if p.formula.is_some() || p.reporting || (!def.allows_overrides() && input.and_then(|i| i.grip).is_none()) {
            return None;
        }
        let values = self.component_values(c).ok()?;
        let &Val::Number(value) = values.get(&p.name)? else { return None };
        let range = if let Some(i) = input {
            let state = i.state(&values);
            if state.locked || !state.listed() || !i.choices.is_empty() {
                return None;
            }
            state.range
        } else {
            Default::default()
        };
        let step = input.and_then(|i| i.grip).map_or(1., |g| g.step);
        let min = range.min.unwrap_or(step).max(0.001);
        let max = range.max.unwrap_or(MAX_COORD);
        (value >= min && value <= max && max > min).then(|| OpeningGrip {
            input: input.map_or(&p.name, |i| &i.id).clone(),
            value,
            min,
            max,
            step,
        })
    }

    /// The palette can change an ordinary dimension even if the author did
    /// not provide a permanent plan handle. Keep the insertion point fixed.
    pub fn component_size_handles(&self, id: Id) -> Vec<PlanHandle> {
        let mut handles = self.object_plan_grips(id);
        let Some(Element::Component(c)) = self.elements.get(id) else { return handles };
        let frame = self.component_placement(c);
        for (i, key) in ["Width", "Depth"].into_iter().enumerate() {
            let axis = P2(frame.axes[i][0], frame.axes[i][1]);
            if handles.iter().any(|g| g.outward.dot(axis).abs() > 0.5) {
                continue;
            }
            let Some(g) = self.component_grip(id, key) else { continue };
            let origin = P2(frame.origin[0], frame.origin[1]);
            for sign in [-1., 1.] {
                let outward = axis * sign;
                handles.push(PlanHandle {
                    input: g.input.clone(),
                    jamb: None,
                    at: origin + outward * (g.value * 0.5),
                    outward,
                    centered: true,
                    value: g.value,
                    min: g.min,
                    max: g.max,
                    step: g.step,
                });
            }
        }
        handles
    }

    fn placement_grips(&self, id: Id) -> Option<Vec<PlanHandle>> {
        let e = self.elements.get(id)?;
        let (key, _) = e.object_ref()?;
        let def = self.objects.get(key)?;
        if self.is_pinned(id) {
            return None;
        }
        let (origin, x, y, values) = match e {
            Element::Door(o) | Element::Window(o) => return self.opening_width_grips(id, o),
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
                (
                    P2(frame.origin[0], frame.origin[1]),
                    P2(x[0], x[1]),
                    P2(y[0], y[1]) * if c.mirrored { -1. } else { 1. },
                    self.component_values(c).ok()?,
                )
            }
            _ => return None,
        };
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
            let state = input.state(&values);
            let min = state.range.min?;
            let max = state.range.max?;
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
            if state.locked || !state.listed() {
                continue;
            }
            for &sign in sides {
                handles.push(PlanHandle {
                    input: input.id.clone(),
                    jamb: None,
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

    /// Both jambs can be picked independently. Each plan handle previews
    /// the moved edge and keeps its opposite endpoint unchanged.
    fn opening_width_grips(&self, id: Id, o: &Opening) -> Option<Vec<PlanHandle>> {
        let (center, along, _) = self.opening_frame(o)?;
        Some(
            [-1., 1.]
                .into_iter()
                .filter_map(|sign| {
                    let OpeningGrip { input, value, min, max, step } = self.opening_jamb_grip(id, sign)?;
                    let outward = along * sign;
                    Some(PlanHandle {
                        input,
                        jamb: Some(Jamb::from_sign(sign)),
                        at: center + outward * (0.5 * value),
                        outward,
                        centered: false,
                        value,
                        min,
                        max,
                        step,
                    })
                })
                .collect(),
        )
    }

    /// Negative points to the wall's start and positive to its end.
    pub fn opening_jamb_grip(&self, id: Id, sign: f64) -> Option<OpeningGrip> {
        if sign != -1. && sign != 1. {
            return None;
        }
        self.opening_grip_for(id, InputRole::Width, Some(sign))
    }

    /// The plan and 3D views resolve the same local input, limits and unit
    /// step. Width is centred on the opening, height grows from the sill.
    pub fn opening_grip(&self, id: Id, role: InputRole) -> Option<OpeningGrip> {
        self.opening_grip_for(id, role, None)
    }

    fn opening_grip_for(&self, id: Id, role: InputRole, side: Option<f64>) -> Option<OpeningGrip> {
        let (Element::Door(o) | Element::Window(o)) = self.elements.get(id)? else { return None };
        if self.is_pinned(id) {
            return None;
        }
        let def = self.objects.get(o.object.as_ref()?)?;
        let name = match role {
            InputRole::Width => WIDTH,
            InputRole::Height => HEIGHT,
            _ => return None,
        };
        let nominal = def.parameters.iter().find(|p| p.name == name && p.kind == Kind::Length)?;
        let p = dimension_source(def, nominal);
        if p.formula.is_some() || p.reporting {
            return None;
        }
        let input = p.input.as_deref();
        let grip = input.and_then(|i| i.grip);
        // opening_frame already accounts for the author's insertion
        // point. A fixed origin offset moves with the half-width shift.
        if grip.is_none() && !def.allows_overrides() {
            return None;
        }
        let wall = self.wall(o.host)?;
        // Moving the insertion along an arc also rotates the object's axes.
        // Half a width change would not hold the opposite jamb in place.
        if side.is_some() && wall.arc != 0. {
            return None;
        }
        let depth = self.opening_depth_at(wall, o.offset);
        let values = self.derived.opening_values(&self.objects, &self.model_options, o, (depth, None)).ok()?;
        let range = if let Some(i) = input {
            let state = i.state(&values);
            if state.locked || !state.listed() || !i.choices.is_empty() || i.role.is_some_and(|r| r != role) {
                return None;
            }
            state.range
        } else {
            Default::default()
        };
        let &Val::Number(value) = values.get(name)? else { return None };
        let &Val::Number(source) = values.get(&p.name)? else { return None };
        if !value.is_finite() || value <= 0. || value != source {
            return None;
        }
        let step = grip.map_or(1., |g| g.step);
        let min = range.min.filter(|v| *v > 0.).unwrap_or_else(|| step.min(value));
        let gap = if let Some(sign) = side {
            self.opening_jamb_limit(id, sign, value).unwrap_or(MAX_COORD)
        } else if role == InputRole::Width {
            self.opening_limit(id, 0., None, None).map_or(MAX_COORD, |(limit, _)| limit)
        } else {
            MAX_COORD
        };
        let max = range.max.map_or(gap, |v| v.min(gap));
        if max <= min || value < min || value > max {
            return None;
        }
        let key = input.map_or(&p.name, |i| &i.id);
        Some(OpeningGrip { input: key.clone(), value, min, max, step })
    }
}
