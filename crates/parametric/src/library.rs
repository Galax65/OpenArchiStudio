//! What `library` has for the crates below `openarchistudio-model`, which holds the rest of it.

use crate::ids::Guid;
use crate::ids::Id;
use openarchistudio_i18n::ui_msg;
use serde::Deserialize;
use serde::Serialize;
use serde::Serializer;
use serde::de;
use serde::de::Deserializer;
use std::fmt;

/// What a library entry is.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A type, of a category: `wall`, `door`, `beam`…
    Type(String),
    Material,
    Picture,
    /// A scan point clouds place.
    Cloud,
    /// A CAD drawing imports place.
    Cad,
    Object,
    Parameter,
    ViewFilter,
    ViewTemplate,
    Phase,
    PhaseFilter,
    OptionSet,
    /// A design option, named `set: option`.
    DesignOption,
    /// An object's variant, named `object: type`.
    ObjectVariant,
    /// An object's parameter, named `object: parameter`.
    ObjectInput,
    LinePattern,
    LineStyle,
    FillPattern,
    FilledRegionType,
    DetailGroup,
    ModelGroup,
    TextType,
    /// A named set of parameters for `reinforce`, for one kind of host.
    ReinforcementPreset,
    DimensionType,
    /// A spot coordinate type: how a spot coordinate draws and reads.
    SpotCoordinateType,
    /// A spot elevation type: how a spot elevation's label reads and draws.
    SpotElevationType,
    /// A level type: how a level's label reads and draws.
    LevelType,
    /// A section type: the marks, heading and numbering of sections.
    SectionType,
    /// An elevation type: the mark, heading and numbering of elevations.
    ElevationType,
    /// A grid type, which says how a grid draws and letters its name.
    GridType,
    /// A voltage the electrical settings define, with the band a device may read within.
    Voltage,
    /// A distribution system, which names the voltages it supplies.
    DistributionSystem,
    /// A wire type, with the ampacity of each section.
    WireType,
    /// A title block a sheet may be drawn with.
    TitleBlock,
    /// A technical standard of the project's own.
    Standard,
    /// A dictionary project parameters came from.
    Dictionary,
    /// A location: one position of the building in the shared coordinates.
    Location,
    /// The Project Base Point or the Survey Point.
    CoordinatePoint,
    /// A print set: views and sheets printed together.
    PrintSet,
    /// A publishing set: print sets in folders, each written as a format.
    PublishSet,
    /// A classification table loaded into the project.
    Classification,
    /// A browser organization scheme: how the Project Browser groups views, sheets or schedules.
    BrowserScheme,
}

impl Kind {
    /// What it is called, as messages and listings say: `wall type`, `material`, `design option`.
    pub fn label(&self) -> String {
        match self {
            Kind::Type(c) => format!("{c} type"),
            Kind::Material => ui_msg!("material").into(),
            Kind::Picture => ui_msg!("picture").into(),
            Kind::Cloud => "scan".into(),
            Kind::Cad => ui_msg!("CAD drawing").into(),
            Kind::Object => ui_msg!("object").into(),
            Kind::Parameter => ui_msg!("parameter").into(),
            Kind::ViewFilter => "view filter".into(),
            Kind::ViewTemplate => "view template".into(),
            Kind::Phase => ui_msg!("phase").into(),
            Kind::PhaseFilter => ui_msg!("phase filter").into(),
            Kind::OptionSet => ui_msg!("design option set").into(),
            Kind::DesignOption => ui_msg!("design option").into(),
            Kind::ObjectVariant => "object variant".into(),
            Kind::ObjectInput => "object input".into(),
            Kind::LinePattern => "line pattern".into(),
            Kind::LineStyle => "line style".into(),
            Kind::FillPattern => "fill pattern".into(),
            Kind::FilledRegionType => "filled region type".into(),
            Kind::DetailGroup => "detail group".into(),
            Kind::ModelGroup => "model group".into(),
            Kind::TextType => "text type".into(),
            Kind::ReinforcementPreset => "reinforcement preset".into(),
            Kind::DimensionType => "dimension type".into(),
            Kind::SpotCoordinateType => "spot coordinate type".into(),
            Kind::SpotElevationType => "spot elevation type".into(),
            Kind::LevelType => "level type".into(),
            Kind::SectionType => "section type".into(),
            Kind::ElevationType => "elevation type".into(),
            Kind::GridType => "grid type".into(),
            Kind::Voltage => "voltage".into(),
            Kind::DistributionSystem => "distribution system".into(),
            Kind::WireType => "wire type".into(),
            Kind::TitleBlock => "title block".into(),
            Kind::Standard => "technical standard".into(),
            Kind::Dictionary => "parameter dictionary".into(),
            Kind::Location => ui_msg!("location").into(),
            Kind::CoordinatePoint => "coordinate point".into(),
            Kind::PrintSet => ui_msg!("print set").into(),
            Kind::PublishSet => ui_msg!("publishing set").into(),
            Kind::Classification => "classification table".into(),
            Kind::BrowserScheme => ui_msg!("browser organization").into(),
        }
    }

    fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "material" => Kind::Material,
            "picture" => Kind::Picture,
            "cloud" => Kind::Cloud,
            "cad" => Kind::Cad,
            "object" | "family" => Kind::Object,
            "parameter" => Kind::Parameter,
            "dictionary" => Kind::Dictionary,
            "classification" => Kind::Classification,
            "view-filter" => Kind::ViewFilter,
            "view-template" => Kind::ViewTemplate,
            "phase" => Kind::Phase,
            "phase-filter" => Kind::PhaseFilter,
            "option-set" => Kind::OptionSet,
            "design-option" => Kind::DesignOption,
            "object-variant" | "family-type" => Kind::ObjectVariant,
            "object-input" | "family-parameter" => Kind::ObjectInput,
            "line-pattern" => Kind::LinePattern,
            "line-style" => Kind::LineStyle,
            "fill-pattern" => Kind::FillPattern,
            "filled-region-type" => Kind::FilledRegionType,
            "detail-group" => Kind::DetailGroup,
            "model-group" => Kind::ModelGroup,
            "text-type" => Kind::TextType,
            "reinforcement-preset" => Kind::ReinforcementPreset,
            "dimension-type" => Kind::DimensionType,
            "spot-coordinate-type" => Kind::SpotCoordinateType,
            "spot-elevation-type" => Kind::SpotElevationType,
            "level-type" => Kind::LevelType,
            "section-type" => Kind::SectionType,
            "elevation-type" => Kind::ElevationType,
            "grid-type" => Kind::GridType,
            "voltage" => Kind::Voltage,
            "distribution-system" => Kind::DistributionSystem,
            "wire-type" => Kind::WireType,
            "title-block" => Kind::TitleBlock,
            "standard" => Kind::Standard,
            "location" => Kind::Location,
            "coordinate-point" => Kind::CoordinatePoint,
            "print-set" => Kind::PrintSet,
            "publish-set" => Kind::PublishSet,
            "browser-scheme" => Kind::BrowserScheme,
            _ => Kind::Type(s.strip_prefix("type:")?.to_string()),
        })
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Kind::Type(c) => write!(f, "type:{c}"),
            Kind::Material => f.write_str("material"),
            Kind::Picture => f.write_str("picture"),
            Kind::Cloud => f.write_str("cloud"),
            Kind::Cad => f.write_str("cad"),
            Kind::Object => f.write_str("object"),
            Kind::Parameter => f.write_str("parameter"),
            Kind::ViewFilter => f.write_str("view-filter"),
            Kind::ViewTemplate => f.write_str("view-template"),
            Kind::Phase => f.write_str("phase"),
            Kind::PhaseFilter => f.write_str("phase-filter"),
            Kind::OptionSet => f.write_str("option-set"),
            Kind::DesignOption => f.write_str("design-option"),
            Kind::ObjectVariant => f.write_str("object-variant"),
            Kind::ObjectInput => f.write_str("object-input"),
            Kind::LinePattern => f.write_str("line-pattern"),
            Kind::LineStyle => f.write_str("line-style"),
            Kind::FillPattern => f.write_str("fill-pattern"),
            Kind::FilledRegionType => f.write_str("filled-region-type"),
            Kind::DetailGroup => f.write_str("detail-group"),
            Kind::ModelGroup => f.write_str("model-group"),
            Kind::TextType => f.write_str("text-type"),
            Kind::ReinforcementPreset => f.write_str("reinforcement-preset"),
            Kind::DimensionType => f.write_str("dimension-type"),
            Kind::SpotCoordinateType => f.write_str("spot-coordinate-type"),
            Kind::SpotElevationType => f.write_str("spot-elevation-type"),
            Kind::LevelType => f.write_str("level-type"),
            Kind::SectionType => f.write_str("section-type"),
            Kind::ElevationType => f.write_str("elevation-type"),
            Kind::GridType => f.write_str("grid-type"),
            Kind::Voltage => f.write_str("voltage"),
            Kind::DistributionSystem => f.write_str("distribution-system"),
            Kind::WireType => f.write_str("wire-type"),
            Kind::TitleBlock => f.write_str("title-block"),
            Kind::Standard => f.write_str("standard"),
            Kind::Dictionary => f.write_str("dictionary"),
            Kind::Location => f.write_str("location"),
            Kind::CoordinatePoint => f.write_str("coordinate-point"),
            Kind::PrintSet => f.write_str("print-set"),
            Kind::PublishSet => f.write_str("publish-set"),
            Kind::Classification => f.write_str("classification"),
            Kind::BrowserScheme => f.write_str("browser-scheme"),
        }
    }
}

impl Serialize for Kind {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Kind {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Kind, D::Error> {
        let s = String::deserialize(d)?;
        Kind::parse(&s).ok_or_else(|| de::Error::custom(format!("`{s}` isn't a kind of library entry")))
    }
}

/// Something that holds its own id and GUID: a [`Part`].
pub trait HasPart {
    fn ident(&mut self) -> (&mut Id, &mut Guid);
}

impl HasPart for crate::model::Layer {
    fn ident(&mut self) -> (&mut Id, &mut Guid) {
        (&mut self.id, &mut self.guid)
    }
}

impl HasPart for crate::object::Form {
    fn ident(&mut self) -> (&mut Id, &mut Guid) {
        (&mut self.id, &mut self.guid)
    }
}

impl HasPart for crate::object::RefPlane {
    fn ident(&mut self) -> (&mut Id, &mut Guid) {
        (&mut self.id, &mut self.guid)
    }
}

impl HasPart for crate::object::RefLine {
    fn ident(&mut self) -> (&mut Id, &mut Guid) {
        (&mut self.id, &mut self.guid)
    }
}

impl HasPart for crate::object::ObjectDimension {
    fn ident(&mut self) -> (&mut Id, &mut Guid) {
        (&mut self.id, &mut self.guid)
    }
}

impl HasPart for crate::object::Connector {
    fn ident(&mut self) -> (&mut Id, &mut Guid) {
        (&mut self.id, &mut self.guid)
    }
}

impl HasPart for crate::sketch::SketchLine {
    fn ident(&mut self) -> (&mut Id, &mut Guid) {
        (&mut self.id, &mut self.guid)
    }
}

impl HasPart for crate::object::ObjectPart {
    fn ident(&mut self) -> (&mut Id, &mut Guid) {
        (&mut self.id, &mut self.guid)
    }
}

impl HasPart for crate::object::PartPlacement {
    fn ident(&mut self) -> (&mut Id, &mut Guid) {
        (&mut self.id, &mut self.guid)
    }
}

impl HasPart for crate::object::Symbol {
    fn ident(&mut self) -> (&mut Id, &mut Guid) {
        (&mut self.id, &mut self.guid)
    }
}

/// `new`, the list that replaces `old` (a type's layers, an object's forms), each without an id of its own taking the id
/// and the GUID of the one at its place in `old`: what stays where it was keeps them.
pub fn keep_parts<T: HasPart>(old: &mut [T], new: &mut [T]) {
    for (o, n) in old.iter_mut().zip(new.iter_mut()) {
        let ((oid, ogid), (nid, ngid)) = (o.ident(), n.ident());
        if crate::ids::unset(nid) && ngid.is_nil() {
            (*nid, *ngid) = (*oid, *ogid);
        }
    }
}

impl crate::object::ObjectDefinition {
    /// Omit project-assigned part identities where no construction references
    /// them. Keep custom datums, constraints and their reference targets intact.
    /// Always work on a copy so export cannot invalidate selections or undo.
    pub fn portable_object(&self) -> Self {
        fn clean(f: &mut crate::object::ObjectDefinition) {
            if f.dimensions.is_empty() && f.lines.is_empty() && f.planes.iter().all(|p| p.datum()) && f.adaptive.is_none() {
                assign_object_parts(f, &mut |id, guid| {
                    *id = 0;
                    *guid = Guid::default()
                });
            }
            for detail in &mut f.nested {
                clean(&mut detail.object);
            }
        }
        let mut f = self.clone();
        clean(&mut f);
        f
    }

    pub fn same_object_content(&self, other: &Self) -> bool {
        self == other || self.portable_object() == other.portable_object()
    }
}

pub fn assign_object_parts(f: &mut crate::object::ObjectDefinition, give: &mut dyn FnMut(&mut Id, &mut Guid)) {
    let forms_were: Vec<Guid> = f.forms.iter().map(|x| x.guid).collect();
    let lines_were: Vec<Guid> = f.forms.iter().flat_map(|x| x.all_lines().map(|l| l.guid)).collect();
    f.forms.iter_mut().for_each(|x| give(&mut x.id, &mut x.guid));
    f.forms.iter_mut().flat_map(|x| x.all_lines_mut()).for_each(|l| give(&mut l.id, &mut l.guid));
    f.symbols.iter_mut().for_each(|x| give(&mut x.id, &mut x.guid));
    f.connectors.iter_mut().for_each(|x| give(&mut x.id, &mut x.guid));
    // A plane or a line given another GUID (a copy's) takes what is drawn on it along.
    let was: (Vec<Guid>, Vec<Guid>) = (f.planes.iter().map(|x| x.guid).collect(), f.lines.iter().map(|x| x.guid).collect());
    f.planes.iter_mut().filter(|x| !x.datum()).for_each(|x| give(&mut x.id, &mut x.guid));
    f.lines.iter_mut().for_each(|x| give(&mut x.id, &mut x.guid));
    f.dimensions.iter_mut().for_each(|x| give(&mut x.id, &mut x.guid));
    f.nested.iter_mut().for_each(|x| give(&mut x.id, &mut x.guid));
    f.nested_instances.iter_mut().for_each(|x| give(&mut x.id, &mut x.guid));
    let moved = |old: &[Guid], new: Vec<Guid>| -> Vec<(Guid, Guid)> {
        old.iter().zip(new).filter(|(a, b)| !a.is_nil() && **a != *b).map(|(a, b)| (*a, b)).collect()
    };
    let planes = moved(&was.0, f.planes.iter().map(|x| x.guid).collect());
    let lines = moved(&was.1, f.lines.iter().map(|x| x.guid).collect());
    f.rehost(&planes, &lines);
    // A dimension measuring to a form or a sketch line given another GUID (a copy's) measures to it still.
    let mut parts = moved(&forms_were, f.forms.iter().map(|x| x.guid).collect());
    parts.extend(moved(&lines_were, f.forms.iter().flat_map(|x| x.all_lines().map(|l| l.guid)).collect()));
    if !parts.is_empty() {
        f.resolve_dimension_refs(&parts);
    }
}
