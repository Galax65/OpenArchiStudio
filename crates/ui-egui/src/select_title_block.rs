//! Layout properties and drawing references shared by creation and editing.
mod drawing;
use crate::{P2, objects::section};
use bimcraft_core::model::{Element, Id, Model, PAPER_SIZES, SheetOrientation, paper};
use egui::{ComboBox, Context, Id as UiId, ScrollArea};
use serde_json::json;

use crate::lang::t;
use crate::popup::Modal;
use crate::{BimApp, Sheet};
use bimcraft_i18n::msg;

/// The dialog: for a new sheet (`sheet` none) or the sheet given, and the choice picked: `Family: Type`, or none for None.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SelectTitleBlock {
    pub(crate) sheet: Option<Id>,
    pub(crate) picked: Option<String>,
    number: String,
    name: String,
    size: String,
    portrait: bool,
    error: Option<String>,
    fit: bool,
    layout_combo: u32,
    drawing: Option<Id>,
    only_drawing: bool,
    placements: std::collections::BTreeMap<Id, drawing::Placement>,
    source_combos: std::collections::BTreeMap<Id, u32>,
}

/// Each type of each of the project's title block families, as `Family: Type`, in the order they are listed.
pub(crate) fn choices(m: &Model) -> Vec<String> {
    m.families.iter().filter(|(_, f)| f.is_title_block()).flat_map(|(n, f)| f.types.keys().map(move |t| format!("{n}: {t}"))).collect()
}
fn layout_combo(ui: &mut egui::Ui, m: &Model, view: Id, combo: &mut u32) {
    ComboBox::from_id_salt(("layout-combo", view))
        .width(190.)
        .selected_text(crate::project_layers::label(m, *combo))
        .show_ui(ui, |ui| {
            for (&key, c) in &m.project_layers.catalogue.combinations {
                ui.selectable_value(combo, key, t(&c.name));
            }
        })
        .response
        .on_hover_text(t(if m.sheet(view).is_some() {
            msg!("Layout layers affect all sheets. Each drawing uses its source view.")
        } else {
            msg!("Source view layers")
        }));
}
impl SelectTitleBlock {
    fn paper(&self) -> Option<P2> {
        let P2(w, h) = paper(&self.size)?;
        Some(if self.portrait { P2(h, w) } else { P2(w, h) })
    }
    fn sync_block(&mut self, m: &Model) {
        let Some((name, ty)) = self.picked.as_deref().and_then(|n| n.split_once(": ")) else { return };
        let Some(P2(w, h)) = m.families.get(name).and_then(|f| f.paper(ty)) else { return };
        self.portrait = w < h;
        self.size = PAPER_SIZES
            .iter()
            .find(|s| paper(s) == Some(P2(w.max(h), w.min(h))))
            .map_or_else(|| format!("{}x{}", w.max(h), w.min(h)), |s| s.to_string());
    }
}

impl BimApp {
    pub(crate) fn open_select_title_block(&mut self, sheet: Option<Id>) {
        let m = &self.session.model;
        let picked = match sheet {
            Some(id) => m.title_block_on(id).map(|(_, a)| format!("{}: {}", a.family, a.type_name)),
            None => Some(choices(m).into_iter().next().unwrap_or_default()),
        };
        let item = sheet.and_then(|id| m.sheet(id));
        let mut d = SelectTitleBlock {
            sheet,
            picked,
            number: item.map(|s| s.number.clone()).unwrap_or_default(),
            name: item.map(|s| s.name.clone()).unwrap_or_default(),
            size: item.map(|s| s.size.clone()).unwrap_or_else(|| m.standard().default_sheet_size().to_string()),
            portrait: item.is_some_and(|s| s.orientation == SheetOrientation::Portrait),
            error: None,
            fit: false,
            drawing: None,
            only_drawing: false,
            placements: Default::default(),
            layout_combo: m.project_layers.layout,
            source_combos: Default::default(),
        };
        d.sync_block(m);
        self.select_title_block = Some(d);
    }
    pub(crate) fn title_block_tool(&mut self) {
        match self.sheet {
            Sheet::Paper(id) => self.open_select_title_block(Some(id)),
            _ => self.status = crate::Status { text: t("Open a sheet to put a title block on it").into(), error: true },
        }
    }

    pub(crate) fn select_title_block_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.select_title_block.take() else { return };
        let m = self.session.model.clone();
        let all = choices(&m);
        let (mut ok, mut cancel, mut load) = (false, false, false);
        let title = if d.drawing.is_some() {
            t(msg!("Drawing Settings"))
        } else if d.sheet.is_some() {
            t(msg!("Layout Settings"))
        } else {
            t("New Sheet")
        };
        let r = Modal::new(UiId::new("select-title-block"), title).width(633.).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                if let Some(id) = d.drawing {
                    self.drawing_panel(ui, &mut d, id);
                    if let Some(err) = &d.error {
                        ui.colored_label(crate::pal().error, err);
                    }
                    return;
                }
                section(ui, msg!("Identification and format"), true, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(351.);
                            let old = (d.size.clone(), d.portrait);
                            egui::Grid::new("sheet-details").show(ui, |ui| {
                                for (label, text) in [(msg!("Layout ID"), &mut d.number), ("Name", &mut d.name)] {
                                    ui.label(t(label));
                                    ui.add(egui::TextEdit::singleline(text).hint_text(t("Automatic")).desired_width(229.));
                                    ui.end_row();
                                }
                                ui.label(t("Paper Size"));
                                ComboBox::from_id_salt("layout-format").selected_text(&d.size).show_ui(ui, |ui| {
                                    for &s in PAPER_SIZES {
                                        ui.selectable_value(&mut d.size, s.to_owned(), s);
                                    }
                                });
                                ui.end_row();
                                ui.label(t("Orientation"));
                                ui.horizontal(|ui| {
                                    ui.selectable_value(&mut d.portrait, false, t("Landscape"));
                                    ui.selectable_value(&mut d.portrait, true, t("Portrait"));
                                });
                                ui.end_row();
                            });
                            if old != (d.size.clone(), d.portrait) {
                                d.fit = true;
                                if let Some((name, _)) = d.picked.as_deref().and_then(|n| n.split_once(": "))
                                    && let Some(f) = m.families.get(name)
                                    && let Some(ty) = f.types.keys().find(|ty| f.paper(ty) == d.paper())
                                {
                                    d.picked = Some(format!("{name}: {ty}"));
                                    d.fit = false;
                                }
                            }
                            if d.fit && d.picked.is_some() {
                                ui.weak(t(msg!("Fit title block to paper")));
                            }
                        });
                        if let Some(P2(w, h)) = d.paper() {
                            ui.vertical(|ui| {
                                let (r, _) = ui.allocate_exact_size(egui::vec2(188., 112.), egui::Sense::hover());
                                let scale = (180. / w).min(108. / h);
                                let page = egui::Rect::from_center_size(r.center(), egui::vec2((w * scale) as f32, (h * scale) as f32));
                                let p = ui.painter();
                                p.rect_filled(page, 0., egui::Color32::WHITE);
                                let pen = egui::Stroke::new(1., egui::Color32::GRAY);
                                p.rect_stroke(page, 0., pen, egui::StrokeKind::Inside);
                                if d.picked.is_some() {
                                    p.rect_stroke(page.shrink(5.), 0., pen, egui::StrokeKind::Inside);
                                }
                                if let Some(id) = d.sheet {
                                    for key in m.on_sheet(id) {
                                        if let Some(Element::Viewport(v)) = m.elements.get(key)
                                            && m.layer_visible(id, key)
                                        {
                                            let point =
                                                egui::pos2(page.left() + (v.at.0 * scale) as f32, page.bottom() - (v.at.1 * scale) as f32);
                                            if page.contains(point) {
                                                p.circle_filled(point, 3., egui::Color32::from_rgb(0, 121, 186));
                                            }
                                        }
                                    }
                                }
                                ui.label(format!("{w:.1} × {h:.1} mm"));
                            });
                        }
                    });
                });
                section(ui, "Title Block", true, |ui| {
                    let old = d.picked.clone();
                    ScrollArea::vertical().id_salt("title-block-choices").max_height(139.).show(ui, |ui| {
                        if all.is_empty()
                            && d.sheet.is_none()
                            && ui.selectable_label(d.picked.as_deref() == Some(""), t("Default Title Block")).clicked()
                        {
                            d.picked = Some(String::new());
                        }
                        for c in &all {
                            if ui.selectable_label(!d.fit && d.picked.as_ref() == Some(c), c).clicked() {
                                d.picked = Some(c.clone());
                                d.sync_block(&m);
                                d.fit = false;
                            }
                        }
                        if ui.selectable_label(d.picked.is_none(), t("None")).clicked() {
                            d.picked = None;
                        }
                    });
                    if old != d.picked {
                        d.fit = false;
                    }
                    load = ui.button(t("Load…")).on_hover_text(t("Load Family: a title block family saved as a .bimf file")).clicked();
                });
                if let Some(id) = d.sheet {
                    section(ui, msg!("Drawings on layout"), true, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(t(msg!("Layout Book")));
                            layout_combo(ui, &m, id, &mut d.layout_combo);
                        });
                        ScrollArea::vertical().max_height(133.).show(ui, |ui| {
                            for key in m.on_sheet(id) {
                                if let Some(Element::Viewport(v)) = m.elements.get(key) {
                                    let name = m.view_name(v.view).unwrap_or("—");
                                    let source = m.elements.id(v.view);
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add_sized([165., 22.], egui::Button::new(name).truncate())
                                            .on_hover_text(t(msg!("Drawing Settings")))
                                            .clicked()
                                        {
                                            d.drawing = Some(key);
                                        }
                                        let (scale, angle) = d.placements.get(&key).map_or((v.scale, v.angle), |q| (q.scale, q.angle));
                                        ui.label(format!("1:{scale:.0}  {angle:.0}°"));
                                        if let Some(src) = source
                                            && bimcraft_core::graphics::graphics_of(&m, src).is_some()
                                        {
                                            let key = d.source_combos.entry(src).or_insert_with(|| m.layer_combination(src));
                                            layout_combo(ui, &m, src, key);
                                        }
                                        if !m.layer_visible(id, key) {
                                            ui.weak(t("Hidden"));
                                        }
                                    });
                                }
                            }
                        });
                    });
                }
                if let Some(err) = &d.error {
                    ui.colored_label(crate::pal().error, err);
                }
            });
            crate::popup::footer(ui, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ok = ui.add_sized([90., 24.], egui::Button::new(t("OK"))).clicked();
                    cancel = ui.add_sized([90., 24.], egui::Button::new(t("Cancel"))).clicked();
                    if d.drawing.is_some() && !d.only_drawing && ui.button(t(msg!("Back to layout"))).clicked() {
                        d.drawing = None;
                    }
                });
            });
        });
        if cancel || r.should_close() {
            return;
        }
        if load {
            let dialog = rfd::AsyncFileDialog::new().add_filter(t("BIMCraft family"), &bimcraft_core::files::FAMILIES);
            self.ask_file(ctx, dialog, false, |app, path| app.load_family_file(&path));
        }
        if ok {
            let which = match &d.picked {
                None => json!("none"),
                Some(c) if c.is_empty() => serde_json::Value::Null,
                Some(c) if d.fit => json!(c.split_once(": ").map_or(c.as_str(), |(f, _)| f)),
                Some(c) => json!(c),
            };
            let mut p = json!({"size":d.size,"orientation":if d.portrait{"portrait"}else{"landscape"}});
            if !d.number.trim().is_empty() {
                p["number"] = json!(d.number.trim());
            }
            if !d.name.trim().is_empty() {
                p["name"] = json!(d.name.trim());
            }
            if let Some(id) = d.sheet {
                p["id"] = json!(id);
                let mut cmds = Vec::new();
                if !d.only_drawing {
                    cmds.push(("modify", p));
                }
                for (&key, item) in &d.placements {
                    item.commands(key, self, &mut cmds);
                }
                let old = m.title_block_on(id).map(|(_, a)| format!("{}: {}", a.family, a.type_name));
                if !d.only_drawing && (old != d.picked || d.fit) {
                    cmds.push(("title_block", json!({"sheet":id,"type":which,"fit":d.fit})));
                }
                for (&view, &key) in d.source_combos.iter().chain(std::iter::once((&id, &d.layout_combo))) {
                    if key != m.layer_combination(view) {
                        cmds.push(("layers", json!({"view":view,"combination":key})));
                    }
                }
                if cmds.is_empty() {
                    return;
                }
                match self.exec_batch(title, &cmds) {
                    Ok(_) => {
                        self.keep_visible_selection();
                        return;
                    }
                    Err(e) => d.error = Some(e),
                }
            } else {
                p["title_block"] = which;
                match self.exec("sheet", &p) {
                    Ok(made) => {
                        if let Some(id) = made["id"].as_u64() {
                            self.open_sheet(Sheet::Paper(id));
                            return;
                        }
                    }
                    Err(e) => d.error = Some(e),
                }
            }
        }
        self.select_title_block = Some(d);
    }
}
