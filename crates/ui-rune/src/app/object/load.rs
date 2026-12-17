//! A document's file and the project: Save and Save As (the document's file), Add to Favorites, Load into Project (asking "Family
//! Already Exists" when the project has a family of the name, defined otherwise), and closing, which asks "Save changes to {family}?"
//! while the draft has changes that were not saved or loaded. Each of these is done to a document by its `DocId`, so an answer that
//! comes after the document was closed does nothing.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::app::App;
use crate::object::DocId;
use crate::object::doc::ObjectDoc;
use crate::object::exists::{Asking, Choice, Overwrite};

impl App {
    /// A result said in the status bar when it failed, and the status bar cleared when it did not.
    fn object_result(&mut self, result: Result<(), String>) -> bool {
        match result {
            Ok(()) => {
                self.message = None;
                true
            }
            Err(why) => {
                self.message = Some(why);
                false
            }
        }
    }

    /// Imported documents require a separate native destination.
    pub fn object_has_file(&self, id: DocId) -> bool {
        self.objects.get(id).and_then(|d| d.path.as_deref()).is_some_and(openarchistudio_core::files::is_object)
    }

    /// Save: the document written to its file. False when it has none (Save As asks where).
    pub fn save_family(&mut self, id: DocId) -> bool {
        match self.objects.get(id).and_then(|d| d.path.clone()).filter(|p| openarchistudio_core::files::is_object(p)) {
            Some(path) => self.save_family_to(id, path),
            None => false,
        }
    }

    /// Save As: the document written to `path`, which Save writes to from now on.
    pub fn save_family_to(&mut self, id: DocId, path: PathBuf) -> bool {
        let Some(doc) = self.objects.get_mut(id) else { return false };
        let result = doc.save_to(&path);
        self.object_result(result)
    }

    /// Add to Favorites: the family kept in the user's Favorites file.
    pub fn add_family_to_favorites(&mut self, id: DocId) -> bool {
        let favorites = self.objects.favorites.clone().or_else(openarchistudio_core::favorites::default_path);
        let Some(doc) = self.objects.get_mut(id) else { return false };
        let result = doc.add_to_favorites(favorites.as_deref());
        self.object_result(result)
    }

    /// Whether loading `source` over the project's family would change nothing: the core's dry run says it was not overwritten.
    fn object_loads_unchanged(&mut self, source: &Value) -> bool {
        let mut probe = source.clone();
        if let Some(fields) = probe.as_object_mut() {
            fields.insert("overwrite".into(), json!("version"));
            fields.insert("dry_run".into(), json!(true));
        }
        self.exec("object", &probe).is_ok_and(|reply| reply["overwritten"] == json!(false))
    }

    /// Load into Project (and Close, with `close`): the family goes into the project through the `object` command. When the project has a
    /// family of the name it asks first (`families.asking`), unless loading it would change nothing. True when it went in or is asked.
    pub fn load_family(&mut self, id: DocId, close: bool) -> bool {
        let Some(doc) = self.objects.get(id) else { return false };
        let name = doc.name();
        let params = match doc.load_params(None) {
            Ok(params) => params,
            Err(why) => return self.object_result(Err(why)),
        };
        if self.session.model.objects.contains_key(name.as_str()) {
            // As egui: the project's family opened as a document may already be this draft, so loading it changes nothing.
            let same = ObjectDoc::from_project(id, &self.session.model, &name)
                .and_then(|p| p.definition())
                .is_ok_and(|d| params["definition"] == d);
            if same || self.object_loads_unchanged(&params) {
                if close {
                    self.objects.remove(id);
                }
                return true;
            }
            self.objects.asking = Some(Asking { doc: id, name, close });
            return true;
        }
        self.finish_family_load(id, &params, close)
    }

    /// The `object` command run on the project, then the document closed (`close`) or marked as loaded.
    fn finish_family_load(&mut self, id: DocId, params: &Value, close: bool) -> bool {
        if !self.run("object", params) {
            return false;
        }
        if close {
            self.objects.remove(id);
        } else if let Some(doc) = self.objects.get_mut(id) {
            doc.mark_saved();
        }
        true
    }

    /// The answer to "Object Already Exists": overwrite how, or none (Cancel keeps the project's family as it is).
    pub fn answer_exists(&mut self, how: Option<Overwrite>) -> bool {
        let Some(asked) = self.objects.asking.take() else { return false };
        let Some(how) = how else { return false };
        let params = match self.objects.get(asked.doc).map(|d| d.load_params(Some(how))) {
            Some(Ok(params)) => params,
            Some(Err(why)) => return self.object_result(Err(why)),
            None => {
                let gone = crate::lang::t("The object document closed before loading finished.");
                return self.object_result(Err(gone.to_string()));
            }
        };
        self.finish_family_load(asked.doc, &params, asked.close)
    }

    /// Close Family: the document goes, unless it has changes that were not saved or loaded, which asks first.
    pub fn close_family(&mut self, id: DocId) -> bool {
        match self.objects.get(id).map(|d| d.unsaved()) {
            None => false,
            Some(true) => {
                self.objects.closing = Some(id);
                true
            }
            Some(false) => {
                self.objects.remove(id);
                true
            }
        }
    }

    /// The answer to "Save changes to {family}?".
    pub fn answer_close(&mut self, choice: Choice) -> bool {
        let Some(id) = self.objects.closing.take() else { return false };
        match choice {
            Choice::Load => self.load_family(id, true),
            Choice::Discard => {
                self.objects.remove(id);
                true
            }
            Choice::Cancel => true,
        }
    }
}
