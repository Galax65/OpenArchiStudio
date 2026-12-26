//! What `commands` has for the crates below `openarchistudio-core`, which holds the rest of it.

use crate::geom::P2;
pub use openarchistudio_formats::commands::*;

/// `p` to the micron: what a point meant to be exact is, without float noise.
pub fn micron(p: P2) -> P2 {
    // `+ 0.0`: no `-0` in files.
    P2((p.0 * 1e3).round() / 1e3 + 0.0, (p.1 * 1e3).round() / 1e3 + 0.0)
}
