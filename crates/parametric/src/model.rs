//! What `model` has for the crates below `openarchistudio-model`, which holds the rest of it.

use crate::geom::P2;
pub use openarchistudio_formats::model::*;
use openarchistudio_i18n::msg;
use serde::Deserialize;
use serde::Serialize;

/// A line in plan, through two points.
pub type Line = (P2, P2);

/// What a layer of a wall does: carries it (structure, its core), backs another (substrate),
/// insulates (thermal), seals it (a membrane, which may be as thin as nothing), or finishes a face.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Function {
    #[default]
    Structure,
    Substrate,
    Thermal,
    Membrane,
    Finish,
}

impl Function {
    /// Every function, as the layer editor lists them.
    pub const ALL: [Function; 5] = [Function::Structure, Function::Substrate, Function::Thermal, Function::Membrane, Function::Finish];
}

/// A layer of a compound type: of a wall, from its exterior in; of a floor, a roof or a ceiling,
/// from its top down. Its material is one of the project's library's, or none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    /// Its id and GUID, as an element's: given when it's made, kept while it stays where it is in its list.
    #[serde(default, skip_serializing_if = "crate::ids::unset")]
    pub id: crate::ids::Id,
    #[serde(default, skip_serializing_if = "crate::ids::Guid::is_nil")]
    pub guid: crate::ids::Guid,
    #[serde(default)]
    pub function: Function,
    #[serde(default)]
    pub material: String,
    pub thickness: f64,
    /// A floor's or a roof's layer that takes up a shaped top's falls (IDEAS MOD-16): its `thickness` where the top is
    /// where it would be without its shape, more or less elsewhere, the layers above it following the top and those below
    /// it the level underside. One a type at most.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub variable: bool,
    /// A structure layer the type's framing members stand in ([`crate::framing::framed_layer`]), where it has several: one a
    /// type at most. None marked, the thickest.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub framed: bool,
}

/// A dimension's segment `segment` (counted as its values are) kept at `length` mm, Revit's padlock.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    pub segment: usize,
    pub length: f64,
}

/// How a door's or a window's leaves open, as IFC's door operation types name them; which jamb a
/// leaf is hinged on, or slides or folds toward, is the opening's `flip_hand`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Operation {
    /// One leaf, hinged on a jamb.
    Swing,
    /// Two leaves, each hinged on its jamb, meeting in the middle.
    DoubleSwing,
    /// A leaf sliding along the wall, past a fixed one or the wall itself: a porta de correr.
    Sliding,
    /// Two leaves sliding apart from the middle.
    DoubleSliding,
    /// Leaves folding toward a jamb.
    Folding,
    /// Nothing opens.
    Fixed,
    /// Hinged horizontal panels run up and overhead on tracks.
    Sectional,
    /// A curtain winds onto a coil above the opening.
    Roller,
}

impl Operation {
    pub const ALL: [Operation; 8] = [
        Operation::Swing,
        Operation::DoubleSwing,
        Operation::Sliding,
        Operation::DoubleSliding,
        Operation::Folding,
        Operation::Fixed,
        Operation::Sectional,
        Operation::Roller,
    ];

    /// Its name, as files and commands spell it.
    pub fn name(self) -> &'static str {
        match self {
            Operation::Swing => "swing",
            Operation::DoubleSwing => "double-swing",
            Operation::Sliding => "sliding",
            Operation::DoubleSliding => "double-sliding",
            Operation::Folding => "folding",
            Operation::Fixed => "fixed",
            Operation::Sectional => "sectional",
            Operation::Roller => "roller",
        }
    }

    /// Its name in English, as schedules head it; `Language::word` says it in another language.
    pub fn label(self) -> &'static str {
        match self {
            Operation::Swing => msg!("Swing"),
            Operation::DoubleSwing => msg!("Double Swing"),
            Operation::Sliding => msg!("Sliding"),
            Operation::DoubleSliding => msg!("Double Sliding"),
            Operation::Folding => msg!("Folding"),
            Operation::Fixed => msg!("Fixed"),
            Operation::Sectional => msg!("Sectional"),
            Operation::Roller => msg!("Roller"),
        }
    }

    pub fn parse(name: &str) -> Option<Operation> {
        Operation::ALL.into_iter().find(|o| o.name().eq_ignore_ascii_case(name.trim()))
    }

    /// Project-owned industrial door types have generated panels and equipment.
    pub fn industrial(self) -> bool {
        matches!(self, Operation::Sectional | Operation::Roller)
    }

    /// IFC4 has no sectional-door enumeration, so the user-defined operation carries its meaning.
    pub fn ifc_door_user(self) -> Option<&'static str> {
        (self == Operation::Sectional).then_some("SECTIONAL")
    }

    /// A door's `IfcDoorTypeOperationEnum`, its leaf to the right with `right`; a door that says
    /// nothing swings, as OpenArchiStudio's always have.
    pub fn ifc_door(op: Option<Operation>, right: bool) -> &'static str {
        let side = |left: &'static str, to_right: &'static str| if right { to_right } else { left };
        match op.unwrap_or(Operation::Swing) {
            Operation::Swing => side(".SINGLE_SWING_LEFT.", ".SINGLE_SWING_RIGHT."),
            Operation::DoubleSwing => ".DOUBLE_DOOR_SINGLE_SWING.",
            Operation::Sliding => side(".SLIDING_TO_LEFT.", ".SLIDING_TO_RIGHT."),
            Operation::DoubleSliding => ".DOUBLE_DOOR_SLIDING.",
            Operation::Folding => side(".FOLDING_TO_LEFT.", ".FOLDING_TO_RIGHT."),
            Operation::Fixed => ".NOTDEFINED.",
            Operation::Sectional => ".USERDEFINED.",
            Operation::Roller => ".ROLLINGUP.",
        }
    }

    /// A door's operation and whether its leaf is to the right, from `IfcDoorTypeOperationEnum` (IFC4) or
    /// `IfcDoorStyleOperationEnum` (IFC2x3), as the file spells it, with or without its dots.
    pub fn from_ifc_door(e: &str) -> Option<(Operation, bool)> {
        let e = e.trim_matches('.');
        let right = e.ends_with("RIGHT");
        let op = match e {
            "SINGLE_SWING_LEFT" | "SINGLE_SWING_RIGHT" | "SWING_FIXED_LEFT" | "SWING_FIXED_RIGHT" => Operation::Swing,
            "DOUBLE_SWING_LEFT" | "DOUBLE_SWING_RIGHT" => Operation::Swing,
            "DOUBLE_DOOR_SINGLE_SWING"
            | "DOUBLE_DOOR_DOUBLE_SWING"
            | "DOUBLE_DOOR_SINGLE_SWING_OPPOSITE_LEFT"
            | "DOUBLE_DOOR_SINGLE_SWING_OPPOSITE_RIGHT" => Operation::DoubleSwing,
            "SLIDING_TO_LEFT" | "SLIDING_TO_RIGHT" => Operation::Sliding,
            "DOUBLE_DOOR_SLIDING" => Operation::DoubleSliding,
            "FOLDING_TO_LEFT" | "FOLDING_TO_RIGHT" | "DOUBLE_DOOR_FOLDING" => Operation::Folding,
            "ROLLINGUP" => Operation::Roller,
            _ => return None,
        };
        Some((op, right))
    }

    /// Read an IFC4 custom operation as well as the standard operation enumeration.
    pub fn from_ifc_door_with_user(e: &str, user: Option<&str>) -> Option<(Operation, bool)> {
        if e.trim_matches('.') == "USERDEFINED" && user.is_some_and(|u| u.trim().eq_ignore_ascii_case("SECTIONAL")) {
            Some((Operation::Sectional, false))
        } else {
            Self::from_ifc_door(e)
        }
    }

    /// A window's `IfcWindowTypePartitioningEnum`: two panels side by side where two leaves meet, else one.
    pub fn ifc_window_partitioning(op: Option<Operation>) -> &'static str {
        match op {
            Some(Operation::DoubleSwing | Operation::Sliding | Operation::DoubleSliding) => ".DOUBLE_PANEL_VERTICAL.",
            _ => ".SINGLE_PANEL.",
        }
    }
}
