//! What `model` has for the crates below `openarchistudio-model`, which holds the rest of it.

pub use crate::ids::FIRST_ID;
pub use crate::ids::Guid;
pub use crate::ids::Id;
pub use bimcraft_core::model::MIN_SECTION_BOX;

/// Wall ends closer than this join, in mm.
pub const TOL: f64 = 1.0;

/// Coordinates and lengths beyond 1000 km are refused.
pub const MAX_COORD: f64 = 1e9;

/// Names, marks and numbers longer than this are refused.
pub const MAX_TEXT: usize = 256;

/// Points one command or floor outline may carry.
pub const MAX_POINTS: usize = 10_000;

/// SplitMix64: spreads a seed over all 64 bits.
pub fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}
