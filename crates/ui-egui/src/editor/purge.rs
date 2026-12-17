//! Manage > Purge Unused in an object document (FE-19): what nothing in the object uses (`ObjectDefinition::unused`), its parameters and
//! the objects nested in it, offered unticked; OK takes the ticked ones out of the draft, one step of the object's history.

use egui::{Align, Context, Id as UiId, Layout, RichText};

use super::ObjectEditor;
use crate::lang::t;
use crate::popup::Modal;
use crate::style::pal;
use openarchistudio_core::object::purge::Unused;

/// Purge Unused, open: each parameter and nested object offered, and whether it is ticked.
#[derive(Clone, Debug, Default)]
pub(crate) struct Purging {
    parameters: Vec<(String, bool)>,
    nested: Vec<(String, bool)>,
}

impl Purging {
    fn of(u: Unused) -> Purging {
        Purging {
            parameters: u.parameters.into_iter().map(|n| (n, false)).collect(),
            nested: u.nested.into_iter().map(|n| (n, false)).collect(),
        }
    }
}

impl ObjectEditor {
    /// Purge Unused opened on the draft: `held` says which parameters a placed component of the project's holds a value of,
    /// `has_material` which materials the project has.
    pub(crate) fn open_purge(&mut self, held: &dyn Fn(&str) -> bool, has_material: &dyn Fn(&str) -> bool) {
        if let Ok(f) = self.object_definition() {
            self.purging = Some(Purging::of(f.unused(held, has_material)));
        }
    }

    /// Whether Purge Unused is open.
    pub(crate) fn purging(&self) -> bool {
        self.purging.is_some()
    }

    /// Purge Unused, while it is open: OK takes what is ticked out of the draft.
    pub(crate) fn purge_dialog(&mut self, ctx: &Context) {
        let Some(mut d) = self.purging.take() else { return };
        let (mut ok, mut cancel) = (false, false);
        let r = Modal::new(UiId::new("object-purge"), t("Purge Unused")).width(380.0).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                if d.parameters.is_empty() && d.nested.is_empty() {
                    ui.label(t("This object uses all its parameters and details."));
                    return;
                }
                ui.label(t("Select unused parameters and details to remove."));
                ui.add_space(6.0);
                for (title, list) in [(t("Parameters"), &mut d.parameters), (t("Details"), &mut d.nested)] {
                    if list.is_empty() {
                        continue;
                    }
                    ui.label(RichText::new(title).strong());
                    for (name, ticked) in list.iter_mut() {
                        ui.horizontal(|ui| {
                            ui.add_space(12.0);
                            ui.checkbox(ticked, name.as_str());
                        });
                    }
                    ui.add_space(4.0);
                }
                ui.label(RichText::new(t("Removed from the draft. Update the project to apply the change.")).small().color(pal().muted));
            });
            crate::popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    cancel = ui.button(t("Cancel")).clicked();
                    ok = ui.button(t("OK")).clicked();
                });
            });
        });
        if ok {
            let picked = |l: &[(String, bool)]| l.iter().filter(|(_, on)| *on).map(|(n, _)| n.clone()).collect::<Vec<_>>();
            self.purge_draft(&picked(&d.parameters), &picked(&d.nested));
        } else if !(cancel || r.should_close()) {
            self.purging = Some(d);
        }
    }

    /// Parameters `parameters` and nested objects `nested` taken out of the draft, a parameter's values in each type with it.
    fn purge_draft(&mut self, parameters: &[String], nested: &[String]) {
        self.params.retain(|p| !parameters.contains(&p.name));
        for (_, values) in self.types.iter_mut() {
            values.retain(|k, _| !parameters.contains(k));
        }
        self.nested.retain(|n| !nested.contains(&n.name));
    }

    /// Whether the draft has parameter `name`.
    #[cfg(test)]
    pub(crate) fn has_parameter(&self, name: &str) -> bool {
        self.params.iter().any(|p| p.name == name)
    }
}
