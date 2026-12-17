//! Manage > Purge Unused in an object document (egui's `purge.rs`): what nothing in the object uses (`ObjectDefinition::unused`), its parameters and the
//! objects nested in it, offered unticked; OK takes the ticked ones out of the draft as one `object` command (`delete_parameter` and
//! `delete_nested`), one step of the object's history. The project's own components say which parameters hold values.

use openarchistudio_core::model::{Element, Model};
use rune::TextEdit;
use serde_json::{Map, Value, json};

use super::MAX_REFUSAL;
use crate::discipline::{Cell, Discipline, Foot, Host, Outcome, Section};
use crate::forms::cut;
use crate::lang::t;
use crate::object::ObjectDoc;

pub struct Purge {
    parameters: Vec<(String, bool)>,
    nested: Vec<(String, bool)>,
    error: Option<String>,
}

impl Purge {
    /// Opened on the draft: `project` says which parameters a placed component of the project's object holds a value of, and which
    /// materials there are.
    pub fn open(doc: &ObjectDoc, project: &Model) -> Result<Purge, String> {
        let object = doc.object_definition().ok_or_else(|| t("There is no object in this document.").to_string())?;
        let name = doc.original.clone().unwrap_or_default();
        // Of a project's elements only a component, a door and a window name an object and hold values of its parameters; an object
        // nesting this one holds a copy of its own, which this purge doesn't change.
        let held = |p: &str| {
            project.elements.values().any(|e| match e {
                Element::Component(c) => c.object == name && c.params.contains_key(p),
                Element::Door(o) | Element::Window(o) => o.object.as_deref() == Some(name.as_str()) && o.params.contains_key(p),
                _ => false,
            })
        };
        let unused = object.unused(&held, &|m| project.materials.contains_key(m));
        Ok(Purge {
            parameters: unused.parameters.into_iter().map(|n| (n, false)).collect(),
            nested: unused.nested.into_iter().map(|n| (n, false)).collect(),
            error: None,
        })
    }

    fn empty(&self) -> bool {
        self.parameters.is_empty() && self.nested.is_empty()
    }

    fn ticked(list: &[(String, bool)]) -> Vec<String> {
        list.iter().filter(|(_, on)| *on).map(|(n, _)| n.clone()).collect()
    }
}

impl Discipline for Purge {
    fn title(&self) -> String {
        t("Purge Unused").to_string()
    }

    fn about(&self) -> String {
        if self.empty() {
            return String::new();
        }
        t("Choose which unused items to remove from this object.").to_string()
    }

    fn width(&self) -> f32 {
        420.0
    }

    fn sections(&self) -> Vec<Section> {
        if self.empty() {
            return vec![Section::new("", vec![vec![Cell::text(t("All parts of this object are in use."), 360.0)]])];
        }
        let check = |action: &'static str, i: usize, (name, on): &(String, bool)| {
            vec![Cell::Check { action, arg: i, label: name.clone(), on: *on, enabled: true }]
        };
        let mut out = Vec::new();
        if !self.parameters.is_empty() {
            let rows = self.parameters.iter().enumerate().map(|(i, p)| check("parameter", i, p)).collect();
            out.push(Section::new(t("Parameters"), rows));
        }
        if !self.nested.is_empty() {
            let rows = self.nested.iter().enumerate().map(|(i, n)| check("nested", i, n)).collect();
            out.push(Section::new(t("Nested Objects"), rows));
        }
        out.push(Section::new(
            "",
            vec![vec![Cell::text(t("Removes it from the draft. Load into Project also removes it from the project."), 360.0)]],
        ));
        out
    }

    fn edit(&self, _i: usize) -> Option<&TextEdit> {
        None
    }

    fn edit_mut(&mut self, _i: usize) -> Option<&mut TextEdit> {
        None
    }

    fn press(&mut self, action: &str, arg: usize, host: &mut dyn Host) -> Outcome {
        self.error = None;
        match action {
            "parameter" => {
                if let Some((_, on)) = self.parameters.get_mut(arg) {
                    *on = !*on;
                }
            }
            "nested" => {
                if let Some((_, on)) = self.nested.get_mut(arg) {
                    *on = !*on;
                }
            }
            "ok" => {
                let (parameters, nested) = (Self::ticked(&self.parameters), Self::ticked(&self.nested));
                if parameters.is_empty() && nested.is_empty() {
                    return Outcome::Close;
                }
                let mut patch = Map::new();
                if !parameters.is_empty() {
                    patch.insert("delete_parameter".into(), json!(parameters));
                }
                if !nested.is_empty() {
                    patch.insert("delete_nested".into(), json!(nested));
                }
                match host.execute("object", &Value::Object(patch)) {
                    Ok(_) => return Outcome::Close,
                    Err(why) => self.error = Some(cut(&why, MAX_REFUSAL)),
                }
            }
            "cancel" | "escape" => return Outcome::Close,
            _ => {}
        }
        Outcome::Keep
    }

    fn foot(&self) -> Vec<Foot> {
        vec![Foot::new("cancel", t("Cancel"), false), Foot::new("ok", t("OK"), true)]
    }

    fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}
