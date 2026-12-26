//! What `link` has for the crates below `openarchistudio-exchange`, which holds the rest of it.

use crate::geom::P2;
use crate::ids::Id;
use crate::ids::LINKED;
use crate::model::Model;

pub mod manage;

/// Whether `id` is an element of a link: the views' [`seen`] model has them, the project never does.
pub fn is_linked(id: Id) -> bool {
    id >= LINKED
}

/// How a link is placed, as Revit's positioning: by hand, its Project Base Point on this project's, or by shared
/// coordinates, its active location's (or a named one's) map coordinates where this project's active location puts them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum By {
    #[default]
    Manual,
    Base,
    Shared,
}

impl By {
    pub const NAMES: &str =
        "manual (at `at`, turned `angle`), base (its Project Base Point on this project's) or shared (by shared coordinates)";

    pub fn parse(s: &str) -> Option<By> {
        Some(match s {
            "manual" | "origin" => By::Manual,
            "base" => By::Base,
            "shared" => By::Shared,
            _ => return None,
        })
    }

    pub fn is_default(&self) -> bool {
        *self == By::Manual
    }
}

/// Where link `l` of project `to`, reading `from`, stands: its origin in plan, its turn about it (degrees, counter-clockwise)
/// and how far it is raised. By hand, as it says; base point on base point, turned `angle` about it; by shared coordinates,
/// the link's location carried to this project's active one (a link has no scale: the two locations' scales are taken as one).
pub fn placement(to: &Model, l: &crate::model::Link, from: &Model) -> (P2, f64, f64) {
    match l.by {
        By::Manual => (l.at, l.angle, l.raised),
        By::Base => {
            let (hb, lb) = (to.coordinates.base, from.coordinates.base);
            let (sin, cos) = l.angle.to_radians().sin_cos();
            let turned = P2(lb[0] * cos - lb[1] * sin, lb[0] * sin + lb[1] * cos);
            (P2(hb[0] - turned.0, hb[1] - turned.1), l.angle, hb[2] - lb[2])
        }
        By::Shared => {
            let theirs = l.location.as_deref().and_then(|n| from.site_named(n)).unwrap_or(from.site());
            let here = to.site().to_internal(theirs.to_shared([0.0; 3]));
            (P2(here[0], here[1]), theirs.rotation - to.site().rotation, here[2])
        }
    }
}
