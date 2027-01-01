//! Manage > Asset Manager: what the project draws with, a tab for each kind (materials, fill types, fill patterns, line
//! patterns, line styles and pictures), each asset with where it's used, and Import… and Export… of a `.oasassets` file. What it
//! lists is the core's `assets`; its buttons run `import_assets` and `export_assets`.

use std::collections::BTreeSet;

use egui::{Align, Button, Color32, Context, Id as UiId, Layout, RichText, ScrollArea, Sense, Ui, vec2};
use openarchistudio_core::{assets::composite, model::Model};
use openarchistudio_i18n::msg;
use serde_json::{Value, json};

use crate::BimApp;
use crate::lang::{t, tf};
use crate::popup::Modal;
use crate::style::pal;

/// The tabs: the kind `assets` names each, and what the window calls it.
pub(crate) const TABS: [(&str, &str); 7] = [
    ("materials", msg!("Materials")),
    ("fill_types", msg!("Fill Types")),
    ("fill_patterns", msg!("Fill Patterns")),
    ("line_patterns", msg!("Line Patterns")),
    ("line_styles", msg!("Line Styles")),
    ("pictures", msg!("Pictures")),
    ("composites", msg!("Composites")),
];
const STACKS: [&str; 4] = ["wall_layers", "floor_layers", "roof_layers", "ceiling_layers"];
const COMPOSITES: usize = TABS.len() - 1;

/// How tall the list of a tab is, px: the window is of one size, its list scrolling past this.
const LIST: f32 = 310.0;

/// What an import does with a name the project has, as `import_assets` names it, and what the window calls it.
pub(crate) const EXISTING: [(&str, &str); 3] =
    [("skip", msg!("Keep the project's")), ("replace", msg!("Replace with the file's")), ("rename", msg!("Bring in renamed"))];

/// The Asset Manager: the tab shown, what `assets` said, the asset picked, those checked to export, and what an import does
/// with a name the project has.
pub(crate) struct AssetManager {
    search: String,
    stack: &'static str,
    building: Option<bool>,
    pub(crate) tab: usize,
    pub(crate) listed: Value,
    pub(crate) picked: Option<String>,
    pub(crate) checked: BTreeSet<(String, String)>,
    pub(crate) existing: usize,
    /// Why the last Delete was refused: said inside the window, where it was asked.
    pub(crate) error: Option<String>,
}

impl AssetManager {
    fn kind(&self) -> &'static str {
        if self.tab == COMPOSITES { self.stack } else { TABS[self.tab].0 }
    }

    fn show_kind(&mut self, kind: &'static str, picked: Option<String>) {
        if STACKS.contains(&kind) {
            self.stack = kind;
            self.tab = COMPOSITES;
        } else if let Some(i) = TABS.iter().position(|t| t.0 == kind) {
            self.tab = i;
        }
        self.picked = picked;
        self.search.clear();
        self.building = None;
        self.error = None;
    }

    /// The rows of the tab shown.
    pub(crate) fn rows(&self) -> Vec<Value> {
        self.listed[self.kind()].as_array().cloned().unwrap_or_default()
    }

    /// What `export_assets` takes for the checked assets: by kind, their names.
    pub(crate) fn chosen(&self) -> Value {
        let mut p = json!({});
        for (kind, name) in &self.checked {
            match p[kind.as_str()].as_array_mut() {
                Some(names) => names.push(json!(name)),
                None => p[kind.as_str()] = json!([name]),
            }
        }
        p
    }
}

/// How a use reads: `Wall 100234`, `wall type Generic 200, layer 1`, `material Oak`.
pub(crate) fn use_label(u: &Value) -> String {
    let s = |k: &str| u[k].as_str().unwrap_or_default().to_string();
    match u["kind"].as_str().unwrap_or_default() {
        "element" => format!("{} {}", t(&s("category")), u["id"]),
        "type" => {
            let what = s("what");
            if what.is_empty() {
                tf("{} type {}", &[&s("category"), &s("name")])
            } else {
                tf("{} type {}, {}", &[&s("category"), &s("name"), &what])
            }
        }
        "object" => tf("object {}", &[&s("name")]),
        "material" => tf("material {}", &[&s("name")]),
        "fill_type" => tf("fill type {}", &[&s("name")]),
        "line_style" => tf("line style {}", &[&s("name")]),
        "grid_type" => tf("grid type {}", &[&s("name")]),
        "view_template" => tf("view template {}", &[&s("name")]),
        "group" => tf("group {}", &[&s("name")]),
        "phase_override" => tf("phase override {}", &[&s("name")]),
        other => other.to_string(),
    }
}

impl BimApp {
    pub(crate) fn open_asset_manager(&mut self) {
        let mut d = AssetManager {
            search: String::new(),
            stack: STACKS[0],
            building: None,
            tab: 0,
            listed: Value::Null,
            picked: None,
            checked: BTreeSet::new(),
            existing: 0,
            error: None,
        };
        self.relist_assets(&mut d);
        self.asset_manager = Some(d);
    }

    pub(crate) fn open_composites(&mut self) {
        self.open_asset_manager();
        if let Some(d) = &mut self.asset_manager {
            d.show_kind(STACKS[0], None);
        }
    }

    fn relist_assets(&mut self, d: &mut AssetManager) {
        d.listed = self.exec("assets", &json!({})).unwrap_or_default();
    }

    /// The assets `chosen` chooses (none, all of them) written to the .oasassets at `path`: whether it was.
    pub(crate) fn export_assets_to(&mut self, path: &std::path::Path, chosen: Value) -> bool {
        let mut p = chosen;
        p["path"] = json!(path.to_string_lossy());
        let Some(v) = self.run("export_assets", p) else { return false };
        let n: u64 = TABS.iter().map(|(k, _)| v[*k].as_u64().unwrap_or(0)).sum();
        self.status = crate::Status { text: tf("Exported {} assets.", &[&n.to_string()]), error: false };
        true
    }

    /// The assets of the .oasassets at `path` brought in, a name the project has as `existing` says: whether they were.
    pub(crate) fn import_assets_from(&mut self, path: &std::path::Path, existing: &str) -> bool {
        let Some(v) = self.run("import_assets", json!({"path": path.to_string_lossy(), "existing": existing})) else { return false };
        let count = |k: &str| v[k].as_array().map_or(0, Vec::len);
        let (added, replaced, renamed, skipped) = (count("added"), count("replaced"), count("renamed"), count("skipped"));
        let mut text = tf(
            "Imported {} assets, replaced {}, renamed {}, kept {} of the project's.",
            &[&added.to_string(), &replaced.to_string(), &renamed.to_string(), &skipped.to_string()],
        );
        if count("left_out") > 0 {
            text += " ";
            text += &tf("{} left out: this OpenArchiStudio can't read them.", &[&count("left_out").to_string()]);
        }
        self.status = crate::Status { text, error: false };
        if let Some(mut d) = self.asset_manager.take() {
            self.relist_assets(&mut d);
            self.asset_manager = Some(d);
        }
        true
    }

    /// The assets `chosen` names deleted, the window's list read again; a refusal said in the window.
    pub(crate) fn delete_assets(&mut self, chosen: Value, d: &mut AssetManager) -> Value {
        match self.exec("delete_assets", &chosen) {
            Ok(v) => {
                d.error = None;
                d.checked.clear();
                d.picked = None;
                self.relist_assets(d);
                v
            }
            Err(e) => {
                d.error = Some(e.trim_start_matches("delete_assets: ").to_string());
                Value::Null
            }
        }
    }

    pub(crate) fn asset_manager_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.asset_manager.take() else { return };
        let (mut close, mut import, mut export_some, mut export_all, mut delete) = (false, false, false, false, false);
        let mut edit = None;
        let mut jump = None;
        let mut create = None;
        let mut pens = false;
        let mut layers = false;
        let model = &self.session.model;
        let r =
            Modal::new(UiId::new("asset-manager"), t(msg!("Attribute Manager"))).width(760.0).min_height(LIST + 250.0).show(ctx, |ui| {
                crate::popup::body(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (i, (kind, label)) in TABS.iter().enumerate() {
                            let count = |k: &str| d.listed[k].as_array().map_or(0, Vec::len);
                            let n = if i == COMPOSITES { STACKS.into_iter().map(count).sum() } else { count(kind) };
                            if ui.selectable_label(d.tab == i, format!("{} ({n})", t(label))).clicked() && d.tab != i {
                                d.show_kind(kind, None);
                            }
                        }
                    });
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add(egui::TextEdit::singleline(&mut d.search).hint_text(t(msg!("Search attributes"))).desired_width(178.))
                            .changed()
                        {
                            d.picked = None;
                        }
                        if d.tab == 0 {
                            for (choice, label) in [(None, "All"), (Some(false), "Surfaces"), (Some(true), "Building Materials")] {
                                if ui.selectable_value(&mut d.building, choice, t(label)).changed() {
                                    d.picked = None;
                                }
                            }
                        } else if d.tab == COMPOSITES {
                            for kind in STACKS {
                                let Some(category) = composite(kind) else { continue };
                                if ui.selectable_label(kind == d.stack, crate::lang::category(category, true)).clicked() {
                                    d.show_kind(kind, None);
                                }
                            }
                            if ui.button(t("New…")).clicked() {
                                create = composite(d.stack);
                            }
                        } else {
                            layers = ui.button(t("Layers")).clicked();
                            pens = ui.button(t("Pens and Colors")).clicked();
                        }
                    });
                    let kind = d.kind();
                    let q = d.search.trim().to_lowercase();
                    let mut rows = d.rows();
                    rows.retain(|row| matches_row(model, kind, row, &q, d.building));
                    ui.columns(2, |cols| {
                        ScrollArea::vertical()
                            .id_salt(("asset-rows", kind, &q, d.building))
                            .min_scrolled_height(LIST)
                            .max_height(LIST)
                            .auto_shrink([false, false])
                            .show(&mut cols[0], |ui| {
                                if rows.is_empty() {
                                    ui.label(RichText::new(t("The project has none.")).color(pal().muted));
                                }
                                // A long name is cut short, its whole in its tip, so the window keeps its width.
                                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                                for row in &rows {
                                    let name = row["name"].as_str().unwrap_or_default().to_string();
                                    ui.horizontal(|ui| {
                                        let key = (kind.to_string(), name.clone());
                                        let mut on = d.checked.contains(&key);
                                        if ui.checkbox(&mut on, "").on_hover_text(t("Check it to export or delete it")).changed() {
                                            if on {
                                                d.checked.insert(key);
                                            } else {
                                                d.checked.remove(&key);
                                            }
                                        }
                                        swatch(ui, model, kind, &name, vec2(49., 19.));
                                        let shown = row["label"].as_str().map_or_else(|| name.clone(), |l| format!("{l} ({name})"));
                                        let uses = row["uses"].as_u64().unwrap_or(0);
                                        let text = if uses == 0 { t("unused").to_string() } else { tf("used {}×", &[&uses.to_string()]) };
                                        // The name, cut short to leave its uses room beside it.
                                        let room = (ui.available_width() - 72.0).max(40.0);
                                        ui.scope(|ui| {
                                            ui.set_max_width(room);
                                            let picked = d.picked.as_deref() == Some(name.as_str());
                                            let r = ui.selectable_label(picked, &shown);
                                            // Its whole name in a tip where the row cuts it short.
                                            let r = if shown.chars().count() > 40 { r.on_hover_text(&shown) } else { r };
                                            if r.double_clicked() && kind != "pictures" {
                                                edit = Some((kind, name.clone()));
                                            } else if r.clicked() {
                                                d.picked = Some(name.clone());
                                            }
                                        });
                                        ui.label(RichText::new(text).color(pal().muted));
                                    });
                                }
                            });
                        let ui = &mut cols[1];
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                        let picked = d.picked.as_ref().and_then(|p| rows.iter().find(|r| r["name"] == p.as_str()));
                        match picked {
                            None => {
                                ui.label(RichText::new(t("Pick an asset to see where it's used.")).color(pal().muted));
                            }
                            Some(row) => {
                                let name = row["name"].as_str().unwrap_or_default();
                                ScrollArea::vertical().id_salt(("asset-detail", kind, name)).max_height(LIST).show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        if kind != "pictures" && ui.button(t("Edit…")).clicked() {
                                            edit = Some((kind, name.to_owned()));
                                        }
                                        ui.add(egui::Label::new(RichText::new(row["label"].as_str().unwrap_or(name)).strong()).wrap());
                                    });
                                    if kind != "pictures" {
                                        swatch(ui, model, kind, name, vec2(ui.available_width(), 60.));
                                        details(ui, model, kind, name, &mut jump);
                                    }
                                    if let Some([w, h]) =
                                        row["size"].as_array().map(|s| [s[0].as_u64().unwrap_or(0), s[1].as_u64().unwrap_or(0)])
                                    {
                                        ui.label(tf("{} × {} px", &[&w.to_string(), &h.to_string()]));
                                    }
                                    if let Some(g) = row["guid"].as_str() {
                                        ui.label(RichText::new(format!("GUID {g}")).color(pal().muted).small());
                                    }
                                    ui.add_space(6.0);
                                    ui.label(t("Used by"));
                                    let by = row["used_by"].as_array().cloned().unwrap_or_default();
                                    if by.is_empty() {
                                        ui.label(RichText::new(t("Nothing in the project uses it.")).color(pal().muted));
                                    }
                                    for u in &by {
                                        let target = match u["kind"].as_str() {
                                            Some("material") => Some("materials"),
                                            Some("line_style") => Some("line_styles"),
                                            Some("fill_type") => Some("fill_types"),
                                            Some("type") => STACKS.into_iter().find(|k| {
                                                composite(k).is_some_and(|c| {
                                                    Some(c) == u["category"].as_str()
                                                        && !model.type_layers(c, u["name"].as_str().unwrap_or_default()).is_empty()
                                                })
                                            }),
                                            _ => None,
                                        };
                                        if let (Some(key), Some(n)) = (target, u["name"].as_str()) {
                                            if ui.link(use_label(u)).clicked() {
                                                jump = Some((key, n.to_owned()));
                                            }
                                        } else {
                                            ui.label(use_label(u));
                                        }
                                    }
                                });
                            }
                        }
                    });
                    if let Some(e) = &d.error {
                        ui.add(egui::Label::new(RichText::new(e).color(pal().error)).wrap());
                    }
                    ui.add_space(6.0);
                    ui.separator();
                    import = ui.button(t("Import…")).clicked();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("When importing duplicates:"));
                        for (i, (_, label)) in EXISTING.iter().enumerate() {
                            ui.radio_value(&mut d.existing, i, t(label));
                        }
                    });
                });
                crate::popup::footer(ui, |ui| {
                    ui.horizontal(|ui| {
                        let n = d.checked.len();
                        export_some = ui.add_enabled(n > 0, Button::new(tf("Export {} Checked…", &[&n.to_string()]))).clicked();
                        export_all = ui.button(t("Export All…")).clicked();
                        // The checked assets, or with none checked the one picked.
                        let doomed = if n > 0 { n } else { usize::from(d.picked.is_some()) };
                        let tip = t("Delete the checked assets, or the one picked; refused while something uses one");
                        delete =
                            ui.add_enabled(doomed > 0, Button::new(tf("Delete {}", &[&doomed.to_string()]))).on_hover_text(tip).clicked();
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            close = ui.button(t("Close")).clicked();
                        });
                    });
                });
            });
        if let Some((kind, name)) = edit {
            self.edit_attribute(kind, name);
            return;
        }
        if let Some(category) = create {
            self.new_type(category);
            return;
        }
        if pens {
            self.open_pens();
            return;
        }
        if layers {
            self.layer_settings();
            return;
        }
        if let Some((kind, name)) = jump {
            d.show_kind(kind, Some(name));
        }
        if delete {
            let p = if d.checked.is_empty() {
                let mut p = json!({});
                if let Some(n) = &d.picked {
                    p[d.kind()] = json!([n]);
                }
                p
            } else {
                d.chosen()
            };
            if p.as_object().is_some_and(|o| !o.is_empty()) {
                self.delete_assets(p, &mut d);
            }
        }
        if import {
            let existing = EXISTING[d.existing].0;
            let dialog = rfd::AsyncFileDialog::new().add_filter(t("OpenArchiStudio assets"), &[openarchistudio_core::files::ASSETS]);
            self.ask_file(ctx, dialog, false, move |app, path| {
                app.import_assets_from(&path, existing);
            });
        }
        if export_some || export_all {
            let chosen = if export_all { json!({}) } else { d.chosen() };
            let dialog = rfd::AsyncFileDialog::new()
                .add_filter(t("OpenArchiStudio assets"), &[openarchistudio_core::files::ASSETS])
                .set_file_name(format!("{}.{}", self.session.model.name, openarchistudio_core::files::ASSETS));
            self.ask_file(ctx, dialog, true, move |app, path| {
                app.export_assets_to(&path, chosen);
            });
        }
        if !(close || r.should_close()) {
            self.asset_manager = Some(d);
        }
    }
}

impl BimApp {
    fn edit_attribute(&mut self, kind: &str, name: String) {
        let model = &self.session.model;
        match kind {
            "materials" if model.materials.get(&name).is_some_and(|x| x.building.is_some()) => {
                self.constructions = Some(crate::constructions::Dialog::new(model).sampled(Some(&name)));
            }
            "materials" => {
                self.materials_dialog =
                    Some(crate::materials::MaterialsDialog::surfaces(model, self.favorites_path.as_ref()).sampled(model, Some(&name)));
            }
            "fill_patterns" => self.fill_patterns_dialog = Some(crate::fillpatterns::FillPatternsDialog::new(model).sampled(Some(&name))),
            "fill_types" => self.fill_patterns_dialog = Some(crate::fillpatterns::FillPatternsDialog::edit(model, &name, Vec::new())),
            "line_patterns" => self.line_styles_dialog = Some(crate::linestyles::LineStylesDialog::patterns(model).sampled(Some(&name))),
            "line_styles" => self.line_styles_dialog = Some(crate::linestyles::LineStylesDialog::new(model).sampled(Some(&name))),
            _ => {
                if let Some(category) = composite(kind) {
                    self.type_dialog = Some(crate::properties::TypeDialog::new(model, category, name, Vec::new(), self.show_units));
                }
            }
        }
    }
}

fn matches_row(m: &Model, kind: &str, row: &Value, q: &str, building: Option<bool>) -> bool {
    let name = row["name"].as_str().unwrap_or_default();
    let contains = |s: &str| s.to_lowercase().contains(q);
    let b = m.materials.get(name).and_then(|x| x.building.as_ref());
    if kind == "materials" && building.is_some_and(|wanted| wanted != b.is_some()) {
        return false;
    }
    q.is_empty()
        || contains(name)
        || row["label"].as_str().is_some_and(contains)
        || (kind == "materials" && b.is_some_and(|x| contains(&x.code) || contains(&x.finish) || contains(&x.classification)))
        || composite(kind).is_some_and(|c| m.type_layers(c, name).iter().any(|l| contains(&l.material)))
}

fn details(ui: &mut Ui, m: &Model, kind: &str, name: &str, jump: &mut Option<(&'static str, String)>) {
    let mut link = |ui: &mut Ui, kind: &'static str, n: &str, label: String| {
        if ui.link(label).clicked() {
            *jump = Some((kind, n.to_owned()));
        }
    };
    if let Some(c) = composite(kind) {
        let layers = m.type_layers(c, name);
        let total: f64 = layers.iter().map(|l| l.thickness).sum();
        ui.strong(tf(msg!("Total thickness · {} mm"), &[&total.to_string()]));
        for (i, l) in layers.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.monospace(format!("{:02}  {:>5} mm", i + 1, l.thickness));
                if l.material.is_empty() {
                    ui.label("—");
                } else {
                    link(ui, "materials", &l.material, l.material.clone());
                }
            });
        }
    } else if let Some(x) = m.materials.get(name).filter(|_| kind == "materials") {
        if let Some(b) = &x.building {
            ui.horizontal(|ui| {
                ui.label(&b.code);
                ui.label(t("Priority"));
                ui.add(egui::ProgressBar::new(f32::from(b.priority) / 999.).desired_width(120.).text(b.priority.to_string()));
            });
            ui.horizontal(|ui| {
                ui.label(t("Surface"));
                link(ui, "materials", &b.finish, b.finish.clone());
            });
        }
        for f in x.fills() {
            link(ui, "fill_patterns", f, f.clone());
        }
        for tx in x.pictures() {
            if let Some(pic) = m.images.get(&tx.image) {
                let [w, h] = tx.size;
                link(ui, "pictures", &tx.image, format!("{} · {w} × {h} mm", pic.name()));
            }
        }
    } else if kind == "line_styles"
        && let Some(p) = m.line_styles.get(name).and_then(|s| s.pattern.as_ref())
    {
        link(ui, "line_patterns", p, p.clone());
    } else if kind == "fill_types"
        && let Some(x) = m.region_types.get(name)
    {
        for p in [&x.foreground, &x.background].into_iter().flatten() {
            link(ui, "fill_patterns", p, p.clone());
        }
    }
}

fn swatch(ui: &mut Ui, m: &Model, kind: &str, name: &str, size: egui::Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let ink = ui.visuals().text_color();
    let color = |[r, g, b]: [u8; 3]| if [r, g, b] == [0, 0, 0] { ink } else { Color32::from_rgb(r, g, b) };
    match kind {
        "materials" => {
            if let Some(x) = m.materials.get(name) {
                crate::attributes::material_sample(ui, m, rect, x);
            }
        }
        "line_styles" | "line_patterns" => {
            let style = m.line_styles.get(name).filter(|_| kind == "line_styles");
            let pattern = match style {
                Some(s) => s.pattern.as_ref().and_then(|p| m.line_patterns.get(p)),
                None => m.line_patterns.get(name),
            };
            let segments = pattern.map_or(&[][..], |p| p.segments.as_slice());
            crate::linestyles::creator::paint_in(
                ui,
                segments,
                rect,
                if size.x < 80. { 1.8 } else { 4.5 },
                style.map_or(ink, |s| color(s.color)),
            );
        }
        "fill_patterns" | "fill_types" => {
            let typ = m.region_types.get(name).filter(|_| kind == "fill_types");
            let pattern = match typ {
                Some(t) => t.foreground.as_ref().and_then(|p| m.fill_patterns.get(p)),
                None => m.fill_patterns.get(name),
            };
            if let Some(p) = pattern {
                crate::fillpatterns::prepare_picture(ui, p, &m.images);
                crate::fillpatterns::paint_pattern(ui, rect, Some(p), typ.map_or(ink, |t| color(t.foreground_color)));
            }
        }
        "pictures" => {
            if let Some(pic) = m.images.get(name) {
                let (w, h) = pic.size();
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{w}×{h}"),
                    egui::FontId::proportional(8.),
                    pal().muted,
                );
            }
        }
        _ => {
            if let Some(c) = composite(kind) {
                crate::properties::type_sample(ui, rect, m, c, name);
            }
        }
    }
}
