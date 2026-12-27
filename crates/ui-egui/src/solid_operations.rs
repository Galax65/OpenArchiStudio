//! Persistent modeless solid operations palette. Store stable references to
//! the picked operands. Maintenance always follows the live selection instead.
use crate::{BimApp, Sheet, Tool, lang::t};
use egui::{Context, Modifiers};
use openarchistudio_core::ids::Guid;
use openarchistudio_core::model::{Id, Model};
use openarchistudio_core::solid_operations::{self as ops, Kind, Link, Surface};
use openarchistudio_i18n::msg;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::{Arc, Weak};

mod connections;
mod palette;

#[derive(Default)]
pub(crate) struct Controls {
    panel: Option<Palette>,
    access: RefCell<Relations>,
    grip: connections::Grip,
    light: Vec<Id>,
    source: Option<(Sheet, Id, Weak<Model>)>,
}

#[derive(Default)]
struct Relations {
    model: Weak<Model>,
    links: Arc<Vec<Link>>,
}

impl Controls {
    // The menu is queried on every frame. Re-index native and imported links
    // once per snapshot, without pinning a model after undo or a project change.
    fn links(&self, m: &Arc<Model>) -> Arc<Vec<Link>> {
        let mut r = self.access.borrow_mut();
        if !r.model.ptr_eq(&Arc::downgrade(m)) {
            r.model = Arc::downgrade(m);
            r.links = Arc::new(ops::links(m));
        }
        Arc::clone(&r.links)
    }

    pub(crate) fn highlight(&self, model: &Arc<Model>, sheet: Sheet, picked: &[Id]) -> &[Id] {
        if self.source.as_ref().is_some_and(|(s, id, m)| *s == sheet && picked == [*id] && m.ptr_eq(&Arc::downgrade(model))) {
            &self.light
        } else {
            &[]
        }
    }
}

struct Palette {
    targets: Vec<Guid>,
    operators: Vec<Guid>,
    operation: Kind,
    surface: Surface,
    message: String,
}

impl Default for Palette {
    fn default() -> Self {
        Self { targets: vec![], operators: vec![], operation: Kind::Subtract, surface: Surface::Operator, message: String::new() }
    }
}

fn name(operation: Kind) -> &'static str {
    match operation {
        Kind::Subtract => msg!("Subtraction"),
        Kind::SubtractUp => msg!("Subtraction with upward extrusion"),
        Kind::SubtractDown => msg!("Subtraction with downward extrusion"),
        Kind::Intersect => msg!("Intersection"),
        Kind::Union => msg!("Addition"),
    }
}

fn surface_name(surface: Surface) -> &'static str {
    match surface {
        Surface::Operator => msg!("Inherit attributes of operator"),
        Surface::Target => msg!("Use own attributes"),
    }
}

fn remembered(m: &Model, keys: &[Guid]) -> Vec<Id> {
    keys.iter().filter_map(|&g| m.elements.id(g)).filter(|&id| m.elements.get(id).is_some_and(ops::eligible)).collect()
}

fn stories(m: &Model, ids: &[Id]) -> BTreeSet<Id> {
    ids.iter().filter_map(|&id| m.elements.id(m.level_of(m.elements.get(id)?)?)).collect()
}

fn unlocked(app: &BimApp, id: Id) -> bool {
    let m = &app.session.model;
    !m.is_pinned(id)
        && !app.layer_id().is_some_and(|view| m.layer_state(view).is_some_and(|s| s.locked.contains(&m.project_layer(id))))
        && app.session.group_scope().is_none_or(|scope| scope.editable(id))
}

fn candidates(app: &BimApp) -> Vec<Id> {
    let mut seen = BTreeSet::new();
    app.selection.iter().copied().filter(|&id| seen.insert(id) && app.session.model.elements.get(id).is_some_and(ops::eligible)).collect()
}

/// Return to the objects' own floor, or to 3D when no single floor will do.
/// Related elements can be added without losing the selection on another floor.
fn select(app: &mut BimApp, mut ids: Vec<Id>, add: bool) {
    if let Some(scope) = app.session.group_scope() {
        ids.retain(|&id| scope.editable(id));
    }
    if ids.is_empty() {
        return;
    }
    let mut levels = stories(&app.session.model, &ids);
    if add {
        levels.extend(stories(&app.session.model, &app.selection));
    }
    if app.plan_key().is_some() && app.sketch.is_none() {
        if levels.len() > 1 {
            app.open_3d(None);
        } else if let Some(&level) = levels.first()
            && Some(level) != app.plan_level()
        {
            app.open_sheet(if matches!(app.sheet, Sheet::Ceiling(_)) { Sheet::Ceiling(level) } else { Sheet::Plan(level) });
        }
    }
    app.merge_selection(ids, Modifiers { command: add, ..Default::default() });
}

#[derive(Default)]
struct Related {
    // Keys are the *picked* elements on each side, not their neighbours.
    targets: BTreeSet<Id>,
    operators: BTreeSet<Id>,
    add_targets: BTreeSet<Id>,
    add_operators: BTreeSet<Id>,
    internal: bool,
    remove_targets: bool,
    remove_operators: bool,
    remove_internal: bool,
}

impl Related {
    fn of(app: &BimApp, links: &[Link]) -> Self {
        let picked: BTreeSet<_> = app.selection.iter().copied().collect();
        let mut r = Self::default();
        let (mut locked_from, mut locked_to, mut locked_pair) = (false, false, false);
        for &Link { target, operator, .. } in links {
            let from = picked.contains(&target);
            let to = picked.contains(&operator);
            if !(from || to) {
                continue;
            }
            let locked = !unlocked(app, target);
            if from {
                r.targets.insert(target);
                locked_from |= locked;
                if !to {
                    r.add_operators.insert(operator);
                }
            }
            if to {
                r.operators.insert(operator);
                locked_to |= locked;
                if !from {
                    r.add_targets.insert(target);
                }
            }
            if from && to {
                r.internal = true;
                locked_pair |= locked;
            }
        }
        r.remove_targets = !locked_to && !r.operators.is_empty();
        r.remove_operators = !locked_from && !r.targets.is_empty();
        r.remove_internal = !locked_pair && r.internal;
        r
    }
}

impl BimApp {
    pub(crate) fn solid_view(&self) -> bool {
        !self.home.shown
            && self.sketch.is_none()
            && self.roof_edge_edit.is_none()
            && matches!(self.sheet, Sheet::Plan(_) | Sheet::Ceiling(_) | Sheet::Section(_) | Sheet::View3D)
    }

    pub(crate) fn has_solid_selection(&self) -> bool {
        self.selection.iter().any(|&id| self.session.model.elements.get(id).is_some_and(ops::eligible))
    }

    pub(crate) fn can_disconnect_solids(&self) -> bool {
        let links = self.solids.links(&self.session.model);
        let picked: BTreeSet<_> = self.selection.iter().copied().collect();
        let mut found = false;
        for link in links.iter().filter(|l| picked.contains(&l.target) || picked.contains(&l.operator)) {
            if !unlocked(self, link.target) {
                return false;
            }
            found = true;
        }
        found
    }

    pub(crate) fn disconnect_solids(&mut self) {
        if self.solid_view() && self.can_disconnect_solids() {
            self.run("solid_operation", json!({"action":"remove","ids": self.selection}));
        }
    }

    pub(crate) fn open_solid_operations(&mut self) -> bool {
        if !self.solid_view() {
            return false;
        }
        if self.tool != Tool::Modify {
            self.set_tool(Tool::Modify);
        }
        self.solids.panel.get_or_insert_with(Palette::default);
        true
    }

    pub(crate) fn solid_operations_window(&mut self, ctx: &Context) {
        let active = self.solid_view();
        let mut controls = std::mem::take(&mut self.solids);
        let previous = std::mem::take(&mut controls.light);
        controls.source = None;
        if active && let [id] = self.selection.as_slice() {
            let id = *id;
            let model = Arc::clone(&self.session.model);
            let links = controls.links(&model);
            let direct: Vec<_> = links.iter().filter(|l| l.target == id || l.operator == id).copied().collect();
            if !direct.is_empty() {
                controls.light = controls.grip.show(self, ctx, id, &direct);
                controls.source = Some((self.sheet, id, Arc::downgrade(&model)));
            }
        }
        if controls.light != previous {
            ctx.request_repaint();
        }
        if !self.home.shown
            && let Some(mut panel) = controls.panel.take()
        {
            let links = controls.links(&self.session.model);
            if panel.show(self, ctx, &links) {
                controls.panel = Some(panel);
            }
        }
        self.solids = controls;
    }
}

impl Palette {
    fn store(&mut self, m: &Model, picked: &[Id], targets: bool) {
        let refs = picked.iter().map(|&id| m.guid(id)).collect();
        if targets {
            self.targets = refs;
        } else {
            self.operators = refs;
        }
        self.message.clear();
    }

    fn execute(&mut self, app: &mut BimApp, request: Value) {
        if app.run("solid_operation", request).is_some() {
            self.message.clear();
        } else {
            self.message.clone_from(&app.status.text);
        }
    }
}
