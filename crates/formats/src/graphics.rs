//! What `graphics` has for the crates below `openarchistudio-model`, which holds the rest of it.

/// The scales, 1 : n, a view's annotation is sized for and a viewport shows it at.
pub const SCALES: std::ops::RangeInclusive<f64> = 1.0..=100_000.0;
