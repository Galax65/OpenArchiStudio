//! Only ask the worker for a status when requested. A settings dialog must not
//! read a path, decode a PDF or compute a model fingerprint on the UI thread.
use super::{BimApp, CHECK, Id, Output, Pending, STORE, Settings, Source, Value, json, msg, t};
use egui::{Context, Ui};

#[derive(Default)]
pub(crate) struct Readout {
    opened: Option<Source>,
    pending: Option<Pending>,
    checked: Option<(Source, Id, &'static str)>,
}

impl Readout {
    pub(crate) fn for_placement(app: &BimApp) -> Self {
        Self { opened: app.drawings_available().then(|| Source::new(app)), ..Self::default() }
    }

    pub(crate) fn current(&self, app: &BimApp) -> bool {
        self.opened.as_ref().is_none_or(|source| source.current(app))
    }

    fn status(&mut self, ctx: &Context, app: &BimApp, id: Id) -> &'static str {
        if let Some(mut pending) = self.pending.take()
            && pending.source.current(app)
            && pending.args["ids"][0] == id
        {
            let Some(result) = pending.poll(ctx, app) else {
                self.pending = Some(pending);
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return msg!("Checking drawings…");
            };
            let status = match result {
                Ok(Output::List(rows)) => rows.first().filter(|row| row.id == id).map(|row| row.status_label()),
                _ => None,
            };
            self.checked = Some((pending.source, id, status.unwrap_or(msg!("Error"))));
        }
        if let Some((source, checked, status)) = &self.checked
            && source.current(app)
            && *checked == id
        {
            return status;
        }
        let manager = &app.drawing_manager;
        if manager.listed.as_ref().is_some_and(|source| source.current(app))
            && let Some(status) = manager.panel.status(id)
        {
            return status;
        }
        msg!("Not checked yet")
    }

    fn show(&mut self, ui: &mut Ui, app: &BimApp, id: Id) {
        let status = self.status(ui.ctx(), app, id);
        ui.label(egui::RichText::new(t(msg!("Update status"))).size(12.));
        ui.horizontal(|ui| {
            let enabled = self.pending.is_none() && !app.drawing_manager.busy() && app.drawings_available();
            let check = ui.add_enabled_ui(enabled, |ui| crate::icon_button(ui, crate::icons::Icon::Search, CHECK));
            if check.inner.clicked() {
                self.pending =
                    Some(Pending { source: Source::new(app), args: json!({"action":"list","ids":[id]}), worker: None, cancelled: false });
                ui.ctx().request_repaint();
            }
            let status = if self.pending.is_some() { msg!("Checking drawings…") } else { status };
            let r = ui
                .add_sized([ui.available_width().max(30.), 22.], egui::Label::new(t(status)).halign(egui::Align::Min).truncate())
                .on_hover_text(t(status))
                .rect;
            ui.painter().hline(r.x_range(), r.bottom(), egui::Stroke::new(1., crate::pal().border));
        });
    }
}

/// For a mixed field, None means keep each placement's own value. The
/// checkbox displays the mandatory copy without losing the previous auto
/// preference if the user switches back before accepting the dialog.
#[derive(Clone, Copy)]
pub(crate) struct UpdateDraft {
    pub(crate) manual: Option<bool>,
    pub(crate) stored: Option<bool>,
}

impl UpdateDraft {
    pub(crate) fn fields(&mut self, ui: &mut Ui, editable: bool, readout: Option<(&mut Readout, &BimApp, Id)>) {
        ui.horizontal_top(|ui| {
            crate::select_title_block::caption(ui, 144., t(msg!("Update Type")));
            ui.vertical(|ui| {
                ui.set_width(126.);
                ui.add_enabled_ui(editable, |ui| {
                    ui.radio_value(&mut self.manual, Some(false), t(msg!("Automatic")));
                    ui.radio_value(&mut self.manual, Some(true), t(msg!("Manual")));
                });
            });
            if let Some((status, app, id)) = readout {
                ui.vertical(|ui| status.show(ui, app, id));
            }
        });
        let mandatory = self.manual == Some(true);
        let mut stored = mandatory || self.stored == Some(true);
        let can_change = self.manual == Some(false) || !stored;
        let check = egui::Checkbox::new(&mut stored, t(STORE)).indeterminate(!mandatory && self.stored.is_none());
        if ui.add_enabled(editable && can_change, check).changed() {
            self.stored = Some(stored);
        }
    }

    fn changes(self, rows: &[(Id, Settings)]) -> Vec<Value> {
        rows.iter()
            .filter_map(|&(id, old)| {
                let manual = self.manual.unwrap_or(old.manual);
                let stored = manual || self.stored.unwrap_or(old.stored);
                if manual == old.manual && stored == old.stored {
                    return None;
                }
                Some(json!({"id":id, "mode":if manual {"manual"} else {"auto"}, "stored":stored}))
            })
            .collect()
    }
}

pub(super) struct Batch {
    rows: Vec<(Id, Settings)>,
    initial: UpdateDraft,
    draft: UpdateDraft,
}

impl Batch {
    pub(super) fn new(rows: Vec<(Id, Settings)>) -> Option<Self> {
        let first = rows.first()?.1;
        let initial = UpdateDraft {
            manual: rows.iter().all(|(_, v)| v.manual == first.manual).then_some(first.manual),
            stored: rows.iter().all(|(_, v)| v.stored == first.stored).then_some(first.stored),
        };
        Some(Self { rows, initial, draft: initial })
    }

    pub(super) fn show(&mut self, ctx: &Context) -> (bool, Option<Value>) {
        let mut ok = false;
        let mut cancel = false;
        let window =
            crate::popup::Modal::new(egui::Id::new("drawing-update-settings"), t(msg!("Drawing Settings"))).width(480.).show(ctx, |ui| {
                crate::popup::body(ui, |ui| {
                    ui.label(format!("{}  {}", t(msg!("Selected")), self.rows.len()));
                    crate::objects::section(ui, msg!("Identification"), true, |ui| {
                        self.draft.fields(ui, true, None);
                        if self.initial.manual.is_none() || self.initial.stored.is_none() {
                            ui.weak(t(msg!("Mixed values are kept unless you change them.")));
                        }
                    });
                });
                crate::popup::footer(ui, |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ok = ui.add_sized([90., 24.], egui::Button::new(t("OK"))).clicked();
                        cancel = ui.add_sized([90., 24.], egui::Button::new(t("Cancel"))).clicked();
                        if ui.button(t(msg!("Reset"))).clicked() {
                            self.draft = self.initial;
                        }
                    });
                });
            });
        if cancel || window.should_close() {
            return (true, None);
        }
        if !ok {
            return (false, None);
        }
        let settings = self.draft.changes(&self.rows);
        (true, (!settings.is_empty()).then(|| json!({"action":"settings","settings":settings,"changes":[]})))
    }
}
