//! Drawing Manager. A request names *placements*, even when several use one
//! view or PDF page. Only the normal command path may commit the worker's result.
use crate::lang::t;
use crate::view_worker::Latest;
use crate::{BimApp, Sheet, Status};
use egui::{Context, Ui};
use openarchistudio_core::engine::{PreparedDrawings, Session};
use openarchistudio_core::ids::Guid;
use openarchistudio_core::model::{Element, Id, Model};
use openarchistudio_i18n::msg;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Weak};

mod panel;
mod updates;
use panel::{Panel, Row};
pub(crate) use updates::{Readout, UpdateDraft};

const STORE: &str = msg!("Store Drawing in Project file");
const CHECK: &str = msg!("Check Status");
const UPDATE: &str = msg!("Update Drawings");
const TITLE: &str = msg!("Drawing Manager");
const STALE: &str = msg!("The project changed. Check the drawings and try again.");

#[derive(Default)]
pub(crate) struct Manager {
    pub(crate) visible: bool,
    focused: bool,
    panel: Panel,
    listed: Option<Source>,
    pending: Option<Pending>,
    error: Option<String>,
}

/// Do not pin an undo snapshot after work finishes. A Save As can change the
/// meaning of a relative path even if the model itself is still the same.
struct Source {
    model: Weak<Model>,
    path: Option<PathBuf>,
    group: Option<Guid>,
}

impl Source {
    fn new(app: &BimApp) -> Self {
        Self { model: Arc::downgrade(&app.session.model), path: app.session.path.clone(), group: app.session.editing_group() }
    }

    fn current(&self, app: &BimApp) -> bool {
        app.drawings_available()
            && self.model.ptr_eq(&Arc::downgrade(&app.session.model))
            && self.path == app.session.path
            && self.group == app.session.editing_group()
    }
}

type Job = (Arc<Model>, Option<PathBuf>, Value);
enum Output {
    List(Vec<Row>),
    Ready(Box<PreparedDrawings>),
}
struct Pending {
    source: Source,
    args: Value,
    worker: Option<Latest<Job, Result<Output, String>>>,
    cancelled: bool,
}

impl Pending {
    fn progress(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(t(if self.args["action"] == "list" { msg!("Checking drawings…") } else { msg!("Updating drawings…") }));
            self.cancelled |= ui.button(t("Cancel")).clicked();
        });
    }

    fn poll(&mut self, ctx: &Context, app: &BimApp) -> Option<Result<Output, String>> {
        let worker = self.worker.get_or_insert_with(|| {
            let wake = ctx.clone();
            let worker = Latest::new(
                |(model, path, args): Job, cancel| {
                    if cancel.cancelled() {
                        return None;
                    }
                    let result = if args["action"] == "list" {
                        Session::list_drawings(model, &args, path).and_then(|mut response| {
                            serde_json::from_value(response["drawings"].take()).map(Output::List).map_err(|e| e.to_string())
                        })
                    } else {
                        Session::prepare_drawings(model, &args, path).map(|p| Output::Ready(Box::new(p)))
                    };
                    (!cancel.cancelled()).then_some(result)
                },
                move || wake.request_repaint(),
            );
            worker.request((app.session.model.clone(), self.source.path.clone(), self.args.clone()));
            worker
        });
        if let Err(e) = worker.start() {
            return Some(Err(e));
        }
        if let Some(e) = worker.take_error() {
            return Some(Err(e));
        }
        worker.take()
    }
}

impl Manager {
    pub(crate) fn busy(&self) -> bool {
        self.pending.is_some()
    }
}

#[derive(Clone, Copy)]
struct Settings {
    manual: bool,
    stored: bool,
    linked: bool,
}
fn settings(m: &Model, id: Id) -> Option<Settings> {
    match m.elements.get(id)? {
        Element::Viewport(v) => Some(Settings { manual: v.manual_update, stored: !v.external_only, linked: true }),
        Element::Image(v) => Some(Settings { manual: v.manual_update, stored: !v.external_only, linked: v.path.is_some() }),
        _ => None,
    }
}

/// Quick controls in Properties. For mixed states, choosing a
/// mode or clicking the indeterminate box sets that value on every placement.
fn options(ui: &mut Ui, states: &[Settings], ids: &[Id]) -> Option<Value> {
    let first = states.first()?;
    let linked = states.iter().all(|s| s.linked);
    let mut action = None;
    for (manual, label) in [(false, msg!("Automatic")), (true, msg!("Manual"))] {
        let selected = states.iter().all(|s| s.manual == manual);
        if ui.add_enabled(linked, egui::Button::selectable(selected, t(label))).clicked() && !selected {
            action = Some(json!({"action":if manual {"manual"} else {"auto"}, "ids":ids}));
        }
    }
    let mixed = states.iter().any(|s| s.stored != first.stored);
    let mut store = !mixed && first.stored;
    let can_change = !store || (linked && states.iter().all(|s| !s.manual));
    let check = egui::Checkbox::new(&mut store, t(STORE)).indeterminate(mixed);
    if ui.add_enabled(can_change, check).changed() {
        action = Some(json!({"action":"store", "ids":ids, "stored":store}));
    }
    action
}

impl BimApp {
    /// The Info Box uses the same placement requests as Properties. An
    /// unlinked picture still needs its pixels, and a frozen drawing must
    /// keep the approved snapshot even if the source changes.
    pub(crate) fn drawing_info_bar(&mut self, ui: &mut Ui, held: bool) {
        if self.selection.is_empty() || self.object_doc() {
            return;
        }
        let Some(states) = self.selection.iter().map(|&id| settings(&self.session.model, id)).collect::<Option<Vec<_>>>() else {
            return;
        };
        ui.separator();
        let enabled = !held && self.drawing_settings_enabled() && self.select_title_block.is_none();
        ui.add_enabled_ui(enabled, |ui| {
            ui.spacing_mut().interact_size.y = 25.;
            ui.spacing_mut().item_spacing.x = 5.;
            if let Some(args) = options(ui, &states, &self.selection) {
                self.request_drawings(args);
            }
            ui.separator();
            if ui
                .add_enabled_ui(self.can_update_drawings(&self.selection), |ui| crate::icon_button(ui, crate::icons::Icon::Reload, UPDATE))
                .inner
                .clicked()
            {
                self.update_selected_drawings();
            }
            if crate::icon_button(ui, crate::icons::Icon::Schedule, TITLE).clicked() {
                self.open_drawing_manager();
                self.drawing_manager.panel.select(&self.session.model, &self.selection);
            }
        });
    }

    pub(crate) fn drawings_available(&self) -> bool {
        !self.guest() && !self.object_doc() && self.session.can_prepare_drawings()
    }

    pub(crate) fn open_drawing_manager(&mut self) {
        if !self.drawings_available() {
            return;
        }
        let d = &mut self.drawing_manager;
        if !d.visible {
            d.panel.select(&self.session.model, &self.selection);
            d.listed = None;
            d.focused = false;
            d.visible = true;
        }
    }

    pub(crate) fn drawing_manager_menu(&mut self, ui: &mut Ui) {
        if ui.add_enabled(self.drawings_available(), egui::Button::new(t(TITLE))).clicked() {
            self.open_drawing_manager();
            ui.close();
        }
    }

    pub(crate) fn drawing_properties(&mut self, ui: &mut Ui, ids: &[Id]) {
        if ids.is_empty() || self.object_doc() {
            return;
        }
        let Some(states) = ids.iter().map(|&id| settings(&self.session.model, id)).collect::<Option<Vec<_>>>() else { return };
        ui.separator();
        ui.label(t(msg!("Update Type")));
        ui.add_enabled_ui(self.drawings_available() && !self.drawing_manager.busy(), |ui| {
            ui.horizontal_wrapped(|ui| {
                if let Some(args) = options(ui, &states, ids) {
                    self.request_drawings(args);
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(states.iter().all(|s| s.linked), egui::Button::new(t(UPDATE))).clicked() {
                    self.update_drawings(ids);
                }
                if ui.button(t(TITLE)).clicked() {
                    self.open_drawing_manager();
                    self.drawing_manager.panel.select(&self.session.model, ids);
                }
            });
        });
    }

    pub(crate) fn can_update_drawings(&self, ids: &[Id]) -> bool {
        self.drawings_available()
            && self.session.read_only.is_none()
            && !self.drawing_manager.busy()
            && !ids.is_empty()
            && ids.iter().all(|&id| settings(&self.session.model, id).is_some_and(|s| s.linked))
    }

    pub(crate) fn update_drawings(&mut self, ids: &[Id]) {
        if self.can_update_drawings(ids) {
            self.request_drawings(json!({"action":"update", "ids":ids}));
        }
    }

    pub(crate) fn update_selected_drawings(&mut self) -> bool {
        if !self.can_update_drawings(&self.selection) {
            return false;
        }
        self.update_drawings(&self.selection.clone());
        true
    }

    pub(crate) fn open_drawing_selection(&mut self, ids: &[Id]) {
        self.open_drawing_manager();
        self.drawing_manager.panel.select(&self.session.model, ids);
    }

    /// Delete in the palette must never reach an unrelated model selection,
    /// even while a refresh has temporarily disabled the list.
    pub(crate) fn drawing_manager_keys(&mut self, ctx: &Context) -> bool {
        let d = &self.drawing_manager;
        if !d.visible || !d.focused || ctx.egui_wants_keyboard_input() {
            return false;
        }
        let select = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A));
        let delete = ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::Delete) || i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace)
        });
        if !select && !delete {
            return false;
        }
        if !d.busy() && d.listed.as_ref().is_some_and(|s| s.current(self)) {
            self.drawing_manager.panel.selection_command(select);
        }
        true
    }

    pub(crate) fn on_layout_drawings(&self, sheets: &[Id]) -> Vec<Id> {
        let m = &self.session.model;
        sheets
            .iter()
            .flat_map(|&sheet| {
                let guid = m.guid(sheet);
                m.on_sheet(sheet).into_iter().filter(move |&id| match m.elements.get(id) {
                    Some(Element::Viewport(v)) => v.sheet == guid,
                    Some(Element::Image(v)) => v.level == guid && v.path.is_some(),
                    _ => false,
                })
            })
            .collect()
    }

    pub(crate) fn request_drawings(&mut self, args: Value) {
        if self.drawing_manager.busy() || !self.drawings_available() {
            return;
        }
        if args["action"] != "list"
            && let Some(message) = self.session.read_only
        {
            self.drawing_error(message.to_owned());
            return;
        }
        self.drawing_manager.error = None;
        self.drawing_manager.pending = Some(Pending { source: Source::new(self), args, worker: None, cancelled: false });
    }

    fn drawing_error(&mut self, message: String) {
        self.drawing_manager.error = Some(message.clone());
        self.status = Status { text: message, error: true };
    }

    fn poll_drawings(&mut self, ctx: &Context) {
        let Some(mut pending) = self.drawing_manager.pending.take() else { return };
        if pending.cancelled {
            if pending.args["action"] == "list" && !self.drawing_manager.listed.as_ref().is_some_and(|s| s.current(self)) {
                self.drawing_manager.visible = false;
            }
            return;
        }
        if pending.args["action"] != "list"
            && let Some(message) = self.session.read_only
        {
            self.drawing_error(message.to_owned());
            return;
        }
        if !pending.source.current(self) {
            if pending.args["action"] != "list" {
                self.drawing_error(t(STALE).into());
                return;
            }
            if !self.drawing_manager.visible {
                return;
            }
            // Supersede an obsolete status check on the same worker. Repeated
            // edits must not start concurrent reads of a whole set of PDFs.
            pending.args = json!({"action":"list"});
            pending.source = Source::new(self);
            self.drawing_manager.panel.clear_rows();
            if let Some(worker) = &pending.worker {
                worker.request((self.session.model.clone(), pending.source.path.clone(), pending.args.clone()));
            }
        }
        let Some(result) = pending.poll(ctx, self) else {
            // The common worker queue may be full. Retry without blocking input.
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            self.drawing_manager.pending = Some(pending);
            return;
        };
        match result {
            Ok(Output::List(rows)) => {
                let d = &mut self.drawing_manager;
                d.panel.accept(&self.session.model, rows, pending.args.get("ids").is_some());
                d.listed = Some(pending.source);
            }
            Ok(Output::Ready(ready)) => {
                self.session.give_drawings(*ready);
                if let Some(result) = self.run("drawing_update", pending.args) {
                    self.say_missing_fonts(&result);
                    if pending.source.current(self) {
                        // A file can have changed without changing the saved settings.
                        let orbit = self.paper.orbit_of;
                        self.paper = Default::default();
                        self.paper.orbit_of = orbit;
                    }
                    self.drawing_manager.listed = None;
                    ctx.request_repaint();
                } else if self.status.error {
                    self.drawing_manager.error = Some(self.status.text.clone());
                }
            }
            Err(e) => {
                if pending.args["action"] == "list" {
                    // Retry on Check Status, reopening or a new snapshot, not every frame.
                    self.drawing_manager.listed = Some(pending.source);
                }
                self.drawing_error(e);
            }
        }
    }

    fn relink_drawing(&mut self, ctx: &Context, id: Id) {
        let Some(Element::Image(_)) = self.session.model.elements.get(id) else { return };
        let source = Source::new(self);
        let extensions = &["png", "jpg", "jpeg", "webp", "pdf"];
        let dialog = rfd::AsyncFileDialog::new().add_filter(t("Files of this kind"), extensions);
        self.ask_file(ctx, dialog, false, move |app, path| {
            if !source.current(app) {
                app.drawing_error(t(STALE).into());
            } else {
                app.request_drawings(json!({"action":"update", "ids":[id], "path":path.to_string_lossy()}));
            }
        });
    }

    pub(crate) fn drawing_manager_window(&mut self, ctx: &Context) {
        if !self.drawings_available() {
            self.drawing_manager = Manager::default();
            return;
        }
        self.poll_drawings(ctx);
        if !self.drawing_manager.visible {
            if let Some(pending) = &mut self.drawing_manager.pending {
                egui::Area::new(egui::Id::new("drawing-progress"))
                    .order(egui::Order::Foreground)
                    .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0., -38.))
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| pending.progress(ui));
                    });
            }
            return;
        }
        let current = self.drawing_manager.listed.as_ref().is_some_and(|s| s.current(self));
        if !current && !self.drawing_manager.busy() {
            self.drawing_manager.panel.clear_rows();
            self.request_drawings(json!({"action":"list"}));
        }
        let active = match self.sheet {
            Sheet::Paper(id) => Some(id),
            _ => self.annotation_view(),
        };
        let access = if self.session.read_only.is_some() {
            panel::Access::Read
        } else if self.session.editing_group().is_some() {
            panel::Access::Group
        } else {
            panel::Access::Write
        };
        let next = self.drawing_manager.show(ctx, &self.session.model, active, current, access);
        if !self.drawing_manager.visible {
            let d = &mut self.drawing_manager;
            d.panel.clear_rows();
            d.listed = None;
            if d.pending.as_ref().is_some_and(|p| p.args["action"] == "list") {
                d.pending = None;
            }
            return;
        }
        let Some(action) = next else { return };
        match action {
            panel::Action::Request(args) => self.request_drawings(args),
            panel::Action::Delete(ids) => self.delete_elements(ids),
            panel::Action::Relink(id) => self.relink_drawing(ctx, id),
            panel::Action::View(id) => {
                self.open_project_view(id);
            }
            panel::Action::Settings { sheet, id } => {
                self.edit_drawing_on(sheet, id);
            }
            panel::Action::Show { on, id } => {
                if self.open_project_view(on) && (self.session.model.sheet(on).is_none() || self.sheet == Sheet::Paper(on)) {
                    self.selection = vec![id];
                }
            }
        }
        ctx.request_repaint();
    }
}
