//! Opening an object document: Edit Object on an object of the project, New Object of a category, Open Object from a file. An object is
//! never open twice: asking for one that is open brings its document forward.

use std::path::Path;
use std::sync::Arc;

use openarchistudio_core::object::Category;

use crate::app::App;
use crate::object::{DocId, ObjectDoc};

impl App {
    /// Makes a document, shows it and closes the dialogs; a refusal is kept for the status bar.
    fn open_object_doc(&mut self, make: impl FnOnce(DocId) -> Result<ObjectDoc, String>) -> bool {
        match self.objects.open(make) {
            Ok(_) => {
                self.message = None;
                self.dialogs.clear();
                true
            }
            Err(why) => {
                self.message = Some(why);
                false
            }
        }
    }

    /// Edit Object on the project's object `name`: its document, the one open brought forward if it is.
    pub fn edit_object(&mut self, name: &str) -> bool {
        if let Some(id) = self.objects.of_object(name) {
            return self.show_object(id);
        }
        let base = Arc::clone(&self.session.model);
        self.open_object_doc(|id| ObjectDoc::from_project(id, &base, name))
    }

    /// Edit Object on the object of what is selected (the first that is of an object the project has).
    pub fn edit_selected_object(&mut self) -> bool {
        let m = &self.session.model;
        let name = self
            .selection
            .iter()
            .filter_map(|id| m.elements.get(*id)?.object_ref())
            .map(|(object, _)| object.to_string())
            .find(|object| m.objects.contains_key(object.as_str()));
        match name {
            Some(name) => {
                let opened = self.edit_object(&name);
                // An adaptive object's document remembers the instance it was opened on, for Replay Instance (slice 9).
                if opened {
                    self.object_remember_instance();
                }
                opened
            }
            None => false,
        }
    }

    /// New Object of `category`: a blank one named "Object1", "Object2" and so on.
    pub fn new_object(&mut self, category: Category) -> bool {
        let base = Arc::clone(&self.session.model);
        let name = self.objects.next_name(&base);
        self.open_object_doc(|id| ObjectDoc::blank(id, &base, category, &name))
    }

    /// Open Object: the object in the file at `path`, in a document; the project is left as it is. A file that is not an object says why.
    pub fn open_object_file(&mut self, path: &Path) -> bool {
        if let Some(id) = self.objects.of_file(path) {
            return self.show_object(id);
        }
        let base = Arc::clone(&self.session.model);
        self.open_object_doc(|id| ObjectDoc::from_file(id, &base, path))
    }

    /// Shows document `id` (Find, the strip): false when it is not open.
    pub fn show_object(&mut self, id: DocId) -> bool {
        self.dialogs.clear();
        self.objects.activate(id)
    }

    /// Shows the project again (the strip's first tab); the documents stay open.
    pub fn show_project(&mut self) {
        self.objects.show_project();
    }
}
