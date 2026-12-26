//! What `graphics` has for the crates below `openarchistudio-model`, which holds the rest of it.

use crate::model::MAX_TEXT;
pub use openarchistudio_formats::graphics::*;
use openarchistudio_i18n::ui_msg;
use serde::Deserialize;
use serde::Serialize;

/// What every object component is, named as a whole: an override, a view filter, a view template or a schedule that names
/// `component` means every one of [`COMPONENTS`], as it did when they were one row. It is no row of Visibility/Graphics or
/// Object Styles any more, but a file or a command may still say it; a category's own override is laid over it.
pub const COMPONENT: &str = "component";

/// A subcategory: a part of a category a view hides, shows and overrides apart from the rest, as Revit's (Rooms >
/// Reference). It is held in a view's graphics by its `key`, as a category is; `off` ones are hidden unless the view shows
/// them. A category hidden hides its subcategories. Some are a kind of element of their own (`roomseparator`), others a
/// part of their category's elements that the drawing code asks after (`roomreference`, the cross at a room's point).
#[derive(Clone, Copy, Debug)]
pub struct Sub {
    pub key: &'static str,
    pub parent: &'static str,
    /// Its name, in English, as Visibility/Graphics lists it under its category.
    pub name: &'static str,
    pub off: bool,
}

/// Every subcategory, under its category. A new one is a row here, and its drawing code asks [`Graphics::hides`] (or the
/// view's [`Look`], for a kind of element).
pub const SUBCATEGORIES: &[Sub] = &[
    Sub { key: "roomreference", parent: "room", name: ui_msg!("Reference"), off: true },
    Sub { key: "roomname", parent: "room", name: ui_msg!("Room Name"), off: false },
    Sub { key: "roomarea", parent: "room", name: ui_msg!("Area"), off: false },
    Sub { key: "roomseparator", parent: "room", name: ui_msg!("Room Separation Lines"), off: false },
    // A door's swing and a window's opening lines: the object symbols that name it (`subcategory: "Opening"`), and a door
    // of the project's own type's swing.
    Sub { key: "dooropening", parent: "door", name: ui_msg!("Opening"), off: false },
    Sub { key: "windowopening", parent: "window", name: ui_msg!("Opening"), off: false },
    // A framed wall's studs, plates and headers (`crate::framing`): hidden, its structure layer is drawn as an unframed wall's.
    Sub { key: "framing", parent: "wall", name: ui_msg!("Framing"), off: false },
    // A framed floor's joists, rims, trimmers, headers and blocking (`crate::framing::floor`) in 3D and sections: hidden, its
    // structure layer is drawn as an unframed floor's. In a plan they lie under its top: their outlines, hidden lines, are
    // `floorframingline` (singular, as every key: a trailing s is read as a plural), shown unless a view hides them.
    Sub { key: "floorframing", parent: "floor", name: ui_msg!("Framing"), off: false },
    Sub { key: "floorframingline", parent: "floor", name: ui_msg!("Framing Lines"), off: false },
    // A framed roof's rafters, ridge boards, rims, trimmers, headers and blocking (`crate::framing::roof`) in 3D and sections:
    // hidden, its structure layer is drawn as an unframed roof's. In a plan of its level, their outlines, dashed, are
    // `roofframingline`, shown unless a view hides them.
    Sub { key: "roofframing", parent: "roof", name: ui_msg!("Framing"), off: false },
    Sub { key: "roofframingline", parent: "roof", name: ui_msg!("Framing Lines"), off: false },
    // The three origins, as Revit's Site has them: hidden unless a view shows them.
    Sub { key: "internalorigin", parent: "site", name: ui_msg!("Internal Origin"), off: true },
    Sub { key: "projectbasepoint", parent: "site", name: ui_msg!("Project Base Point"), off: true },
    Sub { key: "surveypoint", parent: "site", name: ui_msg!("Survey Point"), off: true },
    Sub { key: "stairrun", parent: "stair", name: ui_msg!("Runs"), off: false },
    Sub { key: "stairriser", parent: "stair", name: ui_msg!("Risers"), off: false },
    Sub { key: "stairlanding", parent: "stair", name: ui_msg!("Landings"), off: false },
    Sub { key: "stairsupport", parent: "stair", name: ui_msg!("Stringers and Supports"), off: false },
    Sub { key: "stairfinish", parent: "stair", name: ui_msg!("Finishes"), off: false },
    Sub { key: "stairpath", parent: "stair", name: ui_msg!("Walk Line and Arrow"), off: false },
    Sub { key: "staircutmark", parent: "stair", name: ui_msg!("Cut Marks"), off: false },
    Sub { key: "stairnumber", parent: "stair", name: ui_msg!("Tread Numbers"), off: false },
    Sub { key: "stairheadroom", parent: "stair", name: ui_msg!("Headroom"), off: true },
    // A compound wall's layers of each function ([`WALL_LAYERS`]): hidden, in plans, sections, elevations and 3D the wall is
    // its other layers, so a framing plan can show a wall's studs without its finishes.
    Sub { key: "wallstructure", parent: "wall", name: ui_msg!("Structure"), off: false },
    Sub { key: "wallsubstrate", parent: "wall", name: ui_msg!("Substrate"), off: false },
    Sub { key: "wallthermal", parent: "wall", name: ui_msg!("Thermal"), off: false },
    Sub { key: "wallmembrane", parent: "wall", name: ui_msg!("Membrane"), off: false },
    Sub { key: "wallfinish", parent: "wall", name: ui_msg!("Finish"), off: false },
    Sub { key: "railingrail", parent: "railing", name: ui_msg!("Rails"), off: false },
    Sub { key: "railingpost", parent: "railing", name: ui_msg!("Posts"), off: false },
    Sub { key: "railingbaluster", parent: "railing", name: ui_msg!("Balusters"), off: false },
    Sub { key: "railingpanel", parent: "railing", name: ui_msg!("Panels"), off: false },
    Sub { key: "curtainpanel", parent: "wall", name: ui_msg!("Curtain Panels"), off: false },
    Sub { key: "mullion", parent: "wall", name: ui_msg!("Mullions"), off: false },
];

/// The subcategories of category `parent`, in order.
pub fn subcategories(parent: &str) -> impl Iterator<Item = &'static Sub> + '_ {
    SUBCATEGORIES.iter().filter(move |s| s.parent == parent)
}

/// The category of object components an object of `category` has, as a row of [`MODEL`]; none for a door's or a window's, which
/// are placed in walls as doors and windows. Every other category is named here, so a new one is a compile error until it is.
pub fn component_category(category: crate::object::Category) -> Option<&'static str> {
    use crate::object::Category as C;
    Some(match category {
        C::Furniture => "furniture",
        C::Casework => "casework",
        C::Plumbing => "plumbing",
        C::Drain => "drain",
        C::PipeFitting => "pipefitting",
        C::PipeAccessory => "pipeaccessory",
        C::Equipment => "equipment",
        C::Outlet => "outlet",
        C::Switch => "switch",
        C::AirTerminal => "airterminal",
        C::Earthing => "earthing",
        C::InspectionBox => "inspectionbox",
        C::Lighting => "lighting",
        C::Generic => "generic",
        C::DataOutlet => "dataoutlet",
        C::VoiceOutlet => "voiceoutlet",
        C::PatchPanel => "patchpanel",
        C::Rack => "rack",
        C::Annotation | C::TitleBlock => "annotation",
        C::Door | C::Window => return None,
    })
}

/// How much a view draws of what it cuts. Coarse: the cut in one poché, an opening only its gap and jambs. Medium: a
/// compound element's layers, each a fill with a line between, and an opening's leaf, swing and glass. Fine: the layers'
/// patterns too, and a floor's surface pattern.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Detail {
    Coarse,
    Medium,
    #[default]
    Fine,
}

impl Detail {
    pub const ALL: [Detail; 3] = [Detail::Coarse, Detail::Medium, Detail::Fine];

    /// What it is called, in English.
    pub fn name(self) -> &'static str {
        match self {
            Detail::Coarse => ui_msg!("Coarse"),
            Detail::Medium => ui_msg!("Medium"),
            Detail::Fine => ui_msg!("Fine"),
        }
    }

    /// A level of detail by its English name, in any case.
    pub fn parse(s: &str) -> Option<Detail> {
        Detail::ALL.into_iter().find(|d| d.name().eq_ignore_ascii_case(s.trim()))
    }
}

/// Longest name of a filter or a template.
pub const MAX_NAME: usize = MAX_TEXT;
