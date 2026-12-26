//! What `object::grips` has for the crates below `openarchistudio-model`, which holds the rest of it.

use super::Input;
use super::InputRole;
use crate::geom::P2;
use serde::Deserialize;
use serde::Serialize;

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
