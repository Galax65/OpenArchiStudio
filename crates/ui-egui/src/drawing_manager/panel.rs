//! The list is local to the palette. Selection survives refresh and Undo by
//! GUID, not by the displayed row number or a possibly reused element ID.
use super::updates::Batch;
use super::{CHECK, Id, Manager, Model, Settings, TITLE, UPDATE, Value, json, msg, t};
use crate::icons::Icon;
use crate::objects::controls;
use crate::pal;
use egui::{Button, Context, RichText, ScrollArea, Sense, Ui, vec2};
use openarchistudio_core::ids::Guid;
use openarchistudio_core::model::Element;
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Deserialize)]
pub(super) struct Row {
    pub(super) id: Id,
    sheet: Option<Id>,
    view: Option<Id>,
    name: String,
    status: String,
    mode: String,
    stored: bool,
    kind: String,
    path: String,
}

pub(super) enum Action {
    Request(Value),
    Delete(Vec<Id>),
    View(Id),
    Show { on: Id, id: Id },
    Settings { sheet: Id, id: Id },
    Relink(Id),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    Read,
    Group,
    Write,
}

const ID: usize = 1;
const NAME: usize = 2;
const STATUS: usize = 3;
const ROW_HEIGHT: f32 = 22.;
const LAYOUT: usize = 5;
const COLUMNS: [&str; 10] = [
    msg!("Type"),
    msg!("ID"),
    msg!("Name"),
    msg!("Status"),
    msg!("Cropped"),
    msg!("Placed on"),
    msg!("Source View"),
    msg!("Source path"),
    msg!("Update Type"),
    super::STORE,
];
const WIDTHS: [f32; COLUMNS.len()] = [126., 75., 194., 130., 83., 191., 166., 190., 148., 268.];
const VISIBLE: [bool; COLUMNS.len()] = [true, true, true, true, true, true, true, true, false, false];

impl Row {
    pub(super) fn status_label(&self) -> &'static str {
        match self.status.as_str() {
            "current" if self.kind == "image" && self.path.is_empty() => msg!("Embedded"),
            "current" => msg!("Up to date"),
            "modified" => msg!("Modified"),
            "unloaded" => msg!("Not Loaded"),
            "damaged" => msg!("Error"),
            "embedded" => msg!("Embedded"),
            "missing" => msg!("Missing"),
            _ => msg!("Unknown"),
        }
    }
}

fn view_type(source: Option<&Element>) -> &'static str {
    match source {
        Some(Element::PlanView(plan)) if plan.ceiling => msg!("Ceiling Plan"),
        Some(Element::Level(_) | Element::PlanView(_)) => msg!("Floor Plan"),
        Some(Element::Elevation(_)) => msg!("Elevation"),
        Some(Element::Section(_)) => msg!("Section"),
        Some(Element::View3D(view)) if view.document.is_some() => msg!("3D Document"),
        Some(Element::View3D(_)) => msg!("3D View"),
        Some(Element::Schedule(_)) => msg!("Schedule"),
        Some(Element::PanelSchedule(_)) => msg!("Panel Schedule"),
        Some(Element::DetailView(_) | Element::RebarDetail(_)) => msg!("Detail"),
        _ => msg!("Drawing"),
    }
}

struct Line {
    row: Row,
    guid: Guid,
    host: Option<Id>,
    source: Option<Id>,
    settings: Settings,
    icon: Icon,
    cells: [String; COLUMNS.len()],
}

impl Line {
    fn new(model: &Model, row: Row) -> Option<Self> {
        let yes = |flag: bool| t(if flag { "Yes" } else { "No" }).to_owned();
        let mut name = row.name.clone();
        let (kind, number, crop, host, source, view) = match model.elements.get(row.id)? {
            Element::Viewport(v) => (
                view_type(model.elements.get(v.view)),
                v.detail_number.map(|n| n.to_string()),
                v.crop.is_some() || !v.polygon.is_empty(),
                row.sheet,
                row.view.filter(|id| model.elements.get(*id).is_some()),
                model.view_name(v.view).unwrap_or_default().to_owned(),
            ),
            Element::Image(v) => {
                // Both separators occur in projects moved between platforms.
                // Extract metadata from the model. Never open a path here.
                if let Some(file) = row.path.rsplit(['/', '\\']).next().filter(|s| !s.is_empty()) {
                    name = file.to_owned();
                } else if let Some(image) = v.source_picture(model) {
                    name = image.name().to_owned();
                }
                let view = match v.page {
                    Some(page) => format!("{name} · {} {page}", t(msg!("Page"))),
                    None => name.clone(),
                };
                (
                    if v.page.is_some() { "PDF" } else { msg!("Image") },
                    None,
                    v.crop.is_some(),
                    row.sheet.filter(|id| model.sheet(*id).is_some()).or_else(|| model.elements.id(v.view.unwrap_or(v.level))),
                    None,
                    view,
                )
            }
            _ => return None,
        };
        let place = host
            .and_then(|id| model.sheet(id).map(|s| format!("{} · {}", s.number, s.name)).or_else(|| model.view_name(id).map(str::to_owned)))
            .unwrap_or_default();
        let settings =
            Settings { manual: row.mode == "manual", stored: row.stored, linked: row.kind == "viewport" || !row.path.is_empty() };
        let path = if row.kind == "viewport" {
            t(msg!("Internal")).to_owned()
        } else if row.path.is_empty() {
            t(msg!("Embedded")).to_owned()
        } else {
            row.path.clone()
        };
        let cells = [
            t(kind).to_owned(),
            number.unwrap_or_else(|| row.id.to_string()),
            name,
            t(row.status_label()).to_owned(),
            yes(crop),
            place,
            view,
            path,
            t(if settings.manual { msg!("Manual") } else { msg!("Automatic") }).to_owned(),
            yes(row.stored),
        ];
        let icon = match source.and_then(|id| model.elements.get(id)) {
            Some(Element::Level(_) | Element::PlanView(_)) => Icon::Plan,
            Some(Element::View3D(_)) => Icon::View3D,
            Some(Element::Section(_)) => Icon::Section,
            Some(Element::Elevation(_)) => Icon::Elevation,
            Some(Element::Schedule(_) | Element::PanelSchedule(_)) => Icon::Schedule,
            _ if row.kind == "image" => Icon::Image,
            _ => Icon::PlaceView,
        };
        Some(Self { guid: model.guid(row.id), row, host, source, settings, icon, cells })
    }

    // A row is a single target, including the space between its columns.
    // The full unabridged strings stay available on hover and to screen readers.
    fn show_row(&self, ui: &mut Ui, panel: &Panel, selected: bool, active: bool) -> egui::Response {
        let width = panel.visible_width().max(ui.available_width());
        let (r, response) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), selected, self.cells[NAME].as_str()));
        let bg = if selected {
            controls::selected(ui)
        } else if response.hovered() {
            pal().hover_fill
        } else {
            pal().surface
        };
        let p = ui.painter();
        p.rect_filled(r, 0., bg);
        let mut left = r.left();
        let mut hovered = None;
        for (i, text) in self.cells.iter().enumerate().filter(|(i, _)| panel.show[*i]) {
            let rect = egui::Rect::from_min_size(egui::pos2(left, r.top()), vec2(panel.widths[i], ROW_HEIGHT));
            left = rect.right();
            if !ui.is_rect_visible(rect) {
                continue;
            }
            if response.hover_pos().is_some_and(|at| rect.contains(at)) {
                hovered = Some(text);
            }
            let mut start = rect.left() + 6.;
            if i == 0 {
                controls::picture(ui, self.icon, rect.left_center() + vec2(13., 0.), 16., pal().icon);
                start += 18.;
            }
            if i == STATUS {
                let ink = match self.row.status.as_str() {
                    "missing" | "damaged" => pal().error,
                    "modified" => ui.visuals().warn_fg_color,
                    "current" | "embedded" => {
                        if ui.visuals().dark_mode {
                            egui::Color32::from_rgb(99, 203, 153)
                        } else {
                            egui::Color32::from_rgb(30, 124, 80)
                        }
                    }
                    _ => pal().muted,
                };
                p.circle_filled(rect.left_center() + vec2(10., 0.), 3.5, ink);
                start += 14.;
            }
            let mut label = RichText::new(text).size(12.5);
            if active && i == NAME {
                label = label.strong();
            }
            let label = egui::WidgetText::from(label);
            let line =
                label.into_galley(ui, Some(egui::TextWrapMode::Truncate), (rect.right() - start - 5.).max(1.), egui::TextStyle::Body);
            let x = if i == ID || i == 4 { rect.center().x - line.size().x / 2. } else { start };
            p.galley(egui::pos2(x, rect.center().y - line.size().y / 2.), line, pal().text);
            p.vline(rect.right(), rect.y_range(), egui::Stroke::new(1., pal().border.gamma_multiply(0.38)));
        }
        if response.has_focus() {
            p.rect_stroke(r, 0., crate::style::focus_ring(), egui::StrokeKind::Inside);
        }
        if let Some(text) = hovered { response.on_hover_text(text) } else { response }
    }

    fn show(&self) -> Option<Action> {
        Some(Action::Show { on: self.host?, id: self.row.id })
    }
}

pub(super) struct Panel {
    rows: Vec<Line>,
    selected: BTreeSet<Guid>,
    anchor: Option<Guid>,
    reveal: bool,
    primary: (usize, bool),
    secondary: Option<(usize, bool)>,
    widths: [f32; COLUMNS.len()],
    show: [bool; COLUMNS.len()],
    removing: Vec<Id>,
    batch: Option<Batch>,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            selected: BTreeSet::new(),
            anchor: None,
            reveal: false,
            primary: (LAYOUT, false),
            secondary: Some((ID, false)),
            widths: WIDTHS,
            show: VISIBLE,
            batch: None,
            removing: Vec::new(),
        }
    }
}

impl Panel {
    pub(super) fn status(&self, id: Id) -> Option<&'static str> {
        self.rows.iter().find(|line| line.row.id == id).map(|line| line.row.status_label())
    }

    pub(super) fn dialog_open(&self) -> bool {
        self.batch.is_some() || !self.removing.is_empty()
    }

    pub(super) fn selection_command(&mut self, select_all: bool) {
        if self.dialog_open() {
            return;
        }
        if select_all {
            self.selected = self.rows.iter().map(|r| r.guid).collect();
            self.anchor = None;
        } else {
            self.removing = self.rows.iter().filter(|r| self.selected.contains(&r.guid)).map(|r| r.row.id).collect();
        }
    }

    pub(super) fn select(&mut self, model: &Model, ids: &[Id]) {
        self.batch = None;
        self.removing.clear();
        self.selected = ids.iter().filter_map(|&id| model.elements.guid(id)).collect();
        self.reveal = true;
        self.anchor = None;
    }

    pub(super) fn clear_rows(&mut self) {
        self.rows.clear();
        self.batch = None;
        self.removing.clear();
    }

    pub(super) fn accept(&mut self, model: &Model, rows: Vec<Row>, partial: bool) {
        if partial {
            let replaced: BTreeSet<_> = rows.iter().map(|r| r.id).collect();
            self.rows.retain(|line| !replaced.contains(&line.row.id));
        } else {
            self.clear_rows();
        }
        self.rows.extend(rows.into_iter().filter_map(|r| Line::new(model, r)));
        let present: BTreeSet<_> = self.rows.iter().map(|r| r.guid).collect();
        self.selected.retain(|g| present.contains(g));
        self.sort();
    }

    fn sort(&mut self) {
        self.rows.sort_by(|a, b| {
            let compare = |(column, descending): (usize, bool)| {
                let (x, y) = (&a.cells[column], &b.cells[column]);
                let order = if matches!(column, ID | LAYOUT) {
                    let number = |s: &str| s.split_once(" · ").map_or(s, |(n, _)| n).parse::<u64>().ok();
                    number(x).cmp(&number(y)).then_with(|| x.cmp(y))
                } else {
                    x.cmp(y)
                };
                if descending { order.reverse() } else { order }
            };
            compare(self.primary).then_with(|| self.secondary.map_or(std::cmp::Ordering::Equal, compare)).then(a.row.id.cmp(&b.row.id))
        });
    }

    /// A preview can finish after the list worker without changing the model.
    /// Only acknowledge an actual cache hit for this revision and placement.
    /// Manual copies still need the source comparison performed by the worker.
    fn preview_ready(&mut self, model: &Model, sheet: Id) {
        let mut changed = false;
        for line in &mut self.rows {
            if line.host == Some(sheet)
                && !line.settings.manual
                && line.source.is_some()
                && matches!(line.row.status.as_str(), "unloaded" | "modified" | "damaged")
                && model.derived.drawings.get(model, line.row.id).is_some()
            {
                line.row.status = "current".into();
                line.cells[STATUS] = t(line.row.status_label()).to_owned();
                changed = true;
            }
        }
        if changed && (self.primary.0 == STATUS || self.secondary.is_some_and(|(column, _)| column == STATUS)) {
            self.sort();
        }
    }

    fn columns(&mut self, ui: &mut Ui) {
        for (j, label) in COLUMNS.iter().enumerate() {
            let enabled = self.show.iter().filter(|v| **v).count() > 1 || !self.show[j];
            ui.add_enabled(enabled, egui::Checkbox::new(&mut self.show[j], t(label)));
        }
        ui.separator();
        if ui.button(t(msg!("Reset"))).clicked() {
            self.show = VISIBLE;
            self.widths = WIDTHS;
            self.primary = (LAYOUT, false);
            self.secondary = Some((ID, false));
            self.sort();
            self.reveal = true;
            ui.close();
        }
    }

    fn visible_width(&self) -> f32 {
        self.widths.iter().zip(self.show).filter(|(_, show)| *show).map(|(width, _)| *width).sum()
    }

    fn headings(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (i, label) in COLUMNS.iter().enumerate() {
                if !self.show[i] {
                    continue;
                }
                let arrow = |desc| if desc { "▼" } else { "▲" };
                let order = if i == self.primary.0 {
                    arrow(self.primary.1)
                } else if let Some((_, desc)) = self.secondary.filter(|(j, _)| *j == i) {
                    if desc { "②▼" } else { "②▲" }
                } else {
                    ""
                };
                let text = format!("{} {order}", t(label));
                let bg = if self.primary.0 == i { controls::selected(ui) } else { pal().bar };
                let response = ui
                    .add_sized(
                        [self.widths[i] - 5., 25.],
                        Button::new(RichText::new(text).size(12.).color(pal().text))
                            .fill(bg)
                            .stroke(egui::Stroke::NONE)
                            .corner_radius(0.)
                            .truncate(),
                    )
                    .on_hover_text(t(msg!("Shift-click a second column to sort within groups.")));
                if response.clicked() {
                    if ui.input(|k| k.modifiers.shift) && self.primary.0 != i {
                        self.secondary = Some((i, self.secondary == Some((i, false))));
                    } else {
                        self.primary = (i, self.primary == (i, false));
                        if self.secondary.is_some_and(|(j, _)| j == i) {
                            self.secondary = None;
                        }
                    }
                    self.sort();
                }
                response.context_menu(|ui| self.columns(ui));
                let grip = ui.allocate_response(vec2(5., 25.), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                ui.painter().rect_filled(grip.rect, 0., bg);
                ui.painter().vline(grip.rect.right(), grip.rect.y_range(), egui::Stroke::new(1., pal().border));
                if grip.dragged() {
                    self.widths[i] = (self.widths[i] + grip.drag_delta().x).clamp(48., 800.);
                }
            }
        });
    }

    fn pick(&mut self, i: usize, modifiers: egui::Modifiers) {
        let guid = self.rows[i].guid;
        if !modifiers.command {
            self.selected.clear();
        }
        if modifiers.shift
            && let Some(start) = self.rows.iter().position(|r| Some(r.guid) == self.anchor)
        {
            self.selected.extend(self.rows[start.min(i)..=start.max(i)].iter().map(|r| r.guid));
        } else {
            if !self.selected.insert(guid) {
                self.selected.remove(&guid);
            }
            self.anchor = Some(guid);
        }
    }

    fn table(&mut self, ui: &mut Ui, model: &Model, sheet: Option<Id>, access: Access, action: &mut Option<Action>) {
        ScrollArea::horizontal().id_salt("drawing columns").show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0., 0.);
            ui.set_min_width(self.visible_width());
            self.headings(ui);
            let mut scroll = ScrollArea::vertical().id_salt("drawings").auto_shrink([false, false]);
            if std::mem::take(&mut self.reveal)
                && let Some(i) = self
                    .rows
                    .iter()
                    .position(|r| self.selected.contains(&r.guid))
                    .or_else(|| self.rows.iter().position(|r| sheet.is_some() && sheet == r.host))
            {
                scroll = scroll.vertical_scroll_offset(i.saturating_sub(2) as f32 * ROW_HEIGHT);
            }
            scroll.show_rows(ui, ROW_HEIGHT, self.rows.len(), |ui, range| {
                for i in range {
                    let line = &self.rows[i];
                    let selected = self.selected.contains(&line.guid);
                    let active = sheet.is_some() && sheet == line.host;
                    let response = line.show_row(ui, self, selected, active);
                    if response.double_clicked() {
                        *action = line.show();
                    }
                    if response.clicked() || (response.secondary_clicked() && !selected) {
                        self.pick(i, ui.input(|k| k.modifiers));
                    }
                    response.context_menu(|ui| {
                        self.commands(ui, model, access, true, action);
                        if action.is_some() || self.batch.is_some() {
                            ui.close();
                        }
                    });
                }
            });
        });
    }

    fn commands(&mut self, ui: &mut Ui, model: &Model, access: Access, menu: bool, action: &mut Option<Action>) {
        let picked: Vec<_> = self.rows.iter().filter(|r| self.selected.contains(&r.guid)).collect();
        let single = match picked.as_slice() {
            [line] => Some(*line),
            _ => None,
        };
        let ids = || picked.iter().map(|r| r.row.id).collect::<Vec<_>>();
        let writable = access != Access::Read;
        let linked = !picked.is_empty() && picked.iter().all(|r| r.settings.linked);
        let button = |ui: &mut Ui, enabled: bool, icon: Icon, label: &str| {
            if menu {
                ui.add_enabled(enabled, Button::new(t(label))).clicked()
            } else {
                ui.add_enabled_ui(enabled, |ui| crate::icon_button(ui, icon, label)).inner.clicked()
            }
        };
        if let Some(line) = single.filter(|line| line.row.kind == "viewport") {
            ui.add_enabled_ui(writable, |ui| {
                ui.menu_button(t(msg!("Link to View")), |ui| {
                    ui.weak(t(msg!("Changing the source view resets the crop.")));
                    ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                        for view in model.views() {
                            let Some(name) = model.view_name(view) else { continue };
                            let selected = Some(view) == line.source;
                            if ui.selectable_label(selected, format!("{name} · {view}")).clicked() && !selected {
                                *action = Some(Action::Request(json!({"action":"update", "ids":[line.row.id], "view":view})));
                                ui.close();
                            }
                        }
                    });
                });
            });
        } else if button(ui, writable && single.is_some(), Icon::Link, msg!("Link to File…"))
            && let Some(line) = single
        {
            *action = Some(Action::Relink(line.row.id));
        }
        let unlink = writable && linked && picked.iter().all(|r| r.row.kind == "image");
        if button(ui, unlink, Icon::Detach, msg!("Break Drawing Link")) {
            *action = Some(Action::Request(json!({"action":"unlink","ids":ids()})));
        }
        if button(ui, writable && linked, Icon::Reload, UPDATE) {
            *action = Some(Action::Request(json!({"action":"update", "ids":ids()})));
        }
        if button(ui, writable && !picked.is_empty(), Icon::Delete, "Delete") {
            *action = Some(Action::Delete(ids()));
        }
        ui.separator();
        if ui.button(t(CHECK)).clicked() {
            let mut args = json!({"action":"list"});
            if !picked.is_empty() {
                args["ids"] = json!(ids());
            }
            *action = Some(Action::Request(args));
        }
        let source = single.and_then(|r| r.source);
        if ui.add_enabled(source.is_some(), Button::new(t(msg!("Open Source View")))).clicked()
            && let Some(id) = source
        {
            *action = Some(Action::View(id));
        }
        let host = single.and_then(|r| r.host);
        let sheet = host.filter(|id| model.sheet(*id).is_some());
        let target = if sheet.is_some() || host.is_none() { msg!("Show on Layout") } else { msg!("Show Drawing") };
        if ui.add_enabled(host.is_some(), Button::new(t(target))).clicked() {
            *action = single.and_then(Line::show);
        }
        let editable = access == Access::Write && (sheet.is_some() || linked);
        if ui.add_enabled(editable, Button::new(t(msg!("Drawing Settings")))).clicked() {
            if let (Some(line), Some(sheet)) = (single, sheet) {
                *action = Some(Action::Settings { sheet, id: line.row.id });
            } else {
                self.batch = Batch::new(picked.iter().map(|r| (r.row.id, r.settings)).collect());
            }
        }
    }

    fn contents(&mut self, ui: &mut Ui, model: &Model, active: Option<Id>, access: Access) -> Option<Action> {
        let mut action = None;
        let sheet = active.filter(|id| model.sheet(*id).is_some());
        if let Some(id) = sheet
            && ui.is_enabled()
        {
            self.preview_ready(model, id);
        }
        ui.spacing_mut().item_spacing = vec2(5., 4.);
        ui.visuals_mut().widgets.inactive.corner_radius = egui::CornerRadius::same(1);
        ui.horizontal_wrapped(|ui| self.commands(ui, model, access, false, &mut action));
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Select All")).clicked() {
                self.selection_command(true);
            }
            if ui.add_enabled(sheet.is_some(), Button::new(t(msg!("Select layout drawings")))).clicked() {
                self.selected = self.rows.iter().filter(|r| r.host == sheet).map(|r| r.guid).collect();
                self.reveal = true;
                self.anchor = None;
            }
            if ui.button(t(msg!("Select modified drawings"))).clicked() {
                self.selected = self.rows.iter().filter(|r| r.row.status == "modified").map(|r| r.guid).collect();
                self.reveal = true;
                self.anchor = None;
            }
            if ui.button(t("Clear")).clicked() {
                self.selected.clear();
                self.anchor = None;
            }
            ui.separator();
            ui.label(RichText::new(format!("{}  {} / {}", t(msg!("Selected")), self.selected.len(), self.rows.len())).strong());
            ui.menu_button(format!("{} ▼", t(msg!("Columns"))), |ui| self.columns(ui));
        });
        ui.separator();
        if self.rows.is_empty() {
            ui.weak(t(msg!("No drawings found.")));
        } else {
            egui::Frame::new().fill(pal().surface).stroke(egui::Stroke::new(1., pal().border)).show(ui, |ui| {
                self.table(ui, model, active, access, &mut action);
            });
        }
        if let Some(Action::Delete(ids)) = action {
            self.removing = ids;
            return None;
        }
        action
    }

    fn confirm_delete(&mut self, ctx: &Context) -> Option<Action> {
        let mut confirm = false;
        let mut cancel = false;
        let window = crate::popup::Modal::new(egui::Id::new("remove-drawings"), t(TITLE)).width(420.).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                ui.label(t(msg!("Delete the selected placements? Their source views and files will be kept.")));
                ui.strong(self.removing.len().to_string());
            });
            crate::popup::footer(ui, |ui| {
                ui.horizontal(|ui| {
                    confirm = ui.button(t("Delete")).clicked();
                    cancel = ui.button(t("Cancel")).clicked();
                });
            });
        });
        if cancel || window.should_close() {
            self.removing.clear();
        } else if confirm {
            return Some(Action::Delete(std::mem::take(&mut self.removing)));
        }
        None
    }
}

impl Manager {
    pub(super) fn show(&mut self, ctx: &Context, model: &Model, sheet: Option<Id>, current: bool, access: Access) -> Option<Action> {
        let mut action = None;
        if access != Access::Write {
            self.panel.batch = None;
        }
        if access == Access::Read {
            self.panel.removing.clear();
        }
        let window = egui::Window::new(t(TITLE))
            .id(egui::Id::new("drawing-manager"))
            .open(&mut self.visible)
            .default_pos(egui::pos2(105., 105.))
            .default_size(vec2(1270., 534.).min(ctx.content_rect().size() * 0.9))
            .min_size(vec2(430., 225.))
            .show(ctx, |ui| {
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                if let Some(pending) = &mut self.pending {
                    pending.progress(ui);
                }
                if current {
                    ui.add_enabled_ui(self.pending.is_none() && !self.panel.dialog_open(), |ui| {
                        action = self.panel.contents(ui, model, sheet, access);
                    });
                }
            });
        if ctx.input(|i| i.pointer.any_click()) {
            self.focused = window.is_some_and(|w| w.response.contains_pointer());
        }
        if current && self.pending.is_none() && self.visible {
            if !self.panel.removing.is_empty() {
                return self.panel.confirm_delete(ctx);
            }
            if let Some(batch) = &mut self.panel.batch {
                let (close, args) = batch.show(ctx);
                if close {
                    self.panel.batch = None;
                }
                return args.map(Action::Request);
            }
        }
        action
    }
}
