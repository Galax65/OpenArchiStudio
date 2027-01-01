//! Edit > Align and Edit > Distribute, as Archicad's: the selection lined up or spread in the axes of the view on screen. What
//! each does is the core's `arrange`; a shortcut can be given to any (`shortcuts::ACTIONS`).
use super::BimApp;
use super::Status;
use super::lang::t;
use super::lang::tf;
use egui::Button;
use egui::Ui;
use egui::containers::menu::SubMenuButton;
use openarchistudio_i18n::msg;
use serde_json::json;

/// Each item: its action, its label, and the parameter of `arrange` with its value.
type Item = (&'static str, &'static str, &'static str, &'static str);

pub(crate) const ALIGN: [Item; 6] = [
    ("ui.edit.align_left", msg!("Align Left"), "align", "left"),
    ("ui.edit.align_right", msg!("Align Right"), "align", "right"),
    ("ui.edit.align_top", msg!("Align Top"), "align", "top"),
    ("ui.edit.align_bottom", msg!("Align Bottom"), "align", "bottom"),
    ("ui.edit.align_center_horizontally", msg!("Center Horizontally"), "align", "center_horizontally"),
    ("ui.edit.align_center_vertically", msg!("Center Vertically"), "align", "center_vertically"),
];

pub(crate) const DISTRIBUTE: [Item; 3] = [
    ("ui.edit.distribute_x", msg!("Distribute Along X"), "distribute", "x"),
    ("ui.edit.distribute_y", msg!("Distribute Along Y"), "distribute", "y"),
    ("ui.edit.distribute_xy", msg!("Distribute Along XY"), "distribute", "xy"),
];

impl BimApp {
    fn can_arrange(&self) -> bool {
        self.selection.len() > 1 && self.annotation_view().is_some() && self.sketch.is_none()
    }

    /// Runs the action `id`, when it is one of these.
    pub(crate) fn arrange_action(&mut self, id: &str) -> bool {
        let Some(&(_, _, how, value)) = ALIGN.iter().chain(&DISTRIBUTE).find(|item| item.0 == id) else { return false };
        let Some(view) = self.annotation_view().filter(|_| self.can_arrange()) else {
            let text = t(msg!("Select at least two elements in a plan, a section or an elevation")).into();
            self.status = Status { text, error: true };
            return true;
        };
        let mut params = json!({"ids": self.selection, "view": view, "ungrouped": self.group_suspended});
        params[how] = json!(value);
        if let Some(result) = self.run("arrange", params) {
            let skipped = result["skipped"].as_array().map_or(0, Vec::len);
            if skipped > 0 {
                self.status = Status { text: tf("Elements left where they were: {}", &[&skipped.to_string()]), error: false };
            }
        }
        true
    }

    pub(crate) fn arrange_menus(&mut self, ui: &mut Ui) {
        let on = self.can_arrange();
        let mut chosen = None;
        for (label, items) in [(msg!("Align"), ALIGN.as_slice()), (msg!("Distribute"), DISTRIBUTE.as_slice())] {
            ui.add_enabled_ui(on, |ui| {
                SubMenuButton::new(t(label)).ui(ui, |ui| {
                    ui.set_min_width(220.0);
                    for &(id, label, ..) in items {
                        let keys = crate::shortcuts::hint_for_action(id);
                        let button = Button::new(t(label));
                        if ui.add(if keys.is_empty() { button } else { button.shortcut_text(keys) }).clicked() {
                            chosen = Some(id);
                            ui.close();
                        }
                    }
                });
            });
        }
        if let Some(id) = chosen {
            self.arrange_action(id);
        }
    }
}
