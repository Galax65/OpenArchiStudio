//! An object document: a draft of one object in a `Session` of its own (as egui's `scratch` is, seeded with the project's materials and
//! pictures), never the project's. Every edit is a `object` command on that session, so its history is the session's undo and what a
//! command refuses leaves the draft as it was; Save is `object {save}`, opening is `object {path}` or `{definition}`, and Load into
//! Project is `object {definition, overwrite}` on the project's session (`load_params`). Rune's fields commit on Enter, so no
//! half-typed formula ever reaches the draft: egui's text drafts (`FormText`, `ParamText`, `SymbolText`) are not needed.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use openarchistudio_core::engine::Session;
use openarchistudio_core::ids::Guid;
use openarchistudio_core::model::{Lock, Model};
use openarchistudio_core::object::{Category, DimKind, DimRef, DimView, ObjectDefinition, ObjectDimension, REF_LEVEL, RefPlane};
use serde_json::{Value, json};

use super::docs::DocId;
use super::exists::Overwrite;
use super::select::{Picked, Selection};
use super::{adaptive, dialogs, dims, handles, props, ribbon, scene, sketch, tools, views};

pub struct ObjectDoc {
    pub id: DocId,
    /// The file it was opened from or last saved to: Save writes to it without asking.
    pub path: Option<PathBuf>,
    /// The name of the project's object it was opened from (Edit Object); none for a new one or one opened from a file.
    pub original: Option<String>,
    /// What is selected: forms and symbols by their place in the object's lists, planes, lines and dimensions by their GUID (the core's
    /// `Picked`).
    pub selection: Selection,
    scratch: Session,
    /// The draft as it was when it was opened or last saved or loaded: it has unsaved changes when the session's is another.
    saved: Arc<Model>,
    // One for each later slice, empty in slice 1 and filled by its own (the lanes share no file).
    pub views: views::Views,
    pub scene: scene::Scene,
    pub props: props::Props,
    pub ribbon: ribbon::Ribbon,
    pub dialogs: dialogs::Dialogs,
    pub tools: tools::Tools,
    pub dims: dims::Dims,
    pub handles: handles::Handles,
    pub sketch: sketch::Sketch,
    pub adaptive: adaptive::Adaptive,
}

/// A session of its own with the project's materials and pictures (what an object's forms are made of), its line styles and fill
/// patterns (what its symbols are drawn in), and the object `load` brings in.
/// Its history starts there, so Undo never takes the object itself away.
fn draft(base: &Model, load: &Value) -> Result<Session, String> {
    let mut s = Session::new();
    {
        let m = s.model_mut();
        // A new session starts with the starter objects: the draft holds one object, the one that is edited.
        m.objects = Default::default();
        m.materials = base.materials.clone();
        m.images = base.images.clone();
        m.line_patterns = base.line_patterns.clone();
        m.line_styles = base.line_styles.clone();
        m.fill_patterns = base.fill_patterns.clone();
    }
    s.execute("object", load)?;
    let model = Arc::clone(&s.model);
    s.reset_shared(model, None);
    Ok(s)
}

impl ObjectDoc {
    fn new(id: DocId, scratch: Session, path: Option<PathBuf>, original: Option<String>) -> ObjectDoc {
        let saved = Arc::clone(&scratch.model);
        ObjectDoc {
            id,
            path,
            original,
            selection: Selection::default(),
            scratch,
            saved,
            views: views::Views::new(),
            scene: scene::Scene::new(),
            props: props::Props::default(),
            ribbon: ribbon::Ribbon::default(),
            dialogs: dialogs::Dialogs::default(),
            tools: tools::Tools::default(),
            dims: dims::Dims::default(),
            handles: handles::Handles::default(),
            sketch: sketch::Sketch::default(),
            adaptive: adaptive::Adaptive::default(),
        }
    }

    /// Edit Object: the project's object `name` as it is defined, in a draft of its own.
    pub fn from_project(id: DocId, base: &Model, name: &str) -> Result<ObjectDoc, String> {
        let object = base.objects.get(name).ok_or_else(|| crate::lang::tf("The project has no object named {}", &[name]))?;
        let definition = serde_json::to_value(object).map_err(|e| e.to_string())?;
        let session = draft(base, &json!({"name": name, "definition": definition}))?;
        Ok(ObjectDoc::new(id, session, None, Some(name.to_string())))
    }

    /// New Object: a blank one of `category` named `name`, as egui's editor starts one.
    pub fn blank(id: DocId, base: &Model, category: Category, name: &str) -> Result<ObjectDoc, String> {
        let session = draft(base, &json!({"name": name, "definition": blank_definition(category)?}))?;
        Ok(ObjectDoc::new(id, session, None, None))
    }

    /// Open Object: the object in the file at `path` (OpenArchiStudio's own JSON, as Load Object reads it), the project left as it is. A file
    /// that is not an object says why.
    pub fn from_file(id: DocId, base: &Model, path: &Path) -> Result<ObjectDoc, String> {
        let session = draft(base, &json!({"path": path.to_string_lossy()}))?;
        Ok(ObjectDoc::new(id, session, Some(path.to_path_buf()), None))
    }

    /// The object's name in the draft.
    pub fn name(&self) -> String {
        self.scratch.model.objects.keys().next().cloned().unwrap_or_default()
    }

    pub fn object_definition(&self) -> Option<&ObjectDefinition> {
        self.scratch.model.objects.values().next()
    }

    /// The type the views preview: the one picked (slice 5), else the first.
    pub fn preview_type(&self) -> String {
        let first = || self.object_definition().and_then(|f| f.types.keys().next().cloned());
        self.views
            .type_name
            .clone()
            .filter(|n| self.object_definition().is_some_and(|f| f.types.contains_key(n)))
            .or_else(first)
            .unwrap_or_default()
    }

    /// The draft's model: what the views, the Properties and the dialogs of the later slices read.
    pub fn model(&self) -> &Arc<Model> {
        &self.scratch.model
    }

    /// A change to the object: a patch of the `object` command (`form`, `symbol`, `ref_plane`, `parameter`, `rename` and the rest), the
    /// object's own name added. A refusal changes nothing; a change is one step of the document's history.
    pub fn edit(&mut self, mut patch: Value) -> Result<Value, String> {
        let name = self.name();
        let Some(fields) = patch.as_object_mut() else { return Err("a change to an object is an object".to_string()) };
        fields.insert("name".into(), json!(name));
        let reply = self.scratch.execute("object", &patch)?;
        self.tidy();
        Ok(reply)
    }

    /// A command of the core run on the draft's session as it is given (`edit_work_plane` and the like, which name the object themselves,
    /// and the history's `undo` a dialog takes back what it did with). A refusal changes nothing.
    pub fn run(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        let reply = self.scratch.execute(command, params)?;
        self.tidy();
        Ok(reply)
    }

    pub fn undo(&mut self) -> bool {
        self.step("undo")
    }

    pub fn redo(&mut self) -> bool {
        self.step("redo")
    }

    fn step(&mut self, command: &str) -> bool {
        let done = self.scratch.execute(command, &json!({})).is_ok();
        self.tidy();
        done
    }

    /// What is selected still exists: a part that an edit, an undo or a redo took away drops out.
    fn tidy(&mut self) {
        match self.scratch.model.objects.values().next() {
            Some(object) => self.selection.prune(object),
            None => self.selection.clear(),
        }
    }

    /// Delete: what is selected goes, as one step: forms, symbols, reference planes, reference lines, dimensions, nested instances and
    /// connectors. True when something went; the core refuses what cannot (a datum), and then nothing does.
    pub fn delete_selection(&mut self) -> Result<bool, String> {
        let Some(f) = self.object_definition() else { return Ok(false) };
        let (mut forms, mut symbols, mut planes, mut lines, mut dimensions) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut nested, mut gone_connectors) = (Vec::new(), Vec::new());
        for p in self.selection.items() {
            match *p {
                Picked::Form(i) => forms.extend(f.forms.get(i).map(|x| x.guid)),
                Picked::Symbol(i) => symbols.extend(f.symbols.get(i).map(|x| x.guid)),
                Picked::Plane(g) => planes.push(g),
                Picked::Line(g) => lines.push(g),
                Picked::Dimension(g) => dimensions.push(g),
                // A part with no GUID yet (made since the object was loaded) is named by its place: the core takes either.
                Picked::Nested(i) => {
                    nested.extend(f.nested_instances.get(i).map(|x| if x.guid.is_nil() { json!(x.id) } else { json!(x.guid) }))
                }
                Picked::Connector(i) => gone_connectors.push(i),
            }
        }
        // The connectors left, which the command takes whole (it has no patch that takes one away).
        let left: Vec<_> = f.connectors.iter().enumerate().filter(|(i, _)| !gone_connectors.contains(i)).map(|(_, c)| c.clone()).collect();
        let connectors = (left.len() != f.connectors.len()).then_some(left);
        let mut patch = serde_json::Map::new();
        for (key, guids) in [
            ("delete_form", forms),
            ("delete_symbol", symbols),
            ("delete_ref_plane", planes),
            ("delete_ref_line", lines),
            ("delete_dimension", dimensions),
        ] {
            if !guids.is_empty() {
                patch.insert(key.into(), json!(guids));
            }
        }
        if !nested.is_empty() {
            patch.insert("delete_nested_instance".into(), Value::Array(nested));
        }
        if let Some(left) = connectors {
            patch.insert("connectors".into(), json!(left));
        }
        if patch.is_empty() {
            return Ok(false);
        }
        self.edit(Value::Object(patch))?;
        self.selection.clear();
        Ok(true)
    }

    /// The draft has changes that were not saved, loaded or put in the Favorites.
    pub fn unsaved(&self) -> bool {
        !Arc::ptr_eq(&self.saved, &self.scratch.model)
    }

    pub fn mark_saved(&mut self) {
        self.saved = Arc::clone(&self.scratch.model);
    }

    /// Save As: the object written to the file at `path` (`object {save}`), which Save writes to from now on.
    pub fn save_to(&mut self, path: &Path) -> Result<(), String> {
        let name = self.name();
        self.scratch.execute("object_export", &json!({"objects":[name],"path": path.to_string_lossy()}))?;
        self.path = Some(path.to_path_buf());
        self.mark_saved();
        Ok(())
    }

    /// Add to Favorites: the object kept in the file at `favorites` (the user's own when none). Run on a copy of the session, as egui
    /// runs it on a draft: the command is not an edit of this one.
    pub fn add_to_favorites(&mut self, favorites: Option<&Path>) -> Result<(), String> {
        let mut params = json!({"action": "save", "kind": "object", "name": self.name()});
        if let (Some(path), Some(fields)) = (favorites, params.as_object_mut()) {
            fields.insert("path".into(), json!(path.to_string_lossy()));
        }
        let mut copy = Session::new();
        copy.model = Arc::clone(&self.scratch.model);
        copy.execute("favorite", &params)?;
        self.mark_saved();
        Ok(())
    }

    /// The object as a file holds it.
    pub fn definition(&self) -> Result<Value, String> {
        let object = self.object_definition().ok_or_else(|| "the document has no object".to_string())?;
        serde_json::to_value(object).map_err(|e| e.to_string())
    }

    /// The `object` command's parameters that make the project's object what the draft is, `overwrite` added when the project has one
    /// of its name and the user chose how.
    pub fn load_params(&self, overwrite: Option<Overwrite>) -> Result<Value, String> {
        let mut params = json!({"name": self.name(), "definition": self.definition()?});
        if let (Some(how), Some(fields)) = (overwrite, params.as_object_mut()) {
            fields.insert("overwrite".into(), json!(how.name()));
        }
        Ok(params)
    }
}

/// A blank object of `category`, as egui's editor starts one: a box (a door's or a window's, two jambs and a leaf in the opening).
fn blank_definition(category: Category) -> Result<Value, String> {
    let length = |name: &str, value: f64| json!({"name": name, "value": value});
    let block = |x: [&str; 2], y: [&str; 2], z: [&str; 2]| json!({"profile": [[x[0], y[0]], [x[1], y[0]], [x[1], y[1]], [x[0], y[1]]], "from": z[0], "to": z[1]});
    let definition = if category.hosted() {
        let door = category == Category::Door;
        json!({"category": category, "parameters": [length("Width", 900.0), length("Height", if door { 2100.0 } else { 1200.0 }), length("Sill Height", if door { 0.0 } else { 900.0 })],
               "types": {"900": {}},
               "forms": [block(["-Width / 2", "-Width / 2 + 50"], ["-Wall Thickness / 2", "Wall Thickness / 2"], ["0", "Height"]),
                         block(["Width / 2 - 50", "Width / 2"], ["-Wall Thickness / 2", "Wall Thickness / 2"], ["0", "Height"]),
                         block(["-Width / 2 + 50", "Width / 2 - 50"], ["-20", "20"], ["0", "Height - 50"])]})
    } else {
        json!({"category": category, "parameters": [length("Width", 1000.0), length("Depth", 600.0), length("Height", 750.0)],
               "types": {"1000 x 600": {}},
               "forms": [block(["-Width / 2", "Width / 2"], ["-Depth / 2", "Depth / 2"], ["0", "Height"])]})
    };
    let mut object: ObjectDefinition = serde_json::from_value(definition).map_err(|e| e.to_string())?;
    if category == Category::Window {
        sill_plane(&mut object);
    }
    serde_json::to_value(&object).map_err(|e| e.to_string())
}

/// A window's Sill (F10c): a reference plane on Ref. Level, seen edge on in the elevations, Align-locked to it so a Height
/// dimensioned from it moves its head alone. A window's axes rise from its sill, so the two lie on one another.
fn sill_plane(object: &mut ObjectDefinition) {
    let guid = Guid::new();
    object.planes.push(RefPlane {
        id: 0,
        guid,
        name: crate::lang::t("Sill").to_string(),
        start: [-1500.0, 0.0, 0.0],
        end: [1500.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        reference: Default::default(),
        defines_origin: false,
        subcategory: None,
        level: false,
        pivot: None,
        turned: None,
    });
    object.dimensions.push(ObjectDimension {
        id: 0,
        guid: Guid::new(),
        view: DimView::Front,
        refs: vec![DimRef::Plane(REF_LEVEL), DimRef::Plane(guid)],
        at: [1300.0, 0.0, 0.0],
        label: None,
        locked: vec![Lock { segment: 0, length: 0.0 }],
        equal: false,
        alignment: true,
        kind: DimKind::Aligned,
    });
}

#[cfg(test)]
mod tests;
