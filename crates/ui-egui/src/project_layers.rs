//! Project layers, shared by the Info Box, Quick Options and view settings.
use super::*;
use bimcraft_core::project_layers::{Catalogue, Layer, assignable};

#[derive(Default)]
pub(crate) struct Palette {
    pub dialog: Option<Dialog>,
    pub defaults: Vec<(Tool, u32)>,
}
pub(crate) struct Dialog {
    catalogue: Catalogue,
    view: Value,
    current: u32,
    layer: u32,
    search: String,
    tree: bool,
    folder: String,
    error: Option<String>,
}
pub(crate) fn label(m: &Model, key: u32) -> String {
    m.project_layers.catalogue.combinations.get(&key).map(|c| t(&c.name).to_string()).unwrap_or_default()
}

impl BimApp {
    pub(crate) fn layer_view(&self) -> Option<Value> {
        match self.sheet {
            Sheet::Paper(id) => Some(json!(id)),
            Sheet::Plan(id) | Sheet::Ceiling(id) => Some(json!(id)),
            _ => self.graphic_view(),
        }
    }
    pub(crate) fn layer_id(&self) -> Option<Id> {
        match self.sheet {
            Sheet::Paper(id) | Sheet::Plan(id) | Sheet::Ceiling(id) | Sheet::Section(id) => Some(id),
            Sheet::View3D => self.active_3d().or_else(|| self.session.model.default_3d()),
            _ => None,
        }
    }
    pub(crate) fn tool_layer(&self) -> Option<u32> {
        if matches!(self.tool, Tool::Modify | Tool::Window | Tool::Door) {
            return None;
        }
        self.ac
            .layers
            .defaults
            .iter()
            .find(|(k, _)| *k == self.tool)
            .map(|(_, v)| *v)
            .filter(|key| self.session.model.project_layers.catalogue.layers.contains_key(key))
    }
    pub(crate) fn open_layers(&mut self, view: Value) {
        let m = &self.session.model;
        let id = view.as_u64().or_else(|| m.default_3d());
        let current = id.map_or(0, |i| m.layer_combination(i));
        let layer = self.selection.first().map(|id| m.project_layer(*id)).or_else(|| self.tool_layer()).unwrap_or(1);
        self.ac.layers.dialog = Some(Dialog {
            catalogue: m.project_layers.catalogue.clone(),
            view,
            current,
            layer,
            folder: String::new(),
            search: String::new(),
            tree: true,
            error: None,
        });
    }
    pub(crate) fn layer_settings(&mut self) {
        if let Some(view) = self.layer_view() {
            self.open_layers(view);
        }
    }
    pub(crate) fn layer_selector(&mut self, ui: &mut Ui) {
        let Some(view) = self.layer_view() else { return };
        let m = Arc::clone(&self.session.model);
        let empty = self.selection.is_empty();
        let inherited = !empty && self.selection.iter().any(|id| m.layer_owner(*id) != *id);
        if empty && matches!(self.tool, Tool::Modify | Tool::Window | Tool::Door) {
            if matches!(self.sheet, Sheet::Paper(_)) {
                self.combination_picker(ui, view, 148.);
            } else if self.tool != Tool::Modify {
                ui.weak(t(msg!("Layer of host wall")));
            }
            return;
        }
        if !self.selection.iter().all(|id| m.elements.get(*id).is_some_and(assignable)) {
            return;
        }
        let mut current = self
            .selection
            .first()
            .map(|id| m.project_layer(*id))
            .filter(|&l| self.selection.iter().all(|&id| m.project_layer(id) == l))
            .or_else(|| empty.then(|| self.tool_layer()).flatten());
        let before = current;
        ui.vertical(|ui| {
            ui.weak(t(if inherited { msg!("Layer of host wall") } else { msg!("Layer") }));
            ui.add_enabled_ui(!inherited, |ui| self.layer_field(ui, &mut current, empty));
        });
        if before == current {
            return;
        }
        if empty {
            self.set_tool_layer(current);
        } else if let Some(k) = current {
            self.run("layers", json!({"view":view,"ids":self.selection,"layer":k}));
            self.keep_visible_selection();
        }
    }
    pub(crate) fn set_tool_layer(&mut self, current: Option<u32>) {
        self.ac.layers.defaults.retain(|(k, _)| *k != self.tool);
        if let Some(k) = current {
            self.ac.layers.defaults.push((self.tool.clone(), k));
        }
    }
    pub(crate) fn layer_field(&self, ui: &mut Ui, current: &mut Option<u32>, empty: bool) {
        let m = &self.session.model;
        let cat = &m.project_layers.catalogue;
        let state = self.layer_id().and_then(|v| m.layer_state(v));
        let title =
            current.and_then(|k| cat.layers.get(&k)).map_or_else(|| if empty { t("Automatic") } else { t("Multiple") }, |l| t(&l.name));
        ComboBox::from_id_salt("info-layer").width(151.).selected_text(title).show_ui(ui, |ui| {
            if empty {
                ui.selectable_value(current, None, t("Automatic"));
            }
            for (&k, l) in &cat.layers {
                let enabled = state.is_none_or(|s| !s.locked.contains(&k) && (!empty || !s.hidden.contains(&k)));
                ui.add_enabled_ui(enabled, |ui| {
                    ui.selectable_value(current, Some(k), t(&l.name));
                });
            }
        });
    }
    pub(crate) fn push_layer_change(&self, id: Id, layer: Option<u32>, commands: &mut Vec<(&str, Value)>) {
        if let Some(layer) = layer
            && layer != self.session.model.project_layer(id)
            && let Some(view) = self.layer_view()
        {
            commands.push(("layers", json!({"view":view,"ids":[id],"layer":layer})));
        }
    }
    pub(crate) fn keep_visible_selection(&mut self) {
        if let Some(view) = self.layer_id() {
            let m = &self.session.model;
            self.selection.retain(|id| m.layer_visible(view, *id));
        }
    }
    pub(crate) fn combination_picker(&mut self, ui: &mut Ui, view: Value, width: f32) {
        let m = Arc::clone(&self.session.model);
        let id = view.as_u64().or_else(|| m.default_3d());
        let mut key = id.map_or(0, |v| m.layer_combination(v));
        let old = key;
        let (r, response) = ui.allocate_exact_size(vec2(21., 21.), Sense::click());
        let p = ui.painter();
        for n in (0..3).rev() {
            let c = r.center() + vec2(0., n as f32 * 3.5 - 3.);
            let pts = [vec2(-8., 0.), vec2(0., -4.), vec2(8., 0.), vec2(0., 4.)].map(|d| c + d);
            p.add(egui::Shape::convex_polygon(pts.to_vec(), ui.visuals().panel_fill, Stroke::new(1.1, ui.visuals().text_color())));
        }
        if response.on_hover_text(format!("{}  Ctrl+L", t(msg!("Layers")))).clicked() {
            self.open_layers(view.clone());
        }
        ComboBox::from_id_salt("layer-combo")
            .width(width)
            .selected_text(label(&m, key))
            .show_ui(ui, |ui| {
                for (&k, c) in &m.project_layers.catalogue.combinations {
                    ui.selectable_value(&mut key, k, t(&c.name));
                }
                ui.separator();
                if ui.button(t(msg!("Layer Settings…"))).clicked() {
                    self.open_layers(view.clone());
                    ui.close();
                }
            })
            .response
            .on_hover_text(t(msg!("Layer Combination")));
        if key != old {
            self.run("layers", json!({"view":view,"combination":key}));
            self.keep_visible_selection();
        }
    }
    pub(crate) fn layers_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.ac.layers.dialog.take() else { return };
        let m = Arc::clone(&self.session.model);
        let layout = d.view.as_u64().is_some_and(|id| m.sheet(id).is_some());
        let title = if layout { msg!("Layers (Layout Book)") } else { msg!("Layers (Model Views)") };
        let (mut ok, mut cancel) = (false, false);
        let response = popup::Modal::new(UiId::new("layer-settings"), t(title)).width(854.).show(ctx, |ui| {
            popup::body(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(287.);
                        ui.strong(t(msg!("Layer Combinations")));
                        ui.weak(format!("{} · {}", t(msg!("Layer")), t(&d.catalogue.layers[&d.layer].name)));
                        ScrollArea::vertical().id_salt("combinations").auto_shrink([false, false]).max_height(409.).show(ui, |ui| {
                            for (&key, c) in &mut d.catalogue.combinations {
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_sized([191., 22.], egui::Button::selectable(key == d.current, t(&c.name)).truncate())
                                        .clicked()
                                    {
                                        d.current = key;
                                        d.error = None;
                                    }
                                    switches(ui, c, d.layer, key != 0);
                                });
                            }
                        });
                        ui.separator();
                        let name = &mut d.catalogue.combinations.get_mut(&d.current).unwrap().name;
                        rename(ui, name, d.current != 0, 257.);
                        ui.horizontal(|ui| {
                            if ui.button(t(msg!("New combination"))).clicked() {
                                let mut c = d.catalogue.combinations[&d.current].clone();
                                let key = next(d.catalogue.combinations.keys());
                                c.name = format!("{} {key}", t(msg!("Combination")));
                                d.catalogue.combinations.insert(key, c);
                                d.current = key;
                                d.error = None;
                            }
                            if ui.add_enabled(d.current != 0, egui::Button::new(t("Delete"))).clicked() {
                                d.catalogue.combinations.remove(&d.current);
                                d.current = 0;
                            }
                        });
                    });
                    ui.add_space(11.);
                    ui.vertical(|ui| {
                        ui.set_width(515.);
                        ui.horizontal(|ui| {
                            ui.strong(t(msg!("Layers")));
                            ui.add_space(12.);
                            if ui.selectable_label(d.tree, t("Folder")).clicked() {
                                d.tree = true;
                            }
                            if ui.selectable_label(!d.tree, t(msg!("List"))).clicked() {
                                d.tree = false;
                                d.folder.clear();
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.add(TextEdit::singleline(&mut d.search).hint_text(t(msg!("Search layers"))).desired_width(420.));
                            if ui.add_enabled(!d.search.is_empty(), egui::Button::new("×")).clicked() {
                                d.search.clear();
                            }
                        });
                        if d.tree {
                            egui::Frame::new().fill(pal().surface).inner_margin(3.).show(ui, |ui| {
                                ScrollArea::vertical().id_salt("layer-folders").auto_shrink([false, false]).max_height(102.).show(
                                    ui,
                                    |ui| {
                                        if crate::objects::folder_row(ui, t(msg!("All folders")), d.folder.is_empty(), 470.) {
                                            d.folder.clear();
                                        }
                                        let mut folders = BTreeMap::new();
                                        for l in d.catalogue.layers.values().filter(|l| !l.folder.is_empty()) {
                                            *folders.entry(l.folder.as_str()).or_insert(0usize) += 1;
                                        }
                                        ui.indent("layer-subfolders", |ui| {
                                            for (name, count) in folders {
                                                if crate::objects::folder_row(
                                                    ui,
                                                    &format!("{}  ({count})", t(name)),
                                                    d.folder == name,
                                                    438.,
                                                ) {
                                                    d.folder = name.into();
                                                }
                                            }
                                        });
                                    },
                                );
                            });
                        }
                        ui.horizontal(|ui| {
                            ui.add_space(62.);
                            ui.add_sized([238., 19.], egui::Label::new(egui::RichText::new(t("Name")).strong()));
                            ui.strong(t("Folder"));
                        });
                        ui.separator();
                        let mut draft = d.catalogue.combinations[&d.current].clone();
                        let c = &mut draft;
                        let q = d.search.to_lowercase();
                        ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .max_height(if d.tree { 235. } else { 349. })
                            .id_salt(("project-layers", &d.folder, &q))
                            .show(ui, |ui| {
                                for (&key, l) in &d.catalogue.layers {
                                    if (d.tree && !d.folder.is_empty() && d.folder != l.folder) || !t(&l.name).to_lowercase().contains(&q) {
                                        continue;
                                    }
                                    ui.horizontal(|ui| {
                                        switches(ui, c, key, true);
                                        if ui
                                            .add_sized([238., 22.], egui::Button::selectable(key == d.layer, t(&l.name)).truncate())
                                            .clicked()
                                        {
                                            d.layer = key;
                                            d.error = None;
                                        }
                                        ui.weak(t(&l.folder));
                                    });
                                }
                            });
                        ui.separator();
                        if draft != d.catalogue.combinations[&d.current] {
                            if d.current == 0 {
                                d.current = next(d.catalogue.combinations.keys());
                                draft.name = format!("{} {}", t(msg!("Combination")), d.current);
                            }
                            d.catalogue.combinations.insert(d.current, draft);
                        }
                        let l = d.catalogue.layers.get_mut(&d.layer).unwrap();
                        ui.horizontal(|ui| {
                            rename(ui, &mut l.name, d.layer != 0, 234.);
                            rename(ui, &mut l.folder, d.layer != 0, 175.);
                        });
                        ui.horizontal(|ui| {
                            if ui.button(t(msg!("New layer"))).clicked() {
                                let id = next(d.catalogue.layers.keys());
                                d.catalogue
                                    .layers
                                    .insert(id, Layer { name: format!("{} {id}", t(msg!("Layer"))), folder: d.folder.clone() });
                                d.layer = id;
                                d.search.clear();
                                d.error = None;
                            }
                            if ui.add_enabled(d.layer > 11, egui::Button::new(t("Delete"))).clicked() {
                                if m.project_layers.members.values().any(|k| *k == d.layer) {
                                    d.error = Some(t(msg!("Layer is in use")).to_string());
                                } else {
                                    d.catalogue.layers.remove(&d.layer);
                                    for c in d.catalogue.combinations.values_mut() {
                                        c.hidden.remove(&d.layer);
                                        c.locked.remove(&d.layer);
                                    }
                                    d.layer = 0;
                                    d.folder.clear();
                                }
                            }
                            ui.separator();
                            for (action, hide) in [(msg!("Show all"), false), (msg!("Hide all"), true)] {
                                if ui.add_enabled(d.current != 0, egui::Button::new(t(action))).clicked() {
                                    let c = d.catalogue.combinations.get_mut(&d.current).unwrap();
                                    c.hidden.clear();
                                    if hide {
                                        c.hidden.extend(d.catalogue.layers.keys().copied().filter(|k| *k != 0));
                                    }
                                }
                            }
                        });
                    });
                });
                if let Some(err) = d.error.as_ref() {
                    ui.colored_label(pal().error, err);
                }
                ui.weak(t(if layout {
                    msg!("Layout layers affect all sheets. Each drawing uses its source view.")
                } else {
                    msg!("Changing a combination updates all views and drawings that use it.")
                }));
            });
            popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ok = ui.add_sized([90., 24.], egui::Button::new(t("OK"))).clicked();
                    cancel = ui.add_sized([90., 24.], egui::Button::new(t("Cancel"))).clicked();
                });
            });
        });
        if cancel || response.should_close() {
            return;
        }
        if ok {
            let p = json!({"view":d.view,"combination":d.current,"catalogue":d.catalogue});
            match self.exec("layers", &p) {
                Ok(_) => {
                    self.keep_visible_selection();
                    return;
                }
                Err(e) => d.error = Some(e),
            }
        }
        self.ac.layers.dialog = Some(d);
    }
}
fn rename(ui: &mut Ui, name: &mut String, enabled: bool, width: f32) {
    let mut label = t(name).to_string();
    if ui.add_enabled(enabled, TextEdit::singleline(&mut label).desired_width(width)).changed() {
        *name = label;
    }
}
fn next<'a>(ids: impl Iterator<Item = &'a u32>) -> u32 {
    ids.copied().max().unwrap_or_default().saturating_add(1)
}
fn switches(ui: &mut Ui, c: &mut bimcraft_core::project_layers::Combination, key: u32, enabled: bool) {
    ui.add_enabled_ui(enabled && key != 0, |ui| {
        for (set, lock) in [(&mut c.hidden, false), (&mut c.locked, true)] {
            let on = set.contains(&key);
            let (r, response) = ui.allocate_exact_size(vec2(22., 20.), Sense::click());
            let p = ui.painter();
            let a = r.center();
            let stroke = Stroke::new(1.2, ui.visuals().text_color());
            if response.hovered() {
                p.rect_filled(r, 2., ui.visuals().widgets.hovered.bg_fill);
            }
            if lock {
                let base = Rect::from_center_size(a + vec2(0., 3.), vec2(10., 8.));
                p.rect_stroke(base, 1., stroke, egui::StrokeKind::Inside);
                let b = a + vec2(if on { 0. } else { 6. }, -1.);
                p.line(vec![b + vec2(-3., 0.), b + vec2(-3., -5.), b + vec2(3., -5.), b + vec2(3., 0.)], stroke);
                if on {
                    p.circle_filled(base.center(), 1.4, stroke.color);
                }
            } else {
                p.add(egui::Shape::ellipse_stroke(a, vec2(8., 4.5), stroke));
                if on {
                    p.line_segment([a + vec2(-7., 6.), a + vec2(7., -6.)], stroke);
                } else {
                    p.circle_filled(a, 2.4, stroke.color);
                }
            }
            if response
                .on_hover_text(t(match (lock, on) {
                    (true, true) => "Unlock",
                    (true, false) => "Lock",
                    (false, true) => "Show",
                    _ => "Hide",
                }))
                .clicked()
                && !set.remove(&key)
            {
                set.insert(key);
            }
        }
    });
}
