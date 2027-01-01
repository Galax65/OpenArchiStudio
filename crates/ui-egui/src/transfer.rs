//! The eyedropper and the syringe, Archicad's Parameter Transfer: Alt+click takes an element's settings and makes them those the
//! next one of its kind is drawn with; Ctrl+Alt+click (⌘+Alt on a Mac) gives them to the element clicked. What a setting is, and
//! the change, are the core's (`pick_up_settings`, `inject_settings`).

use std::collections::BTreeMap;

use egui::Modifiers;
use openarchistudio_core::model::{Element, Id, Location};
use openarchistudio_core::transfer::{TOP_STOREYS, level_up};
use openarchistudio_i18n::msg;
use serde_json::{Value, json};

mod cursor;
pub(crate) mod sets;
use crate::lang::{t, tf};
use crate::{BimApp, Status, Tool};
pub(crate) use cursor::Hit;

/// What a click takes or gives, by the keys held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Transfer {
    PickUp,
    Inject,
}

impl Transfer {
    pub(crate) fn prompt(self) -> &'static str {
        match self {
            Self::PickUp => msg!("Click an element to pick up its settings. Esc cancels."),
            Self::Inject => msg!("Click a matching element to inject settings. Esc cancels."),
        }
    }
}

/// What the eyedropper holds: the reply of `pick_up_settings`.
#[derive(Default)]
pub(crate) struct Held {
    reply: Option<Value>,
    project: Option<u64>,
    defaults: BTreeMap<String, Value>,
    pub(crate) armed: Option<Transfer>,
    pub(crate) set: String,
    pub(crate) editor: Option<sets::Editor>,
    face_finish: Option<String>,
    pub(crate) pen: Option<u8>,
    pub(crate) material: Option<String>,
    pub(crate) surface: Option<String>,
    pub(crate) pattern: Option<String>,
    pub(crate) style: Option<String>,
    pub(crate) fill: Option<String>,
    hover: Option<egui::Pos2>,
    anchor: Option<egui::Rect>,
    popup: bool,
    /// How many times the syringe gave it over a contour with no line down: what Ctrl+Z there takes back.
    given: usize,
}

impl Held {
    pub(crate) fn active_set(&self, m: &openarchistudio_core::model::Model) -> &str {
        if self.project.is_none_or(|uid| uid == m.uid)
            && (openarchistudio_core::transfer::Set::PRESETS.contains(&self.set.as_str()) || m.types.transfer_sets.contains_key(&self.set))
        {
            &self.set
        } else {
            "all"
        }
    }

    /// A project opening uses `type` at placement and `variant` in the stored element.
    /// Populate the preview too, so clearance and the frame position match the click.
    pub(crate) fn opening(&self, uid: u64, category: &str, p: &mut Value) {
        let Some(settings) = self.defaults.get(category).filter(|_| self.project == Some(uid)) else { return };
        if settings["object"] != p["object"] || &settings["variant"] != p.get("variant").unwrap_or(&p["type"]) {
            return;
        }
        for key in ["sill", "frame_offset", "slanted", "surround", "values"] {
            let field = if key == "values" && p["object"].is_null() { "params" } else { key };
            if p.get(field).is_none() && !settings[key].is_null() {
                p[field] = settings[key].clone();
            }
        }
    }

    fn attributes(&mut self, model: &openarchistudio_core::model::Model, id: Id, category: &str, settings: &Value) {
        if let Some(pen) = model.element_pen(id) {
            self.pen = Some(pen);
        }
        let style = settings["style"].as_str().or_else(|| settings["line_style"].as_str());
        if let Some((name, line)) = style.and_then(|n| model.line_styles.get_key_value(n)) {
            self.style = Some(name.clone());
            self.pattern.clone_from(&line.pattern);
        }
        let ty = settings["type"].as_str().unwrap_or_default();
        if category == "region"
            && let Some(region) = model.region_types.get(ty)
        {
            self.fill = region.foreground.clone().or_else(|| region.background.clone());
        }
        let material = settings["material"]
            .as_str()
            .or_else(|| model.type_layers(category, ty).iter().find(|l| !l.material.is_empty()).map(|l| l.material.as_str()));
        if let Some((name, m)) = material.and_then(|n| model.materials.get_key_value(n)) {
            self.material = Some(name.clone());
            self.surface = Some(m.building.as_ref().map_or_else(|| name.clone(), |b| b.finish.clone()));
        }
        if let Some(surface) = settings["surface"].as_str() {
            self.surface = Some(surface.into());
        }
    }

    pub(crate) fn placement(&self, uid: u64, command: &str, params: &Value) -> Option<Value> {
        use openarchistudio_core::transfer::{Group, placement};
        if self.project != Some(uid) {
            return None;
        }
        let category = placement(command)?;
        let mut defaults = self.defaults.get(category)?.clone();
        let fields = defaults.as_object_mut()?;
        // Never reselect an old object after the user chose another one.
        if ["type", "object", "variant"].iter().any(|key| params.get(key).is_some_and(|v| fields.get(*key) != Some(v))) {
            return None;
        }
        fields.retain(|key, _| {
            !matches!(Group::of(key), Group::Type | Group::Layer)
                && params.get(key).is_none()
                && !(key == "top_storeys" && (params.get("top_level").is_some() || params.get("height").is_some()))
                && !(key == "height" && params.get("top_level").is_some())
                && !(key == "values" && params.get("params").is_some())
        });
        if fields.is_empty() {
            return None;
        }
        let mut p = params.clone();
        p["picked_defaults"] = defaults;
        Some(p)
    }

    /// Another tool, and another contour: Ctrl+Z there is not for what was given before.
    pub(crate) fn forget_given(&mut self) {
        self.given = 0;
    }
}

impl BimApp {
    /// The eyedropper or the syringe, by the keys held, where a click selects: with Modify, or a tool with no point down yet, one
    /// that has only begun its contour (the Floor tool's) among them.
    pub(crate) fn transfer_keys(&self, mods: Modifiers) -> Option<Transfer> {
        let waits = crate::archicad::waits_for_its_first_point(&self.tool);
        let ready = match &self.sketch {
            Some(sketch) => waits && sketch.waits_for_its_first_line(),
            None => waits || self.tool == Tool::Modify,
        };
        if !ready
            || self.passive
            || self.outline_pending
            || self.roof_edge_edit.is_some()
            || self.dimension_refs_edit.is_some()
            || self.ac.transfer.editor.is_some()
        {
            return None;
        }
        if mods.alt && !mods.shift && self.archicad_selection() {
            Some(if mods.command || mods.ctrl { Transfer::Inject } else { Transfer::PickUp })
        } else {
            self.ac.transfer.armed.filter(|_| !mods.any())
        }
    }

    pub(crate) fn start_transfer(&mut self, mode: Transfer) {
        let tfer = &mut self.ac.transfer;
        if tfer.armed.take() == Some(mode) {
            self.status = Status::default();
            return;
        }
        if !self.selection.is_empty() {
            match mode {
                Transfer::PickUp => self.pick_up_parameters(self.selection.first().copied(), false),
                Transfer::Inject => self.inject_parameters(&self.selection.clone()),
            }
            return;
        }
        if mode == Transfer::Inject && (self.ac.transfer.reply.is_none() || self.ac.transfer.project != Some(self.session.model.uid)) {
            self.inject_parameters(&[]);
            return;
        }
        if self.sketch.as_ref().is_some_and(|s| !s.waits_for_its_first_line()) || self.outline_pending || self.passive {
            return;
        }
        if !crate::archicad::waits_for_its_first_point(&self.tool) && self.tool != Tool::Modify {
            self.set_tool(Tool::Modify);
        }
        self.ac.selection_corner = None;
        self.ac.transfer.armed = Some(mode);
        self.status = Status { text: t(mode.prompt()).into(), error: false };
    }

    /// The eyedropper's or the syringe's click on `found`; false where the keys held are neither's.
    pub(crate) fn transfer_click(&mut self, found: &[Id], mods: Modifiers) -> bool {
        match self.transfer_keys(mods) {
            Some(Transfer::PickUp) => self.pick_up_parameters(found.first().copied(), true),
            Some(Transfer::Inject) => self.inject_parameters(found),
            None => return false,
        }
        if !self.status.error {
            self.ac.transfer.armed = None;
        }
        true
    }

    /// Takes the settings of `from`, and sets the tool that makes its like to them. With `arm`, as Alt+click does, that tool is taken up
    /// too; the toolbar's button leaves Modify in hand, for the next element to be selected.
    pub(crate) fn pick_up_parameters(&mut self, from: Option<Id>, arm: bool) {
        let Some((id, category)) = from.and_then(|id| Some((id, self.session.model.elements.get(id)?.category()))) else {
            self.status = Status { text: t(msg!("Pick Up Parameters: click an element, or select one first.")).into(), error: true };
            return;
        };
        let Some(reply) = self.run("pick_up_settings", json!({"from": id})) else { return };
        let m = std::sync::Arc::clone(&self.session.model);
        if let Some(e) = m.elements.get(id).filter(|_| arm) {
            self.pick_up_tool(e);
        }
        self.take_defaults(id, &reply["settings"]);
        if let Some(layer) = reply["settings"]["layer"].as_u64()
            && arm
            && self.tool != Tool::Modify
        {
            self.set_tool_layer(Some(layer as u32));
        }
        if let Some(p) = &mut self.find_select {
            p.copy(&m, id);
        }
        let held = &mut self.ac.transfer;
        if held.project.is_some_and(|uid| uid != m.uid) {
            *held = Held::default();
        }
        held.project = Some(m.uid);
        held.attributes(&m, id, category, &reply["settings"]);
        held.defaults.insert(category.to_owned(), reply["settings"].clone());
        held.reply = Some(reply);
        held.face_finish = None;
        held.armed = None;
        // Why the tool could not begin here, as a floor's on an upright work plane, stays said.
        let why = std::mem::take(&mut self.status);
        let mut text = tf("Parameters picked up: {}. Ctrl+Alt+click (⌘+Option+click on a Mac) gives them to another.", &[&kind(category)]);
        if why.error {
            text = format!("{text} {}", why.text);
        }
        self.status = Status { text, error: false };
    }

    /// The tool that makes `e`, in place of the one in hand and of its contour, which has no line yet.
    fn pick_up_tool(&mut self, e: &Element) {
        let contour = self.sketch.as_ref().map(crate::sketch::Sketch::waits_for_its_first_line);
        if contour == Some(false) || !BimApp::makes(e) {
            return;
        }
        if contour.is_some() {
            self.cancel_sketch();
        }
        self.take_tool_like(e);
    }

    /// Ctrl+Z over a contour with nothing of its own to take back: what the syringe gave over it, if it did.
    pub(crate) fn undo_given(&mut self) {
        if self.ac.transfer.given > 0 && self.sketch.as_ref().is_some_and(crate::sketch::Sketch::waits_for_its_first_line) {
            self.ac.transfer.given -= 1;
            self.run("undo", json!({}));
        }
    }

    /// Gives `ids` what the eyedropper holds.
    pub(crate) fn inject_parameters(&mut self, ids: &[Id]) {
        let error = |text: &str| Status { text: t(text).into(), error: true };
        let Some(held) = self.ac.transfer.reply.as_ref().filter(|_| self.ac.transfer.project == Some(self.session.model.uid)) else {
            self.status = error(msg!("Inject Parameters: pick up an element's parameters first, with Alt+click."));
            return;
        };
        if ids.is_empty() {
            self.status = error(msg!("Inject Parameters: click an element, or select some first."));
            return;
        }
        let category = held["category"].as_str().unwrap_or_default().to_owned();
        let model = &self.session.model;
        if !ids.iter().any(|id| model.elements.get(*id).is_some_and(|e| e.category() == category)) {
            let text = tf("Inject Parameters: the parameters held ({}) go only to elements of the same kind.", &[&kind(&category)]);
            self.status = Status { text, error: true };
            return;
        }
        let mut params = held.clone();
        params["set"] = json!(self.ac.transfer.active_set(model));
        let active = self.layer_id().and_then(|view| model.layer_state(view));
        let eligible: Vec<_> = ids
            .iter()
            .copied()
            .filter(|id| {
                model.elements.get(*id).is_some_and(|e| e.category() == category)
                    && !model.is_pinned(*id)
                    && active.is_none_or(|state| !state.locked.contains(&model.project_layer(*id)))
            })
            .collect();
        if eligible.is_empty() {
            self.status = error(msg!("The target is pinned or on a locked layer."));
            return;
        }
        params["ids"] = json!(eligible);
        if let Some(reply) = self.run("inject_settings", params) {
            let n = reply["modified"].as_array().map_or(0, Vec::len);
            self.ac.transfer.given += usize::from(n > 0 && self.sketch.is_some());
            let mut text = tf("Parameters given to {} element(s)", &[&n.to_string()]);
            if ids.len() > eligible.len() {
                text.push_str(&tf(" · Skipped: {}", &[&(ids.len() - eligible.len()).to_string()]));
            }
            self.status = Status { text, error: false };
        }
    }

    /// What the tools keep of `settings`, those of element `id`: its type, and what their Info Box shows.
    fn take_defaults(&mut self, id: Id, settings: &Value) {
        let m = std::sync::Arc::clone(&self.session.model);
        let Some(e) = m.elements.get(id) else { return };
        let setting = |k: &str| settings[k].as_str().map(str::to_owned);
        let category = e.category();
        if let (Some(object), Some(variant)) = (setting("object"), setting("variant")) {
            if matches!(e, Element::Component(_) | Element::Door(_) | Element::Window(_)) {
                let values: BTreeMap<String, Value> =
                    settings["values"].as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
                self.ac.objects.set_inputs(category, &object, &variant, values);
            }
            match e {
                Element::Component(_) => self.component = Some((object, variant)),
                _ => {
                    self.opening_objects.insert(category, object);
                    self.types.insert(category, variant);
                }
            }
        } else if let Some(name) = setting("type").or_else(|| setting("variant")) {
            self.opening_objects.remove(category);
            self.types.insert(category, name);
        }
        let top = || -> (Option<Option<Id>>, Option<String>) {
            let level = match e {
                Element::Wall(w) => w.level,
                Element::Column(c) | Element::StructuralColumn(c) => c.level,
                _ => return (None, None),
            };
            let level = self.plan_level().map_or(level, |id| m.guid(id));
            let height = settings["height"].as_f64().map(|h| m.units.length(h));
            let to = match settings[TOP_STOREYS].as_u64().and_then(|n| usize::try_from(n).ok()) {
                Some(1) => None,
                Some(n) => Some(level_up(&m, level, n).and_then(|g| m.elements.id(g))),
                None => Some(None),
            };
            (to, height)
        };
        match e {
            Element::Wall(_) => {
                let (to, height) = top();
                self.wall_top = to;
                self.wall_height = height.unwrap_or_else(|| self.wall_height.clone());
                self.wall_location = settings["location"].as_str().and_then(Location::from_name).unwrap_or_default();
            }
            Element::Column(_) | Element::StructuralColumn(_) => {
                let (to, height) = top();
                self.column_top = to;
                self.column_height = height.unwrap_or_else(|| self.column_height.clone());
            }
            e if e.run().is_some() => {
                if let Ok(j) = serde_json::from_value(settings["justify"].clone()) {
                    self.run_justify = j;
                }
            }
            Element::DetailLine(l) => {
                self.line_style.clone_from(&l.style);
                self.line_markers = [l.start_marker, l.end_marker];
            }
            _ => {}
        }
    }
}

fn kind(category: &str) -> String {
    crate::lang::category(category, false)
}

impl BimApp {
    /// A face transfers its visible finish. An edge or node uses the whole morph.
    pub(crate) fn transfer_face(&mut self, id: Id, face: usize, mode: Transfer) {
        let model = &self.session.model;
        let Some(morph) = model.morph(id) else { return };
        let Some(f) = morph.body.faces.get(face) else { return };
        if mode == Transfer::PickUp {
            let finish = morph.finish(model, f.finish.as_deref()).to_owned();
            self.pick_up_parameters(Some(id), true);
            if !self.status.error {
                self.ac.transfer.surface = Some(finish.clone());
                self.ac.transfer.face_finish = Some(finish.clone());
                self.status.text = tf("Face surface: {}", &[&finish]);
            }
        } else {
            let held = &self.ac.transfer;
            let Some(reply) = held.reply.as_ref().filter(|r| held.project == Some(model.uid) && r["category"] == "morph") else {
                self.status = Status { text: t(msg!("Pick up a morph or a morph face first.")).into(), error: true };
                return;
            };
            let set = openarchistudio_core::transfer::Set::named(&model.types.transfer_sets, held.active_set(model)).unwrap_or_default();
            if !set.includes("morph", "surface") || model.is_pinned(id) {
                self.status = Status { text: t(msg!("The target or transfer set does not allow surface changes.")).into(), error: true };
                return;
            }
            let settings = &reply["settings"];
            let finish = held.face_finish.as_deref().or_else(|| settings["surface"].as_str()).or_else(|| settings["material"].as_str());
            if let Some(finish) = finish {
                let p = json!({"id":id,"action":"finish","faces":[face],"material":finish});
                if self.run("edit_morph", p).is_some() {
                    self.ac.transfer.armed = None;
                }
            }
        }
    }
}
