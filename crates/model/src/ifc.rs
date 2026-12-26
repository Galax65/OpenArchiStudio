//! What `ifc` has for the crates below `openarchistudio-exchange`, which holds the rest of it.

use crate::model::Guid;
pub use openarchistudio_parametric::ifc::*;

/// The property set an element's values of the project's parameters go in, less those whose parameter names another set for
/// its category.
pub const PARAMETERS: &str = "Project Parameters";

/// Whether a project parameter's values may go in IFC in property set `name`: not one OpenArchiStudio reads into fields of its own, nor
/// its project parameters' own set, which is where a parameter naming no set goes.
pub fn foreign_set(name: &str) -> bool {
    name != PARAMETERS && name != SEPARATION && !name.starts_with("OpenArchiStudio_")
}

/// The object type a room separation line's virtual element carries, which the import reads it back by.
pub const SEPARATION: &str = "RoomSeparation";

/// The GlobalIds an IFC file gave its project, its site and its building, so a model read from one writes them back as they
/// were; what a project of OpenArchiStudio's own never has, and the export makes from the model's `uid`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpatialGuids {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<Guid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<Guid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub building: Option<Guid>,
}

impl SpatialGuids {
    pub fn is_empty(&self) -> bool {
        *self == SpatialGuids::default()
    }
}

/// Where an IFC file's coordinates have their origin: the internal origin (geometry as the model holds it), the Project Base
/// Point, the Survey Point, or the shared coordinates themselves (map coordinates in the file, turned to true north).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    #[default]
    Internal,
    Base,
    Survey,
    Shared,
}

impl Origin {
    pub const NAMES: &str = "internal, base, survey or shared";

    pub fn parse(s: &str) -> Option<Origin> {
        Some(match s {
            "internal" => Origin::Internal,
            "base" => Origin::Base,
            "survey" => Origin::Survey,
            "shared" => Origin::Shared,
            _ => return None,
        })
    }
}
