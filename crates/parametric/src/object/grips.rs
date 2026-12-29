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
            || (input.min.is_none() && input.min_expr.is_none())
            || (input.max.is_none() && input.max_expr.is_none())
            || input.min.is_some_and(|lo| lo <= 0.)
            || input.min.zip(input.max).is_some_and(|(lo, hi)| hi <= lo)
            || !self.step.is_finite()
            || self.step <= 0.
            || !input.choices.is_empty()
        {
            return Err(format!("invalid plan grip for {name}: use a width or depth with positive limits and step, without choices"));
        }
        Ok(())
    }
}

/// The jamb nearest a particular end of the host wall, regardless of flips.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Jamb {
    Start,
    End,
}

impl Jamb {
    pub fn from_sign(sign: f64) -> Self {
        if sign < 0. { Self::Start } else { Self::End }
    }

    pub fn sign(self) -> f64 {
        match self {
            Self::Start => -1.,
            Self::End => 1.,
        }
    }
}

/// A positive displacement along 'outward' increases the dimension.
/// Components keep their insertion point. Openings keep the opposite jamb.
#[derive(Clone, Debug, Serialize)]
pub struct PlanHandle {
    pub input: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jamb: Option<Jamb>,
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
        let size = grip_size(self.value, delta.dot(self.outward) * factor, self.min, self.max, self.step);
        let at = self.at + self.outward * ((size - self.value) / factor);
        (size, at, at - self.outward * size)
    }
}

/// A pointer step applies to the displacement, independently of the view projection.
/// A jamb exactly at its limit can still move back into the available space.
pub fn grip_size(value: f64, change: f64, min: f64, max: f64, step: f64) -> f64 {
    let raw = value + change;
    if !raw.is_finite() || (raw - value).abs() < 1e-6 {
        value
    } else if raw <= min {
        min
    } else if raw >= max {
        max
    } else {
        (value + (change / step).round() * step).clamp(min, max)
    }
}

#[test]
fn plan_grips_keep_the_press_as_origin_with_a_fractional_limit() {
    let drag = |delta| grip_size(800., delta, 230.3, 1500., 1.);
    assert_eq!(drag(-0.2), 800.);
    assert_eq!(drag(-25.), 775.);
    assert_eq!(drag(25.), 825.);
    assert_eq!(drag(-600.), 230.3);
}
