//! The object documents open at once, as egui's tabs have them: any number, each with its own draft and history, one of them (or none:
//! the project) the window's. A document is never open twice (`of_object`, `of_file` find the one to bring forward). What finishes later
//! than it started (a file dialog answered, "Object Already Exists" answered) holds the `DocId` of the document that started it, and
//! does nothing if that one is closed meanwhile.

use std::path::{Path, PathBuf};

use openarchistudio_core::model::Model;

use super::doc::ObjectDoc;
use super::exists::Asking;

/// Which object document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocId(pub u32);

#[derive(Default)]
pub struct ObjectDocuments {
    docs: Vec<ObjectDoc>,
    /// The document the window shows; none: the project.
    pub active: Option<DocId>,
    next: u32,
    /// "Object Already Exists", waiting for its answer.
    pub asking: Option<Asking>,
    /// "Save changes to {object}?", waiting for its answer: the document being closed.
    pub closing: Option<DocId>,
    /// Where Add to Favorites writes; none: the user's own file (`favorites::default_path`). A test gives it a folder of its own.
    pub favorites: Option<PathBuf>,
}

impl ObjectDocuments {
    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    pub fn docs(&self) -> &[ObjectDoc] {
        &self.docs
    }

    pub fn get(&self, id: DocId) -> Option<&ObjectDoc> {
        self.docs.iter().find(|d| d.id == id)
    }

    pub fn get_mut(&mut self, id: DocId) -> Option<&mut ObjectDoc> {
        self.docs.iter_mut().find(|d| d.id == id)
    }

    /// The document the window shows.
    pub fn active_doc(&self) -> Option<&ObjectDoc> {
        self.get(self.active?)
    }

    pub fn active_doc_mut(&mut self) -> Option<&mut ObjectDoc> {
        let id = self.active?;
        self.get_mut(id)
    }

    /// Each open document's id and name: what Find lists.
    pub fn names(&self) -> Vec<(DocId, String)> {
        self.docs.iter().map(|d| (d.id, d.name())).collect()
    }

    /// Makes a document (given its id), adds it and shows it.
    pub fn open(&mut self, make: impl FnOnce(DocId) -> Result<ObjectDoc, String>) -> Result<DocId, String> {
        let id = DocId(self.next.saturating_add(1));
        let doc = make(id)?;
        self.next = id.0;
        self.docs.push(doc);
        self.active = Some(id);
        Ok(id)
    }

    /// The document of the project's object `name`, if it is open.
    pub fn of_object(&self, name: &str) -> Option<DocId> {
        self.docs.iter().find(|d| d.original.as_deref() == Some(name)).map(|d| d.id)
    }

    /// The document of the file at `path`, if it is open.
    pub fn of_file(&self, path: &Path) -> Option<DocId> {
        self.docs.iter().find(|d| d.path.as_deref() == Some(path)).map(|d| d.id)
    }

    /// Shows document `id`: false when it is not open.
    pub fn activate(&mut self, id: DocId) -> bool {
        let open = self.get(id).is_some();
        if open {
            self.active = Some(id);
        }
        open
    }

    /// Shows the project.
    pub fn show_project(&mut self) {
        self.active = None;
    }

    /// Closes document `id`, whatever it holds: the last one open comes forward when it was shown, else the project. What waited for it is dropped.
    pub fn remove(&mut self, id: DocId) {
        self.docs.retain(|d| d.id != id);
        if self.active == Some(id) {
            self.active = self.docs.last().map(|d| d.id);
        }
        if self.closing == Some(id) {
            self.closing = None;
        }
        if self.asking.as_ref().is_some_and(|a| a.doc == id) {
            self.asking = None;
        }
    }

    /// Pick the first object name that the project and its open documents do not use.
    pub fn next_name(&self, project: &Model) -> String {
        let used = |n: &str| project.objects.contains_key(n) || self.docs.iter().any(|d| d.name() == n);
        (1u32..).map(|n| format!("{} {n}", crate::lang::t("Object"))).find(|n| !used(n)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
