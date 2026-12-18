//! Selection groups have no type editor. A click selects the outermost
//! group unless grouping is suspended. Ungroup peels one level.
use super::{BimApp, lang::t};
use egui::{Button, Ui};
use openarchistudio_core::{model::Id, project_layers::assignable};
use openarchistudio_i18n::msg;
use serde_json::json;
use std::collections::BTreeSet;

impl BimApp {
    pub(crate) fn can_group_selection(&self) -> bool {
        let m = &self.session.model;
        let mut roots = BTreeSet::new();
        !self.group_suspended
            && self.session.group_scope().is_none()
            && self.selection.iter().all(|&id| {
                if !m.elements.get(id).is_some_and(assignable) {
                    return false;
                }
                roots.insert(m.selection_group(id).unwrap_or_else(|| m.guid(id)));
                true
            })
            && roots.len() > 1
    }
    pub(crate) fn can_ungroup_selection(&self) -> bool {
        !self.group_suspended
            && self.session.group_scope().is_none()
            && self.selection.iter().any(|&id| self.session.model.selection_group(id).is_some())
    }
    pub(crate) fn picked_members(&self, ids: Vec<Id>) -> Vec<Id> {
        if self.group_suspended || self.session.model.project_layers.groups.is_empty() || self.session.group_scope().is_some() {
            ids
        } else {
            self.session.model.selection_members(&ids)
        }
    }
    pub(crate) fn selection_group_action(&mut self, group: bool) {
        if self.group_suspended {
            return;
        }
        if !group && !self.can_ungroup_selection() {
            self.ungroup();
            return;
        }
        if group && !self.can_group_selection() {
            self.status = crate::Status { text: t(msg!("Select at least two elements or groups")).into(), error: true };
            return;
        }
        let action = if group { "group" } else { "ungroup" };
        if let Some(result) = self.run("selection_groups", json!({"action":action,"ids":self.selection})) {
            self.selection = result["ids"].as_array().into_iter().flatten().filter_map(|v| v.as_u64()).collect();
        }
    }
    pub(crate) fn suspend_groups(&mut self) {
        self.group_suspended = !self.group_suspended;
        if !self.group_suspended {
            let ids = std::mem::take(&mut self.selection);
            self.selection = self.picked_members(ids);
        }
        self.status = crate::Status {
            text: t(if self.group_suspended { msg!("Grouping suspended") } else { msg!("Grouping active") }).into(),
            error: false,
        };
    }
    pub(crate) fn grouping_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(249.);
        for (make, label, key, on) in [
            (true, msg!("Group selection"), "Ctrl+G", self.can_group_selection()),
            (false, msg!("Ungroup selection"), "Ctrl+Shift+G", self.can_ungroup_selection() || !self.groups_selected().is_empty()),
        ] {
            if ui.add_enabled(on, Button::new(t(label)).shortcut_text(key)).clicked() {
                self.selection_group_action(make);
                ui.close();
            }
        }
        ui.separator();
        if ui.add(Button::selectable(self.group_suspended, t(msg!("Suspend groups"))).shortcut_text("Alt+G")).clicked() {
            self.suspend_groups();
            ui.close();
        }
        if ui.checkbox(&mut self.session.auto_group, t(msg!("Autogroup"))).clicked() {
            ui.close();
        }
    }
}
