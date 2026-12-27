//! What `object` has for the crates below `openarchistudio-parametric`, which holds the rest of it.

use serde::Deserialize;
use serde::Serialize;

/// Which side of its point a label's lettering starts, is centred or ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    /// Both sides: what a paragraph's lines but its last do in a block of a set width; elsewhere, left.
    Justify,
}

impl Align {
    pub fn is_left(&self) -> bool {
        *self == Align::Left
    }
}

/// Triangles one form, as a file brings it, may have.
pub use openarchistudio_geometry::csg::MAX_TRIANGLES;
