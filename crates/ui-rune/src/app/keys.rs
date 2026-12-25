//! Actions run by name: what a chord (`Ctrl+0`, `F3`) or a row of Find does in this window. The chords' table is the core's (`shortcuts`),
//! the window's own actions are `keys::ACTIONS`; each is done through the methods the buttons use (`set_tool`, `open_command`, `zoom_fit`,
//! `open_view`), so a chord and its button cannot differ. What this window cannot do yet says so in the status bar, and does nothing else.

use openarchistudio_core::engine;
use serde_json::json;

use super::App;
use crate::discipline::Kind;
use crate::discipline::report::Format;
use crate::keys::{self, Target};
use crate::lang::{t, tf};
use crate::library;
use crate::snapping::Once;
use crate::tools;
use crate::views::ViewKind;

impl App {
    /// Does what `target` names. True when it did; false when this window cannot, which the status bar says.
    pub fn run_target(&mut self, target: Target) -> bool {
        match target {
            Target::Command(id) => self.run_command(id),
            Target::Desktop(label) => self.run_desktop(label),
        }
    }

    /// Does what a chord's action id names (`cmd.undo`, `ui.view.3d`): the chords that need a file dialog are the window's, in `ui`.
    pub fn run_action(&mut self, action: &str) -> bool {
        match action {
            "ui.find" => {
                self.toggle_find();
                true
            }
            "ui.settings" => {
                self.toggle_settings();
                true
            }
            "ui.view.zoom_fit" => {
                self.zoom_fit();
                true
            }
            "ui.view.3d" => self.run_desktop("3D View"),
            "ui.view.alignment_guides" => self.run_desktop("Alignment Guides"),
            "ui.settings.shortcuts" => self.run_desktop("Keyboard Shortcuts"),
            "ui.view.plan" => {
                if let Some(level) = self.level {
                    self.open_view(ViewKind::Plan(level));
                }
                true
            }
            _ => match action.strip_prefix("cmd.") {
                Some(id) => self.run_command(id),
                None => self.unavailable(action),
            },
        }
    }

    /// A command by its id: one that acts at once, a tool put in hand, or the command's form.
    fn run_command(&mut self, id: &str) -> bool {
        // A dialog of its own, as Find opens it, not the generic form; what stops it opening is said in the status bar.
        if let Some(kind) = Kind::of_command(id) {
            self.open_discipline(kind);
            return true;
        }
        // A library's command (Phasing, Location, Materials…) opens its manager, as Find's first row does; the generic form
        // stays Find's second row.
        if let Some(info) = library::ALL.iter().find(|i| i.command == id) {
            self.open_library(info.source);
            return true;
        }
        match id {
            "undo" => {
                self.undo();
                true
            }
            "redo" => {
                self.redo();
                true
            }
            "delete" => {
                self.delete_selection();
                true
            }
            // The 3D view's section box on or off, as the top bar's button does.
            "section_box" => {
                self.orbit_toggle_box();
                true
            }
            // The group commands take the selection, as the menu's items do, and not a form of ids.
            "create_group" => {
                self.create_group();
                true
            }
            "ungroup" => {
                self.ungroup();
                true
            }
            "edit_group" => {
                self.edit_group();
                true
            }
            "finish_group" => {
                self.finish_group();
                true
            }
            "cancel_group" => {
                self.cancel_group();
                true
            }
            "add_to_group" => {
                self.add_to_group();
                true
            }
            "remove_from_group" => {
                self.remove_from_group();
                true
            }
            "exclude_member" => {
                self.exclude_selected();
                true
            }
            "restore_excluded" => {
                self.restore_excluded();
                true
            }
            _ => {
                if let Some(tool) = tools::id_of(id) {
                    return self.pick_tool(tool);
                }
                if self.open_command(id) {
                    return true;
                }
                let label = engine::find(id).map_or(id, |c| c.label);
                self.unavailable(label)
            }
        }
    }

    /// One of the window's own actions (`keys::ACTIONS`), by its English label.
    fn run_desktop(&mut self, label: &str) -> bool {
        match label {
            "3D View" => {
                self.open_named("3d");
                true
            }
            "Modify" => {
                // Back to selecting: the tool, the points it had and Zoom In Region are put down.
                (self.region, self.tool, self.landing) = (false, None, None);
                self.snapper.once = None;
                self.picked.clear();
                self.cut.base = None;
                true
            }
            "Zoom to Fit" => {
                self.zoom_fit();
                true
            }
            "Wireframe" => self.orbit_visual_style(openarchistudio_core::graphics::VisualStyle::Wireframe),
            "Hidden Line" => self.orbit_visual_style(openarchistudio_core::graphics::VisualStyle::HiddenLine),
            "Shaded" => self.orbit_visual_style(openarchistudio_core::graphics::VisualStyle::Shaded),
            "Hide Element" => self.view_hide_selection(false),
            "Hide Category" => self.view_hide_selection(true),
            "Fly Mode" => self.orbit_fly_toggle(),
            "Temporary Hide Element" => self.tempview_hide(false),
            "Temporary Hide Category" => self.tempview_hide(true),
            "Temporary Isolate Element" => self.tempview_isolate(false),
            "Temporary Isolate Category" => self.tempview_isolate(true),
            "Reset Temporary Hide/Isolate" => self.tempview_reset(),
            "Reveal Hidden Elements" => self.tempview_reveal(),
            "Create Similar" => self.create_similar(),
            "Select All Instances" => self.select_instances(),
            "Keyboard Shortcuts" => {
                self.open_report(t(label).to_string(), &keys::listing(), Format::Text);
                true
            }
            "Alignment Guides" => {
                self.snapper.snaps.alignment_guides = !self.snapper.snaps.alignment_guides;
                self.reland();
                true
            }
            "Turn Snap Override Off" => {
                self.snapper.once = None;
                self.reland();
                true
            }
            "Convert to Sketch" => self.on_selected_stair("stair_sketch", label),
            "Separate Storeys" => self.on_selected_stair("stair_storeys", label),
            // The snap overrides: for the next point.
            _ => match Once::of_label(label) {
                Some(once) => {
                    self.snapper.once = Some(once);
                    self.reland();
                    true
                }
                None => self.unavailable(label),
            },
        }
    }

    /// Picks the tool: one in hand already stays there, as with Find (a button's press may put it down).
    fn pick_tool(&mut self, tool: &'static str) -> bool {
        if self.tool != Some(tool) {
            self.set_tool(tool);
        }
        true
    }

    /// Convert to Sketch and Separate Storeys: a command of the core on the stair selected, which says what is wrong with anything else.
    fn on_selected_stair(&mut self, command: &str, what: &str) -> bool {
        let Some(&id) = self.selection.first() else {
            self.message = Some(tf("{}: select a stair", &[t(what)]));
            return false;
        };
        self.run(command, &json!({"id": id}))
    }

    /// Create Similar: the tool that makes what is selected, when the palette has one for its category.
    fn create_similar(&mut self) -> bool {
        let category = match self.selection.as_slice() {
            [id] => self.session.model.elements.get(*id).map(|e| e.category()),
            _ => None,
        };
        match category.and_then(tools::id_of) {
            Some(tool) => self.pick_tool(tool),
            None => {
                self.message = Some(t("Create Similar: select one element that has a tool").to_string());
                false
            }
        }
    }

    /// Select All Instances: the elements of the selected one's category and type.
    fn select_instances(&mut self) -> bool {
        let model = std::sync::Arc::clone(&self.session.model);
        let [id] = self.selection.as_slice() else {
            self.message = Some(t("Select All Instances: select one element").to_string());
            return false;
        };
        let Some(like) = model.elements.get(*id) else { return false };
        let category = like.category();
        let kind = |id| openarchistudio_core::element_json(&model, id).get("type").and_then(|v| v.as_str()).map(str::to_string);
        let wanted = kind(*id);
        let ids: Vec<_> =
            model.elements.iter().filter(|(_, e)| e.category() == category).map(|(i, _)| *i).filter(|i| kind(*i) == wanted).collect();
        self.select(ids);
        true
    }

    /// This window cannot do `what` yet: the status bar says so.
    fn unavailable(&mut self, what: &str) -> bool {
        self.message = Some(tf("{}: not in this window yet", &[t(what)]));
        false
    }
}

#[cfg(test)]
mod tests;
