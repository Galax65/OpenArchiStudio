//! The object document's dialogs on `App` (the dialogs are `object/dialogs/`, drawn by `ui/discipline.rs` through `ui/object/dialog.rs`):
//! opening one (`open_object_dialog`, a plain method anything can call: the window's bar, a key, a later slice's ribbon tab), the boxes
//! typed in, the list that is open, and a press, which the dialog answers through a [`DocHost`]. The dialog is taken out of the document
//! while it works, so it may run commands (which need all of `App`) and is put back unless it asked to close.
//!
//! `DocHost` is what a dialog sees of the window: the draft is its model, and its `object` command, `edit_work_plane` and `undo` are the
//! draft's own; three pseudo-commands reach the document itself (`preview_type`, `work_plane`, `select`); any other command is the
//! project's. The window-level methods of
//! `discipline::Host` (plugins, scripts, selection) do nothing here: the object dialogs are not in `discipline::Kind::ALL`, so no second
//! `impl Host` rides on what the project's dialogs need.

use std::path::PathBuf;

use openarchistudio_core::engine::Mark;
use openarchistudio_core::ids::Id;
use openarchistudio_core::model::Model;
use rune::TextEdit;
use serde_json::{Value, json};

use crate::app::App;
use crate::discipline::{Discipline, Gesture, Host, Outcome};
use crate::lang::{t, tf};
use crate::library::Source;
use crate::object::DocId;
use crate::object::dialogs::{Kind, Manage, Open, decode};
use crate::object::select::How;

/// The commands that are the draft's, run on its session: the others are the project's.
const DRAFT: [&str; 3] = ["object", "edit_work_plane", "undo"];

/// The words said when the document a dialog works on is gone.
const GONE: &str = "The object document was closed.";

/// What an object dialog sees of the window.
struct DocHost<'a> {
    app: &'a mut App,
    doc: DocId,
}

impl Host for DocHost<'_> {
    fn model(&self) -> &Model {
        match self.app.objects.get(self.doc) {
            Some(doc) => doc.model().as_ref(),
            None => self.app.session.model.as_ref(),
        }
    }

    fn selection(&self) -> &[Id] {
        &self.app.selection
    }

    fn say(&mut self, text: String) {
        self.app.message = Some(text);
    }

    fn execute(&mut self, name: &str, params: &Value) -> Result<Value, String> {
        // The type the document's views preview: the one a dialog picked.
        if name == "preview_type" {
            let doc = self.app.objects.get_mut(self.doc).ok_or_else(|| GONE.to_string())?;
            doc.views.type_name = params.get("name").and_then(Value::as_str).map(str::to_string);
            return Ok(json!({}));
        }
        // The work plane Work Plane > Set gave the document, and the parts a dialog chose to select.
        if name == "work_plane" {
            let doc = self.app.objects.get_mut(self.doc).ok_or_else(|| GONE.to_string())?;
            let plane = serde_json::from_value(params.get("plane").cloned().unwrap_or(Value::Null)).map_err(|e| e.to_string())?;
            doc.dialogs.work_plane = plane;
            return Ok(json!({}));
        }
        if name == "select" {
            let doc = self.app.objects.get_mut(self.doc).ok_or_else(|| GONE.to_string())?;
            let items: Vec<_> =
                params.get("items").and_then(Value::as_array).map_or_else(Vec::new, |a| a.iter().filter_map(decode).collect());
            let how = if params.get("how").and_then(Value::as_str) == Some("add") { How::Add } else { How::Replace };
            doc.selection.apply(&items, how);
            return Ok(json!({}));
        }
        if DRAFT.contains(&name) {
            let doc = self.app.objects.get_mut(self.doc).ok_or_else(|| GONE.to_string())?;
            return if name == "object" { doc.edit(params.clone()) } else { doc.run(name, params) };
        }
        App::execute(self.app, name, params)
    }

    fn batch(&mut self, label: &str, commands: &[(&'static str, Value)]) -> Result<Vec<Value>, String> {
        let made = self.app.exec_batch(label, commands);
        if made.is_ok() {
            self.app.message = None;
            self.app.settle();
        }
        made
    }

    fn plugins(&self) -> &openarchistudio_plugin::Plugins {
        &self.app.plugin_host
    }

    fn plugins_set_enabled(&mut self, _id: &str, _enabled: bool) -> Result<(), String> {
        Err("an object document has no plugins".to_string())
    }

    fn plugins_permit(&mut self, _id: &str, _permission: &str, _granted: bool) -> Result<(), String> {
        Err("an object document has no plugins".to_string())
    }

    fn plugins_refresh(&mut self) {}

    fn copy_text(&mut self, text: String) {
        self.app.clip_out = Some(text);
    }

    fn poll_run(&mut self, _run: &mut openarchistudio_pyaddins::Run) -> Vec<openarchistudio_pyaddins::Event> {
        Vec::new()
    }

    fn undo_mark(&mut self) -> Mark {
        self.app.session.mark()
    }

    fn squash(&mut self, _mark: &Mark, _label: &'static str) {}

    fn select_ids(&mut self, _ids: Vec<Id>) {}

    fn script_try(&mut self, _text: &str) -> Result<Value, String> {
        Err("an object document runs no scripts".to_string())
    }

    fn script_run(&mut self, _text: &str) -> Result<Vec<Value>, String> {
        Err("an object document runs no scripts".to_string())
    }
}

impl App {
    /// Opens `kind` on the document shown, starting from the draft's object as it is. Says why in the status bar when it cannot be opened.
    pub fn open_object_dialog(&mut self, kind: Kind) -> bool {
        let Some(doc) = self.objects.active_doc_mut() else { return false };
        match kind.open(doc, &self.session.model) {
            Ok(dialog) => {
                doc.dialogs.open = Some(Open { dialog, list: None });
                self.message = None;
                true
            }
            Err(why) => {
                self.message = Some(why);
                false
            }
        }
    }

    /// Manage > Materials, Object Styles or Project Units from the object document: the project's own dialog over the window, which says it
    /// changes the project now (`object_manage_note`).
    pub fn open_object_manage(&mut self, which: Manage) {
        match which {
            Manage::Materials => self.open_library(Source::Materials),
            Manage::ObjectStyles => self.open_library(Source::ObjectStyles),
            Manage::ProjectUnits => {
                if self.dialogs.settings.is_none() {
                    self.toggle_settings();
                }
            }
        }
    }

    /// What the project's dialog open over an object document says it does, when one is: it changes the project now.
    pub fn object_manage_note(&self) -> Option<String> {
        self.objects.active_doc()?;
        let title = match (&self.dialogs.library, &self.dialogs.settings) {
            (Some(d), _) => t(d.info.title).to_string(),
            (None, Some(_)) => t("Project Units").to_string(),
            (None, None) => return None,
        };
        Some(tf("{} updates the project immediately. Undo in the object editor does not affect the project.", &[&title]))
    }

    /// A dialog is open on the document shown: its keys are the dialog's.
    pub fn object_dialog_open(&self) -> bool {
        self.objects.active_doc().is_some_and(|d| d.dialogs.is_open())
    }

    /// The dialog open, taken out of its document to work with `work` and put back unless it asked to close (or something else opened
    /// meanwhile). True while it is open.
    fn object_dialog_work(&mut self, work: impl FnOnce(&mut dyn Discipline, &mut DocHost<'_>) -> Outcome) -> bool {
        let Some(id) = self.objects.active else { return false };
        let Some(mut open) = self.objects.get_mut(id).and_then(|d| d.dialogs.open.take()) else { return false };
        let outcome = work(&mut *open.dialog, &mut DocHost { app: self, doc: id });
        match (outcome, self.objects.get_mut(id)) {
            (Outcome::Keep, Some(doc)) if doc.dialogs.open.is_none() => {
                doc.dialogs.open = Some(open);
                true
            }
            _ => false,
        }
    }

    /// A button pressed: what the dialog does with it. True while the dialog is still open.
    pub fn object_dialog_press(&mut self, action: &str, arg: usize) -> bool {
        self.object_dialog_close_list();
        self.object_dialog_work(|d, host| d.press(action, arg, host))
    }

    /// Opens or closes list `pick` of the open dialog.
    pub fn object_dialog_toggle(&mut self, pick: usize) {
        if let Some(open) = self.objects.active_doc_mut().and_then(|d| d.dialogs.open.as_mut()) {
            open.list = if open.list == Some(pick) { None } else { Some(pick) };
        }
    }

    pub fn object_dialog_close_list(&mut self) {
        if let Some(open) = self.objects.active_doc_mut().and_then(|d| d.dialogs.open.as_mut()) {
            open.list = None;
        }
    }

    /// Choice `option` of list `pick` taken.
    pub fn object_dialog_choose(&mut self, pick: usize, option: usize) {
        self.object_dialog_close_list();
        self.object_dialog_work(|d, host| {
            d.choose(pick, option, host);
            Outcome::Keep
        });
    }

    /// The system's Open dialog answered a cell that asked for a file to read.
    pub fn object_dialog_picked(&mut self, action: &str, arg: usize, path: PathBuf) -> bool {
        self.object_dialog_work(|d, host| d.picked(action, arg, path, host))
    }

    /// The system's dialog answered a button that asked for a file.
    pub fn object_dialog_saved(&mut self, action: &str, path: PathBuf) -> bool {
        self.object_dialog_work(|d, host| d.saved(action, path, host))
    }

    /// A pointer's gesture on a drawn cell of the open dialog.
    pub fn object_dialog_gesture(&mut self, id: usize, gesture: Gesture) {
        self.object_dialog_work(|d, host| {
            d.gesture(id, gesture, host);
            Outcome::Keep
        });
    }

    /// The box `i` of the open dialog (a stale handler's goes to a box nobody reads).
    pub fn object_dialog_edit(&mut self, i: usize) -> &mut TextEdit {
        let shown = self.objects.active_doc_mut().and_then(|d| d.dialogs.open.as_mut()).and_then(|o| o.dialog.edit_mut(i));
        match shown {
            Some(edit) => edit,
            None => &mut self.dialogs.scratch,
        }
    }

    /// The dialog's close button, or Escape: it says no (Cancel).
    pub fn object_dialog_close(&mut self) -> bool {
        // A list that is open closes first.
        let list = self.objects.active_doc_mut().and_then(|d| d.dialogs.open.as_mut()).is_some_and(|o| o.list.take().is_some());
        list || self.object_dialog_press("escape", 0)
    }
}

#[cfg(test)]
mod tests;
