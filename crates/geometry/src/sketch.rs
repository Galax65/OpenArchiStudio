//! What `sketch` has for the crates below `openarchistudio-parametric`, which holds the rest of it.

use crate::ids::Guid;
use crate::ids::Id;

crate::curve_struct! {
    /// A sketch line as a file and a command hold it.
    RawSketchLine {
        #[serde(default, skip_serializing_if = "crate::ids::unset")]
        id: Id,
        #[serde(default, skip_serializing_if = "Guid::is_nil")]
        guid: Guid,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        invisible: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slope: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        defines_slope: Option<bool>,
    }
}
