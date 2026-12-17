//! Slice 5: the dialogs of an object document (Revit's Object Types, Object Category and Parameters, and, with the later modules, Visibility
//! Settings, Work Plane, Purge Unused, Filter, Select by ID and the Manage dialogs). Each is a [`Discipline`], the dialog described as data
//! (`discipline.rs`), so one widget draws it (`ui/discipline.rs`) and it is tested with no window: press, read the commands it made, read
//! the draft's object. A document holds the one dialog open (`Dialogs`), and a press runs through a `DocHost` (`app/object/dialog.rs`),
//! whose `object` command is the draft's own: every change a dialog makes is one command on the draft's private session, so Undo takes it
//! back. A dialog starts from a copy of the draft's object and keeps what is typed in its boxes until a button says so (egui's text
//! drafts, which Rune does not need elsewhere, live here as the boxes themselves).

use openarchistudio_core::ids::Guid;
use openarchistudio_core::model::Model;
use openarchistudio_core::object::{ObjectDefinition, PlaneRef};
use serde_json::{Value, json};

use super::ObjectDoc;
use super::select::Picked;
use crate::discipline::{Discipline, Host};

mod category;
mod param;
mod purge;
mod selection;
mod types;
mod visibility;
mod workplane;

#[cfg(test)]
mod tests;

/// The most characters of a refusal a dialog shows.
pub(crate) const MAX_REFUSAL: usize = 2_000;

/// The dialogs a document has, and how its bar and Find name them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Revit's Object Types: the types, their parameters, formulas and locks.
    Types,
    /// Revit's Object Category and Parameters: the name, the category and the options.
    Category,
    /// Object Element Visibility Settings of the form or symbol selected.
    Visibility,
    /// Work Plane: the one a selected form is drawn on (Edit Work Plane), else the document's.
    WorkPlane,
    /// Manage > Purge Unused: what nothing in the object uses.
    Purge,
    /// Filter on the selection: which kinds of what is selected stay selected.
    Filter,
    /// Manage > Inquiry > Select by ID.
    ById,
    /// Manage > Inquiry > IDs of Selection.
    Ids,
}

impl Kind {
    pub const ALL: [Kind; 8] =
        [Kind::Types, Kind::Category, Kind::Visibility, Kind::WorkPlane, Kind::Purge, Kind::Filter, Kind::ById, Kind::Ids];

    /// Its name, in English.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Types => "Object Variants",
            Kind::Category => "Object Category and Parameters",
            Kind::Visibility => "Visibility Settings",
            Kind::WorkPlane => "Work Plane",
            Kind::Purge => "Purge Unused",
            Kind::Filter => "Filter",
            Kind::ById => "Select by ID",
            Kind::Ids => "IDs of Selection",
        }
    }

    /// The dialog opened on the document: it starts from the draft's object as it is now and what is selected in it, lengths shown in
    /// the `project`'s units, and the project's own components saying which parameters hold values. Why not, in words.
    pub fn open(self, doc: &ObjectDoc, project: &Model) -> Result<Box<dyn Discipline>, String> {
        match self {
            Kind::Types => types::Types::open(doc).map(boxed),
            Kind::Category => category::Options::open(doc, project.units).map(boxed),
            Kind::Visibility => visibility::Settings::open(doc).map(boxed),
            Kind::WorkPlane => workplane::WorkPlane::open(doc).map(boxed),
            Kind::Purge => purge::Purge::open(doc, project).map(boxed),
            Kind::Filter => selection::Filter::open(doc).map(boxed),
            Kind::ById => selection::ById::open(doc).map(boxed),
            Kind::Ids => selection::Ids::open(doc).map(boxed),
        }
    }
}

/// The project's own dialogs an object document's Manage tab opens: they change the project now (not on Load into Project), and their
/// changes are the project's undo steps, never the object's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Manage {
    Materials,
    ObjectStyles,
    ProjectUnits,
}

impl Manage {
    pub const ALL: [Manage; 3] = [Manage::Materials, Manage::ObjectStyles, Manage::ProjectUnits];

    /// Its name, in English.
    pub fn label(self) -> &'static str {
        match self {
            Manage::Materials => "Materials",
            Manage::ObjectStyles => "Object Styles",
            Manage::ProjectUnits => "Project Units",
        }
    }
}

fn boxed<D: Discipline + 'static>(d: D) -> Box<dyn Discipline> {
    Box::new(d)
}

/// A dialog open, and the list of it that is open (a `Cell::Pick`'s choices).
pub struct Open {
    pub dialog: Box<dyn Discipline>,
    pub list: Option<usize>,
}

/// What a document keeps of its dialogs: the one that is open, and the work plane Work Plane > Set gave it (the plane the tools of the
/// later slices draw on).
#[derive(Default)]
pub struct Dialogs {
    pub open: Option<Open>,
    pub work_plane: PlaneRef,
}

impl Dialogs {
    /// A dialog is open: the document's keys are its.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }
}

/// A part of the object as a `select` pseudo-command (`DocHost`) carries it: what a dialog that changes the selection says, since a dialog
/// reaches the document only through commands.
pub(crate) fn encode(p: Picked) -> Value {
    match p {
        Picked::Form(i) => json!({"form": i}),
        Picked::Symbol(i) => json!({"symbol": i}),
        Picked::Connector(i) => json!({"connector": i}),
        Picked::Nested(i) => json!({"nested": i}),
        Picked::Plane(g) => json!({"plane": g}),
        Picked::Line(g) => json!({"line": g}),
        Picked::Dimension(g) => json!({"dimension": g}),
    }
}

/// What [`encode`] wrote; none for what it did not.
pub(crate) fn decode(v: &Value) -> Option<Picked> {
    let (key, value) = v.as_object()?.iter().next()?;
    let place = || value.as_u64().and_then(|i| usize::try_from(i).ok());
    let guid = || serde_json::from_value::<Guid>(value.clone()).ok();
    Some(match key.as_str() {
        "form" => Picked::Form(place()?),
        "symbol" => Picked::Symbol(place()?),
        "connector" => Picked::Connector(place()?),
        "nested" => Picked::Nested(place()?),
        "plane" => Picked::Plane(guid()?),
        "line" => Picked::Line(guid()?),
        "dimension" => Picked::Dimension(guid()?),
        _ => return None,
    })
}

/// The object the draft holds now, as the host's model has it.
pub(crate) fn draft(host: &dyn Host) -> Option<ObjectDefinition> {
    host.model().objects.values().next().cloned()
}

/// The object the draft holds now and its name.
pub(crate) fn draft_named(host: &dyn Host) -> Option<(String, ObjectDefinition)> {
    host.model().objects.iter().next().map(|(name, object)| (name.clone(), object.clone()))
}
