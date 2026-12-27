//! The list is local to the palette. Selection survives refresh and Undo by
//! GUID, not by the displayed row number or a possibly reused element ID.
use super::{CHECK, Id, Manager, Model, Settings, TITLE, UPDATE, Value, json, msg, options, t};
use egui::{Button, Context, RichText, ScrollArea, Sense, Ui, vec2};
use openarchistudio_core::ids::Guid;
use openarchistudio_core::model::Element;
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Deserialize)]
pub(super) struct Row {
    id: Id,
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
    Show { on: Id, id: Id, settings: bool },
    Relink(Id),
}

const LAYOUT: usize = 3;
const COLUMNS: [&str; 10] = [
    msg!("Drawing ID"),
    msg!("Drawing Name"),
    msg!("Status"),
    msg!("Placed on"),
    msg!("Update Type"),
    msg!("Type"),
    msg!("Source View"),
    msg!("Path"),
    msg!("Cropped"),
    super::STORE,
];
const WIDTHS: [f32; COLUMNS.len()] = [132., 202., 128., 212., 148., 108., 159., 176., 100., 240.];

struct Line {
    row: Row,
    guid: Guid,
    host: Option<Id>,
    source: Option<Id>,
    settings: Settings,
    cells: [String; COLUMNS.len()],
}

impl Line {
    fn new(model: &Model, row: Row) -> Option<Self> {
        let yes = |flag: bool| t(if flag { "Yes" } else { "No" }).to_owned();
        let status = match row.status.as_str() {
            "current" => msg!("Up to date"),
            "modified" => msg!("Modified"),
            "unloaded" => msg!("Not Loaded"),
            "damaged" => msg!("Error"),
            "embedded" => msg!("Embedded"),
            "missing" => msg!("Missing"),
            _ => msg!("Unknown"),
        };
        let (kind, number, crop, host, source) = match model.elements.get(row.id)? {
            Element::Viewport(v) => (
                msg!("Drawing"),
                v.detail_number.map(|n| n.to_string()),
                v.crop.is_some() || !v.polygon.is_empty(),
                row.sheet,
                row.view.filter(|id| model.elements.get(*id).is_some()),
            ),
            Element::Image(v) => (
                if v.page.is_some() { "PDF" } else { msg!("Image") },
                None,
                v.crop.is_some(),
                row.sheet.filter(|id| model.sheet(*id).is_some()).or_else(|| model.elements.id(v.view.unwrap_or(v.level))),
                None,
            ),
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
        let view = source.and_then(|id| model.view_name(id)).unwrap_or_default();
        let cells = [
            number.unwrap_or_else(|| row.id.to_string()),
            row.name.clone(),
            t(status).to_owned(),
            place,
            t(if settings.manual { msg!("Manual") } else { msg!("Automatic") }).to_owned(),
            t(kind).to_owned(),
            view.to_owned(),
            path,
            yes(crop),
            yes(row.stored),
        ];
        Some(Self { guid: model.guid(row.id), row, host, source, settings, cells })
    }

    fn show(&self, settings: bool) -> Option<Action> {
        Some(Action::Show { on: self.host?, id: self.row.id, settings })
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
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            selected: BTreeSet::new(),
            anchor: None,
            reveal: false,
            primary: (LAYOUT, false),
            secondary: Some((0, false)),
            widths: WIDTHS,
            show: [true; COLUMNS.len()],
            removing: Vec::new(),
        }
    }
}

impl Panel {
    pub(super) fn selection_command(&mut self, select_all: bool) {
        if select_all {
            self.selected = self.rows.iter().map(|r| r.guid).collect();
            self.anchor = None;
        } else {
            self.removing = self.rows.iter().filter(|r| self.selected.contains(&r.guid)).map(|r| r.row.id).collect();
        }
    }

    pub(super) fn select(&mut self, model: &Model, ids: &[Id]) {
        self.selected = ids.iter().filter_map(|&id| model.elements.guid(id)).collect();
        self.reveal = true;
        self.anchor = None;
    }

    pub(super) fn clear_rows(&mut self) {
        self.rows.clear();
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
                let order = if matches!(column, 0 | LAYOUT) {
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
                let response = ui
                    .add_sized([self.widths[i] - 5., 25.], Button::new(text).truncate())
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
                response.context_menu(|ui| {
                    for (j, label) in COLUMNS.iter().enumerate() {
                        let enabled = self.show.iter().filter(|v| **v).count() > 1 || !self.show[j];
                        ui.add_enabled(enabled, egui::Checkbox::new(&mut self.show[j], t(label)));
                    }
                });
                let grip = ui.allocate_response(vec2(5., 25.), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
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

    fn table(&mut self, ui: &mut Ui, model: &Model, sheet: Option<Id>, action: &mut Option<Action>) {
        ScrollArea::horizontal().id_salt("drawing columns").show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0., 0.);
            ui.set_min_width(self.widths.iter().zip(self.show).filter(|(_, show)| *show).map(|(width, _)| *width).sum());
            self.headings(ui);
            let mut scroll = ScrollArea::vertical().id_salt("drawings").auto_shrink([false, false]);
            if std::mem::take(&mut self.reveal)
                && let Some(i) = self
                    .rows
                    .iter()
                    .position(|r| self.selected.contains(&r.guid))
                    .or_else(|| self.rows.iter().position(|r| sheet.is_some() && sheet == r.host))
            {
                scroll = scroll.vertical_scroll_offset(i.saturating_sub(2) as f32 * 24.);
            }
            scroll.show_rows(ui, 24., self.rows.len(), |ui, range| {
                for i in range {
                    let line = &self.rows[i];
                    let selected = self.selected.contains(&line.guid);
                    let active = sheet.is_some() && sheet == line.host;
                    let response = ui
                        .horizontal(|ui| {
                            line.cells
                                .iter()
                                .enumerate()
                                .filter(|(j, _)| self.show[*j])
                                .map(|(j, text)| {
                                    let mut label = RichText::new(text);
                                    if active {
                                        label = label.strong();
                                    }
                                    let cell = Button::selectable(selected, label).truncate();
                                    ui.add_sized([self.widths[j], 24.], cell).on_hover_text(text)
                                })
                                .reduce(|a, b| a.union(b))
                        })
                        .inner;
                    let Some(response) = response else { continue };
                    if response.double_clicked() {
                        *action = line.show(false);
                    }
                    if response.clicked() || (response.secondary_clicked() && !selected) {
                        self.pick(i, ui.input(|k| k.modifiers));
                    }
                    response.context_menu(|ui| {
                        self.commands(ui, model, action);
                        if action.is_some() {
                            ui.close();
                        }
                    });
                }
            });
        });
    }

    fn commands(&self, ui: &mut Ui, model: &Model, action: &mut Option<Action>) {
        let picked: Vec<_> = self.rows.iter().filter(|r| self.selected.contains(&r.guid)).collect();
        let ids: Vec<_> = picked.iter().map(|r| r.row.id).collect();
        let single = match picked.as_slice() {
            [line] => Some(*line),
            _ => None,
        };
        let enabled = !ids.is_empty() && picked.iter().all(|r| r.settings.linked);
        if ui.add_enabled(enabled, Button::new(t(UPDATE))).clicked() {
            *action = Some(Action::Request(json!({"action":"update", "ids":ids})));
        }
        if ui.button(t(CHECK)).clicked() {
            let mut args = json!({"action":"list"});
            if !ids.is_empty() {
                args["ids"] = json!(ids);
            }
            *action = Some(Action::Request(args));
        }
        if let Some(args) = options(ui, &picked.iter().map(|r| r.settings).collect::<Vec<_>>(), &ids) {
            *action = Some(Action::Request(args));
        }
        if let Some(r) = single {
            if let Some(id) = r.source
                && ui.button(t(msg!("Open Source View"))).clicked()
            {
                *action = Some(Action::View(id));
            }
            let on_sheet = r.host.is_some_and(|id| model.sheet(id).is_some());
            if r.host.is_some() && ui.button(t(if on_sheet { msg!("Show on Layout") } else { msg!("Show Drawing") })).clicked() {
                *action = r.show(false);
            }
            if on_sheet && ui.button(t(msg!("Drawing Settings"))).clicked() {
                *action = r.show(true);
            }
            if r.row.kind == "image" && ui.button(t(msg!("Link to File…"))).clicked() {
                *action = Some(Action::Relink(r.row.id));
            }
            if r.row.kind == "viewport" {
                ui.menu_button(t(msg!("Link to View")), |ui| {
                    ui.weak(t(msg!("Changing the source view resets the crop.")));
                    ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                        for view in model.views() {
                            let Some(name) = model.view_name(view) else { continue };
                            let selected = Some(view) == r.source;
                            if ui.selectable_label(selected, format!("{name} · {view}")).clicked() && !selected {
                                *action = Some(Action::Request(json!({"action":"update", "ids":ids, "view":view})));
                                ui.close();
                            }
                        }
                    });
                });
            }
        }
        if enabled && picked.iter().all(|r| r.row.kind == "image") && ui.button(t(msg!("Break Drawing Link"))).clicked() {
            *action = Some(Action::Request(json!({"action":"unlink","ids":ids})));
        }
        if !ids.is_empty() && ui.button(t("Delete")).clicked() {
            *action = Some(Action::Delete(ids));
        }
    }

    fn contents(&mut self, ui: &mut Ui, model: &Model, sheet: Option<Id>) -> Option<Action> {
        let mut action = None;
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
            ui.label(format!("{} / {}", self.selected.len(), self.rows.len()));
        });
        ui.horizontal_wrapped(|ui| self.commands(ui, model, &mut action));
        ui.separator();
        if self.rows.is_empty() {
            ui.weak(t(msg!("No drawings found.")));
        } else {
            self.table(ui, model, sheet, &mut action);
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
    pub(super) fn show(&mut self, ctx: &Context, model: &Model, sheet: Option<Id>, current: bool) -> Option<Action> {
        let mut action = None;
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
                    ui.add_enabled_ui(self.pending.is_none(), |ui| {
                        action = self.panel.contents(ui, model, sheet);
                    });
                }
            });
        if ctx.input(|i| i.pointer.any_click()) {
            self.focused = window.is_some_and(|w| w.response.contains_pointer());
        }
        if !self.panel.removing.is_empty() && current && self.pending.is_none() && self.visible {
            return self.panel.confirm_delete(ctx);
        }
        action
    }
}
