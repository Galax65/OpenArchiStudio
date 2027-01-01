//! The eyedropper and the syringe, Archicad's Parameter Transfer: Alt+click takes an element's settings and makes them those the
//! next one of its kind is drawn with; Ctrl+Alt+click (⌘+Alt on a Mac) gives them to the element clicked. What a setting is, and
//! the change, are the core's (`pick_up_settings`, `inject_settings`).

use std::collections::BTreeMap;

use egui::{Modifiers, Pos2, Rect, Ui, vec2};
use openarchistudio_core::model::{Element, Id, Location};
use openarchistudio_core::transfer::{TOP_STOREYS, level_up};
use openarchistudio_i18n::msg;
use serde_json::{Value, json};

use crate::icons::{self, Icon};
use crate::lang::{t, tf};
use crate::style::pal;
use crate::{BimApp, Status, Tool};

/// What a click takes or gives, by the keys held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Transfer {
    PickUp,
    Inject,
}

/// What the eyedropper holds: the reply of `pick_up_settings`.
#[derive(Default)]
pub(crate) struct Held {
    reply: Option<Value>,
    /// How many times the syringe gave it over a contour with no line down: what Ctrl+Z there takes back.
    given: usize,
}

impl Held {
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
        let on = mods.alt && !mods.shift && !self.passive && self.archicad_selection() && !self.outline_pending && ready;
        on.then_some(if mods.command { Transfer::Inject } else { Transfer::PickUp })
    }

    /// The eyedropper's or the syringe's click on `found`; false where the keys held are neither's.
    pub(crate) fn transfer_click(&mut self, found: &[Id], mods: Modifiers) -> bool {
        match self.transfer_keys(mods) {
            Some(Transfer::PickUp) => self.pick_up_parameters(found.first().copied(), true),
            Some(Transfer::Inject) => self.inject_parameters(found),
            None => return false,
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
        self.ac.transfer = Held { reply: Some(reply), given: 0 };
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
        let Some(held) = &self.ac.transfer.reply else {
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
        params["ids"] = json!(ids);
        if let Some(reply) = self.run("inject_settings", params) {
            let n = reply["modified"].as_array().map_or(0, Vec::len);
            self.ac.transfer.given += usize::from(n > 0 && self.sketch.is_some());
            self.status = Status { text: tf("Parameters given to {} element(s)", &[&n.to_string()]), error: false };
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
            match settings[TOP_STOREYS].as_u64().and_then(|n| usize::try_from(n).ok()) {
                // Up to the next level, on whichever storey it is drawn.
                Some(1) => (None, None),
                Some(n) => (level_up(&m, level, n).and_then(|g| m.elements.id(g)).map(Some), None),
                None => (Some(None), settings["height"].as_f64().map(|h| m.units.length(h))),
            }
        };
        match e {
            Element::Wall(_) => {
                let (to, height) = top();
                self.wall_top = to;
                self.wall_height = height.unwrap_or_else(|| self.wall_height.clone());
                self.wall_location = settings["location"].as_str().and_then(Location::from_name).unwrap_or_default();
            }
            Element::Column(_) => {
                let (to, height) = top();
                self.column_top = to;
                self.column_height = height.unwrap_or_else(|| self.column_height.clone());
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

/// The eyedropper or the syringe by the pointer at `at`, while its keys are held.
pub(crate) fn cursor(ui: &Ui, at: Pos2, transfer: Transfer) {
    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("transfer-cursor")));
    let r = Rect::from_center_size(at + vec2(19., 18.), vec2(20., 20.));
    painter.rect_filled(r, 4., pal().surface);
    let icon = match transfer {
        Transfer::PickUp => Icon::Eyedropper,
        Transfer::Inject => Icon::Syringe,
    };
    icons::paint(&painter, icon, r.shrink(1.), pal().accent_ink);
}
