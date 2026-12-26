//! What `snap` has for the crates below `openarchistudio-model`, which holds the rest of it.

use crate::geom::P2;

/// A step kept horizontal or vertical from `from`, along the larger cursor displacement.
/// Returns the constrained point and whether the step runs along x. Shared by plan
/// snapping and object work-plane drawing and movement.
pub fn orthogonal_step(from: P2, to: P2) -> (P2, bool) {
    let along_x = (to.0 - from.0).abs() > (to.1 - from.1).abs();
    (if along_x { P2(to.0, from.1) } else { P2(from.0, to.1) }, along_x)
}
