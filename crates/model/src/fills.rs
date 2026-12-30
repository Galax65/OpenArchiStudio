//! What `fills` has beside its part in `openarchistudio-parametric`.

use crate::geom::P2;
use crate::ids::Guid;
use crate::sketch::SketchLine;
pub use openarchistudio_parametric::fills::*;
use serde::Deserialize;
use serde::Serialize;

pub mod make;

/// A filled region: the outlines its sketch closes into (holes and islands as a sketch nests them), in one view (a plan,
/// a section, an elevation or a sheet, in its own terms), filled as type `type_name` says, its boundary drawn in line style
/// `line_style` or, none, unseen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilledRegion {
    pub view: Guid,
    /// Project instance parameters such as an editable drawing mark.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub params: std::collections::BTreeMap<String, serde_json::Value>,
    /// In its plan's reflected ceiling plan rather than its floor plan.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ceiling: bool,
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreground_pen: Option<u8>,
    /// Paint over all model strokes, keeping only the actual ink opaque.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub overlay: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_pen: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_pen: Option<u8>,
    pub sketch: Vec<SketchLine>,
    /// Where its patterns start, and how far they're turned, degrees: Revit's aligned and rotated model pattern.
    #[serde(default, skip_serializing_if = "at_origin")]
    pub pattern_origin: P2,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pattern_angle: f64,
}
