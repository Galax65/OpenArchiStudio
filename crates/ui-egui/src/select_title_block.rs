//! Layout properties and drawing references shared by creation and editing.
mod drawing;
mod picture;
mod view;
use crate::{
    P2,
    objects::{controls, section},
};
use egui::{ComboBox, Context, Id as UiId, ScrollArea};
use openarchistudio_core::model::{Element, Id, Model, PAPER_SIZES, SheetOrientation, paper};
use serde_json::json;

use crate::lang::t;
use crate::popup::Modal;
use crate::{BimApp, Sheet};
use openarchistudio_i18n::msg;

/// The dialog: for a new sheet (`sheet` none) or the sheet given, and the choice picked: `Object: Type`, or none for None.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SelectTitleBlock {
    pub(crate) sheet: Option<Id>,
    pub(crate) picked: Option<String>,
    /// Some("") creates a master, Some(name) edits it.
    editor: Option<String>,
    master: Option<String>,
    pub(crate) subset: Option<openarchistudio_core::ids::Guid>,
    number: String,
    name: String,
    size: String,
    dimensions: Option<[String; 2]>,
    info: openarchistudio_core::browser::layouts::Info,
    settings: openarchistudio_core::browser::layouts::Settings,
    portrait: bool,
    error: Option<String>,
    fit: bool,
    layout_combo: u32,
    drawing: Option<Id>,
    only_drawing: bool,
    source: Option<openarchistudio_core::ids::Guid>,
    projection: Option<(serde_json::Value, Vec<Id>, openarchistudio_core::graphics::Sun)>,
    view_edits: std::collections::BTreeMap<Id, view::Edit>,
    pictures: std::collections::BTreeMap<Id, picture::Picture>,
    placements: std::collections::BTreeMap<Id, drawing::Placement>,
    source_combos: std::collections::BTreeMap<Id, u32>,
    graphic_sets: std::collections::BTreeMap<Id, Option<u32>>,
    renovation_sets: std::collections::BTreeMap<Id, Option<String>>,
    pen_sets: std::collections::BTreeMap<Id, u32>,
}

/// Each type of each of the project's title block objects, as `Object: Type`, in the order they are listed.
fn caption(ui: &mut egui::Ui, width: f32, text: &str) -> egui::Rect {
    let (r, response) = ui.allocate_exact_size(egui::vec2(width, 22.), egui::Sense::hover());
    ui.painter_at(r).text(
        r.left_center() + egui::vec2(2., 0.),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(13.),
        ui.visuals().text_color(),
    );
    response.on_hover_text(text);
    r
}
fn field(ui: &mut egui::Ui, name: &str, text: &str) {
    ui.horizontal(|ui| {
        caption(ui, 144., t(name));
        let r = caption(ui, ui.available_width() - 3., text);
        ui.painter().line_segment([r.left_bottom(), r.right_bottom()], egui::Stroke::new(1., crate::pal().border.gamma_multiply(0.65)));
    });
}
fn visible(m: &Model, d: &SelectTitleBlock, id: Id) -> bool {
    let layer = d
        .placements
        .get(&id)
        .and_then(|v| v.layer)
        .or_else(|| d.pictures.get(&id).and_then(|v| v.layer))
        .unwrap_or_else(|| m.project_layer(id));
    m.project_layers.catalogue.combinations.get(&d.layout_combo).is_none_or(|c| !c.hidden.contains(&layer))
}
pub(crate) fn choices(m: &Model) -> Vec<String> {
    m.objects.iter().filter(|(_, f)| f.is_title_block()).flat_map(|(n, f)| f.types.keys().map(move |t| format!("{n}: {t}"))).collect()
}
fn layout_combo(ui: &mut egui::Ui, m: &Model, view: Id, combo: &mut u32) {
    ComboBox::from_id_salt(("layout-combo", view))
        .width(ui.available_width().clamp(110., 260.))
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
    pub(crate) fn choose_master(&mut self, model: &Model, name: &str) {
        let Some(master) = model.browser.masters.get(name) else {
            return;
        };
        self.master = Some(name.to_owned());
        self.size = master.size.clone();
        self.settings = master.settings.clone();
        self.portrait = master.orientation == SheetOrientation::Portrait;
        self.dimensions = self
            .paper()
            .filter(|_| openarchistudio_core::model::named_paper(&self.size).is_none())
            .map(|P2(w, h)| [w.to_string(), h.to_string()]);
        self.picked = master.title_block.clone();
        self.fit = self.picked.as_ref().is_some_and(|s| !s.is_empty() && !s.contains(": "));
    }
    fn paper(&self) -> Option<P2> {
        let P2(w, h) = paper(&self.size)?;
        Some(if self.portrait { P2(h, w) } else { P2(w, h) })
    }
    fn sync_block(&mut self, m: &Model) {
        let Some((name, ty)) = self.picked.as_deref().and_then(|n| n.split_once(": ")) else { return };
        let Some(P2(w, h)) = m.objects.get(name).and_then(|f| f.paper(ty)) else { return };
        self.portrait = w < h;
        self.size = PAPER_SIZES
            .iter()
            .find(|s| paper(s) == Some(P2(w.max(h), w.min(h))))
            .map_or_else(|| format!("{}x{}", w.max(h), w.min(h)), |s| s.to_string());
    }
}

impl BimApp {
    pub(crate) fn edit_master(&mut self, name: Option<&str>) {
        self.open_select_title_block(None);
        if let Some(d) = self.select_title_block.as_mut() {
            d.editor = Some(name.unwrap_or_default().into());
            d.master = None;
            d.settings = Default::default();
            if name.is_none() {
                d.picked = Some(String::new());
            }
            if let Some(name) = name {
                d.name = name.to_owned();
                d.choose_master(&self.session.model, name);
                d.master = None;
            }
        }
    }

    pub(crate) fn duplicate_master(&mut self, name: &str) {
        self.edit_master(Some(name));
        if let Some(d) = self.select_title_block.as_mut() {
            d.editor = Some(String::new());
            d.settings.default_master = false;
            d.name =
                (2..).map(|i| format!("{name} ({i})")).find(|n| !self.session.model.browser.masters.contains_key(n)).unwrap_or_default();
        }
    }

    pub(crate) fn open_select_title_block(&mut self, sheet: Option<Id>) {
        let m = &self.session.model;
        let picked = match sheet {
            Some(id) => m.title_block_on(id).map(|(_, a)| format!("{}: {}", a.object, a.type_name)),
            None => Some(choices(m).into_iter().next().unwrap_or_default()),
        };
        let item = sheet.and_then(|id| m.sheet(id));
        let mut d = SelectTitleBlock {
            sheet,
            editor: None,
            master: item.and_then(|s| s.master.clone()),
            subset: sheet.and_then(|id| {
                m.browser
                    .folders(openarchistudio_core::browser::Tree::Sheets)
                    .into_iter()
                    .find(|f| f.items.contains(&openarchistudio_core::browser::Item::View(m.guid(id))))
                    .map(|f| f.guid)
            }),
            picked,
            number: item.map(|s| s.number.clone()).unwrap_or_default(),
            name: item.map(|s| s.name.clone()).unwrap_or_default(),
            size: item.map(|s| s.size.clone()).unwrap_or_else(|| m.standard().default_sheet_size().to_string()),
            portrait: item.is_some_and(|s| s.orientation == SheetOrientation::Portrait),
            dimensions: None,
            settings: Default::default(),
            info: item
                .and_then(|s| s.info.as_deref())
                .cloned()
                .unwrap_or_else(|| openarchistudio_core::browser::layouts::Info { automatic: sheet.is_none(), ..Default::default() }),
            error: None,
            fit: false,
            drawing: None,
            only_drawing: false,
            source: None,
            projection: None,
            view_edits: Default::default(),
            pictures: Default::default(),
            placements: Default::default(),
            layout_combo: m.project_layers.layout,
            source_combos: Default::default(),
            graphic_sets: Default::default(),
            renovation_sets: Default::default(),
            pen_sets: Default::default(),
        };
        if sheet.is_none() {
            d.sync_block(m);
            if let Some((name, _)) = m.browser.masters.iter().find(|(_, v)| v.settings.default_master) {
                d.choose_master(m, name);
            }
        } else if let Some(name) = d.master.clone() {
            d.choose_master(m, &name);
        }
        if openarchistudio_core::model::named_paper(&d.size).is_none()
            && let Some(P2(w, h)) = d.paper()
        {
            d.dimensions = Some([w.to_string(), h.to_string()]);
        }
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
        let document = matches!(d.source.and_then(|key|m.elements.get(key)),Some(Element::View3D(v)) if v.document.is_some());
        if document && d.projection.is_none() {
            d.projection = self.projection_from_window();
        }
        let title = if document {
            t(msg!("3D Document Settings"))
        } else if d.source.is_some() {
            t(msg!("View Settings"))
        } else if d.drawing.is_some() {
            t(msg!("Drawing Settings"))
        } else if let Some(name) = &d.editor {
            if name.is_empty() { t(msg!("New master layout")) } else { t(msg!("Master layout settings")) }
        } else if d.sheet.is_some() {
            t(msg!("Layout Settings"))
        } else {
            t(msg!("New layout"))
        };
        let width = if document { 608. } else { 536. };
        let r = Modal::new(UiId::new(("select-title-block", d.editor.is_some())), title).width(width).show(ctx, |ui| {
            crate::popup::body_salted(ui, (d.drawing, d.source), |ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                ui.visuals_mut().widgets.inactive.corner_radius = egui::CornerRadius::same(1);
                ui.visuals_mut().widgets.noninteractive.corner_radius = egui::CornerRadius::same(1);
                if let Some(key) = d.source {
                    d.view_panel(ui, &m, key);
                    if let Some(err) = &d.error {
                        ui.colored_label(crate::pal().error, err);
                    }
                    return;
                }
                if let Some(id) = d.drawing {
                    self.drawing_panel(ui, &mut d, id);
                    if let Some(err) = &d.error {
                        ui.colored_label(crate::pal().error, err);
                    }
                    return;
                }
                section(ui, if d.editor.is_some() { msg!("Name and size") } else { msg!("Identification and format") }, true, |ui| {
                    if d.editor.is_none() {
                        d.identification(ui);
                        ui.horizontal(|ui| {
                            caption(ui, 144., t(msg!("Master Layout")));
                            ComboBox::from_id_salt("layout-master")
                                .width(272.)
                                .selected_text(d.master.as_deref().unwrap_or(t("None")))
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut d.master, None, t("None"));
                                    for name in m.browser.masters.keys() {
                                        if ui.selectable_label(d.master.as_ref() == Some(name), name).clicked() {
                                            d.choose_master(&m, name);
                                        }
                                    }
                                });
                        });
                        let folders = m.browser.folders(openarchistudio_core::browser::Tree::Sheets);
                        if !folders.is_empty() {
                            ui.horizontal(|ui| {
                                caption(ui, 144., t(msg!("Subset")));
                                let current =
                                    folders.iter().find(|f| Some(f.guid) == d.subset).map_or(t(msg!("Layout Book")), |f| f.name.as_str());
                                ComboBox::from_id_salt("layout-subset").width(272.).selected_text(current).show_ui(ui, |ui| {
                                    ui.selectable_value(&mut d.subset, None, t(msg!("Layout Book")));
                                    for f in &folders {
                                        let mut names = Vec::new();
                                        if let Some((tree, path)) = m.browser.find(f.guid) {
                                            for i in 1..=path.len() {
                                                if let Some(parent) = m.browser.at(tree, &path[..i]) {
                                                    names.push(parent.name.as_str());
                                                }
                                            }
                                        }
                                        ui.selectable_value(&mut d.subset, Some(f.guid), names.join(" / "));
                                    }
                                });
                            });
                        }
                    }
                    if d.editor.is_some() {
                        ui.horizontal(|ui| {
                            caption(ui, 114., t("Name"));
                            ui.add(egui::TextEdit::singleline(&mut d.name).desired_width(325.).hint_text(t(msg!("Master Layout"))));
                        });
                        ui.separator();
                    }
                    if d.master.is_none() {
                        d.paper_fields(ui, &m);
                    }
                    if d.fit && d.picked.is_some() {
                        ui.weak(t(msg!("Fit title block to paper")));
                    }
                    if let Some(P2(w, h)) = d.paper() {
                        field(ui, "Size", &format!("{w:.1} × {h:.1} {}", t("mm")));
                    }
                });
                if d.master.is_none() {
                    section(ui, "Title Block", true, |ui| {
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(253.);
                                let old = d.picked.clone();
                                controls::well().show(ui, |ui| {
                                    ui.set_width(245.);
                                    ScrollArea::vertical().id_salt("title-block-choices").auto_shrink([false, false]).max_height(76.).show(
                                        ui,
                                        |ui| {
                                            if (d.sheet.is_none() || d.picked.as_deref() == Some(""))
                                                && ui.selectable_label(d.picked.as_deref() == Some(""), t("Default Title Block")).clicked()
                                            {
                                                d.picked = Some(String::new());
                                            }
                                            for c in &all {
                                                if ui.selectable_label(!d.fit && d.picked.as_ref() == Some(c), c).clicked() {
                                                    d.picked = Some(c.clone());
                                                    d.fit = c.split_once(": ").and_then(|(name, ty)| m.objects.get(name)?.paper(ty))
                                                        != d.paper();
                                                }
                                            }
                                            if ui.selectable_label(d.picked.is_none(), t("None")).clicked() {
                                                d.picked = None;
                                            }
                                        },
                                    );
                                });
                                if old != d.picked {
                                    d.master = None;
                                    if d.picked.as_ref().is_none_or(|v| v.is_empty()) {
                                        d.fit = false;
                                    }
                                }
                                load = ui.button(t("Load…")).on_hover_text(t(msg!("Load a title block from the library"))).clicked();
                            });
                            if let Some(P2(w, h)) = d.paper() {
                                let (r, _) = ui.allocate_exact_size(egui::vec2(161., 110.), egui::Sense::hover());
                                let scale = (156. / w).min(103. / h);
                                let page = egui::Rect::from_center_size(r.center(), egui::vec2((w * scale) as f32, (h * scale) as f32));
                                let p = ui.painter();
                                p.rect_filled(page, 0., egui::Color32::WHITE);
                                let pen = egui::Stroke::new(1., egui::Color32::GRAY);
                                p.rect_stroke(page, 0., pen, egui::StrokeKind::Inside);
                                if d.settings.valid(P2(w, h)) {
                                    let [l, b, right, top] = d.settings.area(P2(w, h));
                                    let pt = |x: f64, y: f64| page.left_bottom() + egui::vec2((x * scale) as f32, (-y * scale) as f32);
                                    let area = egui::Rect::from_two_pos(pt(l, b), pt(right, top));
                                    p.rect_stroke(area, 0., egui::Stroke::new(1., crate::pal().accent), egui::StrokeKind::Inside);
                                    if d.picked.is_some() {
                                        let size =
                                            egui::vec2(area.width().min((180. * scale) as f32), area.height().min((50. * scale) as f32));
                                        p.rect_stroke(
                                            egui::Rect::from_min_size(area.right_bottom() - size, size),
                                            0.,
                                            pen,
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                }
                                if let Some(id) = d.sheet {
                                    for key in m.on_sheet(id) {
                                        if let Some(Element::Viewport(v)) = m.elements.get(key)
                                            && visible(&m, &d, key)
                                        {
                                            let point =
                                                egui::pos2(page.left() + (v.at.0 * scale) as f32, page.bottom() - (v.at.1 * scale) as f32);
                                            if page.contains(point) {
                                                p.circle_filled(point, 3., egui::Color32::from_rgb(0, 121, 186));
                                            }
                                        }
                                    }
                                }
                            }
                        });
                    });
                }
                d.extra(ui, &m);
                if let Some(id) = d.sheet {
                    section(ui, msg!("Drawings on layout"), true, |ui| {
                        ui.horizontal(|ui| {
                            caption(ui, 144., t(msg!("Layout Book")));
                            layout_combo(ui, &m, id, &mut d.layout_combo);
                        });
                        controls::well().show(ui, |ui| {
                            ui.set_width(427.);
                            ui.spacing_mut().item_spacing = egui::vec2(4., 1.);
                            ui.horizontal(|ui| {
                                for (label, width) in
                                    [("Drawing", 131.), ("Scale", 64.), (msg!("Rotation"), 62.), (msg!("Layer Combination"), 150.)]
                                {
                                    ui.add_sized([width, 21.], egui::Label::new(egui::RichText::new(t(label)).strong()).truncate())
                                        .on_hover_text(t(label));
                                }
                            });
                            ui.separator();
                            ScrollArea::vertical().id_salt("drawing-list").max_height(102.).auto_shrink([false, false]).show(ui, |ui| {
                                for key in m.on_sheet(id) {
                                    if let Some(Element::Image(original)) = m.elements.get(key) {
                                        let im = d.pictures.get(&key).map_or(original, |x| &x.image);
                                        let name = m.images.get(&im.picture).map_or("—", |a| a.name());
                                        ui.push_id(key, |ui| {
                                            ui.horizontal(|ui| {
                                                if ui
                                                    .add_sized([130., 23.], egui::Button::new(name).frame(false).truncate())
                                                    .on_hover_text(name)
                                                    .clicked()
                                                {
                                                    d.drawing = Some(key);
                                                }
                                                for (text, width) in
                                                    [(format!("{:.1} mm", im.width), 64.), (format!("{:.1}°", im.angle), 62.)]
                                                {
                                                    ui.add_sized([width, 22.], egui::Label::new(text).truncate());
                                                }
                                                ui.label(if im.page.is_some() { "PDF" } else { t("Image") });
                                            })
                                        });
                                        continue;
                                    }
                                    let Some(Element::Viewport(v)) = m.elements.get(key) else { continue };
                                    let name = m.view_name(v.view).unwrap_or("—");
                                    let shown = visible(&m, &d, key);
                                    ui.push_id(key, |ui| {
                                        ui.horizontal(|ui| {
                                            let link = egui::Button::new(if shown {
                                                name.to_owned()
                                            } else {
                                                format!("{} · {name}", t("Hidden"))
                                            })
                                            .frame(false)
                                            .truncate();
                                            if ui
                                                .add_sized([130., 23.], link)
                                                .on_hover_text(format!("{} · {name}", t(msg!("Drawing Settings"))))
                                                .clicked()
                                            {
                                                d.drawing = Some(key);
                                            }
                                            let (scale, angle) = d.placements.get(&key).map_or((v.scale, v.angle), |q| (q.scale, q.angle));
                                            for (text, width) in [(format!("1:{scale:.0}"), 64.), (format!("{angle:.0}°"), 62.)] {
                                                ui.add_sized([width, 22.], egui::Label::new(text));
                                            }
                                            if let Some(src) = m.elements.id(v.view)
                                                && openarchistudio_core::graphics::graphics_of(&m, src).is_some()
                                            {
                                                let combo = d.source_combos.entry(src).or_insert_with(|| m.layer_combination(src));
                                                layout_combo(ui, &m, src, combo);
                                            } else {
                                                ui.label("—");
                                            }
                                        })
                                    });
                                }
                            });
                        });
                    });
                    section(ui, msg!("Layout summary"), true, |ui| {
                        controls::well().show(ui, |ui| {
                            ui.set_width(427.);
                            ui.spacing_mut().item_spacing.y = 0.;
                            let keys = m
                                .on_sheet(id)
                                .into_iter()
                                .filter(|&k| matches!(m.elements.get(k), Some(Element::Viewport(_) | Element::Image(_))))
                                .collect::<Vec<_>>();
                            field(ui, msg!("Drawings on layout"), &keys.len().to_string());
                            field(ui, msg!("Hidden drawings"), &keys.iter().filter(|&&key| !visible(&m, &d, key)).count().to_string());
                            field(ui, "Title Block", d.picked.as_deref().unwrap_or(t("None")));
                        });
                    });
                }
                if let Some(err) = &d.error {
                    ui.colored_label(crate::pal().error, err);
                }
            });
            crate::popup::footer(ui, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let valid = d.source.is_some()
                        || d.paper().is_some_and(|paper| d.editor.is_none() || (!d.name.trim().is_empty() && d.settings.valid(paper)));
                    ok = ui.add_enabled(valid, egui::Button::new(t("OK")).min_size(egui::vec2(90., 24.))).clicked();
                    cancel = ui.add_sized([90., 24.], egui::Button::new(t("Cancel"))).clicked();
                    if d.source.is_some() && d.drawing.is_some() && ui.button(t(msg!("Back to drawing"))).clicked() {
                        d.source = None;
                    }
                    if d.source.is_none() && d.drawing.is_some() && !d.only_drawing && ui.button(t(msg!("Back to layout"))).clicked() {
                        d.drawing = None;
                    }
                });
            });
        });
        if cancel || r.should_close() {
            return;
        }
        if load {
            let dialog = rfd::AsyncFileDialog::new().add_filter(t("Title Block"), &openarchistudio_core::files::OBJECT_SOURCES);
            self.ask_file(ctx, dialog, false, |app, path| app.load_object_file(&path));
        }
        if ok && d.source.is_some() && d.sheet.is_none() {
            let mut commands = Vec::new();
            d.view_commands(&m, &mut commands);
            if !commands.is_empty()
                && let Err(e) = self.exec_batch(title, &commands)
            {
                d.error = Some(e);
                self.select_title_block = Some(d);
            }
            return;
        }
        if ok {
            let which = match &d.picked {
                None => json!("none"),
                Some(c) if c.is_empty() => serde_json::Value::Null,
                Some(c) if d.fit => json!(c.split_once(": ").map_or(c.as_str(), |(f, _)| f)),
                Some(c) => json!(c),
            };
            let mut p = json!({"size":d.size,"orientation":if d.portrait{"portrait"}else{"landscape"}});
            if let Some(previous) = &d.editor {
                let block = if d.picked.is_none() {
                    serde_json::Value::Null
                } else if which.is_null() {
                    json!("")
                } else {
                    which
                };
                p["title_block"] = block;
                p["settings"] = json!(d.settings);
                let mut cmd = json!({"name":d.name.trim(),"definition":p});
                if !previous.is_empty() {
                    cmd["previous"] = json!(previous);
                }
                match self.exec("master_layout", &cmd) {
                    Ok(_) => return,
                    Err(e) => {
                        d.error = Some(e);
                        self.select_title_block = Some(d);
                        return;
                    }
                }
            }
            d.info.values.retain(|_, v| !v.is_empty());
            if !d.info.automatic && !d.number.trim().is_empty() {
                p["number"] = json!(d.number.trim());
            }
            if !d.name.trim().is_empty() {
                p["name"] = json!(d.name.trim());
            }
            if let Some(id) = d.sheet {
                p["id"] = json!(id);
                let mut cmds = Vec::new();
                if !d.only_drawing {
                    if d.master.is_some()
                        && let Some(fields) = p.as_object_mut()
                    {
                        fields.remove("size");
                        fields.remove("orientation");
                    }
                    if p.as_object().is_some_and(|fields| fields.len() > 1) {
                        cmds.push(("modify", p));
                    }
                }
                for (&key, item) in &d.placements {
                    item.commands(key, self, &mut cmds);
                }
                for (&key, item) in &d.pictures {
                    item.commands(key, self, &mut cmds);
                }
                d.view_commands(&m, &mut cmds);
                let old = m.title_block_on(id).map(|(_, a)| format!("{}: {}", a.object, a.type_name));
                let master = m.sheet(id).and_then(|s| s.master.as_ref());
                if !d.only_drawing && master != d.master.as_ref() {
                    cmds.push(("master_layout", json!({"name":d.master.as_deref().unwrap_or_default(),"sheets":[id]})));
                }
                let folder = m
                    .browser
                    .folders(openarchistudio_core::browser::Tree::Sheets)
                    .into_iter()
                    .find(|f| f.items.contains(&openarchistudio_core::browser::Item::View(m.guid(id))))
                    .map(|f| f.guid);
                if !d.only_drawing && folder != d.subset {
                    cmds.push(("browser_move", json!({"tree":"sheets","to":d.subset,"views":[m.guid(id)]})));
                }
                if !d.only_drawing && d.master.is_none() && (old != d.picked || d.fit) {
                    cmds.push(("title_block", json!({"sheet":id,"type":which,"fit":d.fit})));
                }
                if !d.only_drawing && m.sheet(id).and_then(|s| s.info.as_deref()).cloned().unwrap_or_default() != d.info {
                    cmds.push(("layout_settings", json!({"sheet":id,"info":d.info})));
                }
                if d.layout_combo != m.layer_combination(id) {
                    cmds.push(("layers", json!({"view":id,"combination":d.layout_combo})));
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
                p["info"] = json!(d.info);
                if let Some(master) = &d.master {
                    p["master"] = json!(master);
                }
                if let Some(subset) = d.subset {
                    p["subset"] = json!(subset);
                }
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

impl SelectTitleBlock {
    fn paper_fields(&mut self, ui: &mut egui::Ui, m: &Model) {
        let old = (self.size.clone(), self.portrait);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(275.);
                ui.label(t("Paper Size"));
                ComboBox::from_id_salt("layout-format")
                    .width(268.)
                    .selected_text(if self.dimensions.is_some() { t("Custom") } else { self.size.as_str() })
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(self.dimensions.is_some(), t("Custom")).clicked()
                            && let Some(P2(w, h)) = self.paper()
                        {
                            self.dimensions = Some([w.to_string(), h.to_string()]);
                        }
                        for &s in PAPER_SIZES {
                            if ui.selectable_label(self.dimensions.is_none() && self.size == s, s).clicked() {
                                self.size = s.into();
                                self.dimensions = None;
                            }
                        }
                    });
                let mut dimensions = self.dimensions.clone().unwrap_or_else(|| {
                    let P2(w, h) = self.paper().unwrap_or(P2(420., 297.));
                    [w.to_string(), h.to_string()]
                });
                ui.horizontal(|ui| {
                    ui.label("↔");
                    let a = ui.add(egui::TextEdit::singleline(&mut dimensions[0]).desired_width(80.)).on_hover_text(t("Width"));
                    ui.label("↕");
                    let b = ui.add(egui::TextEdit::singleline(&mut dimensions[1]).desired_width(80.)).on_hover_text(t("Height"));
                    ui.label(t("mm"));
                    if a.changed() || b.changed() {
                        self.dimensions = Some(dimensions.clone());
                        let read = |s: &str| s.trim().replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite());
                        if let (Some(w), Some(h)) = (read(&dimensions[0]), read(&dimensions[1])) {
                            self.size = format!("{}x{}", w.max(h), w.min(h));
                            self.portrait = w < h;
                        } else {
                            self.size.clear();
                        }
                    }
                });
                let was = self.portrait;
                ui.radio_value(&mut self.portrait, true, t("Portrait"));
                ui.radio_value(&mut self.portrait, false, t("Landscape"));
                if was != self.portrait
                    && let Some(sides) = &mut self.dimensions
                {
                    sides.swap(0, 1);
                }
            });
            if self.editor.is_some() {
                ui.add_space(10.);
                ui.vertical(|ui| {
                    ui.label(t(msg!("Page margins")));
                    egui::Grid::new("master-margins").min_col_width(20.).spacing(egui::vec2(6., 4.)).show(ui, |ui| {
                        for (label, value) in
                            [msg!("Top"), msg!("Bottom"), msg!("Left"), msg!("Right")].into_iter().zip(&mut self.settings.margins)
                        {
                            ui.label(t(label));
                            ui.add(egui::DragValue::new(value).speed(0.25).fixed_decimals(2).range(0.0..=10000.));
                            ui.label(t("mm"));
                            ui.end_row();
                        }
                    });
                });
            }
        });
        if old != (self.size.clone(), self.portrait) {
            self.master = None;
            self.fit = true;
            if let Some((name, _)) = self.picked.as_deref().and_then(|n| n.split_once(": "))
                && let Some(f) = m.objects.get(name)
                && let Some(ty) = f.types.keys().find(|ty| f.paper(ty) == self.paper())
            {
                self.picked = Some(format!("{name}: {ty}"));
                self.fit = false;
            }
        }
        let Some(paper) = self.paper() else {
            ui.colored_label(crate::pal().error, t(msg!("Enter a width and height from 20 to 10000 mm.")));
            return;
        };
        if self.editor.is_none() {
            return;
        }
        ui.separator();
        let [l, b, r, top] = self.settings.area(paper);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(270.);
                ui.label(t(msg!("Print area")));
                if self.settings.valid(paper) {
                    ui.strong(format!("{:.2} × {:.2} {}", r - l, top - b, t("mm")));
                } else {
                    ui.colored_label(crate::pal().error, t(msg!("Margins exceed the paper size.")));
                }
            });
            ui.label(t(msg!("Anchor point")));
            let (rect, response) = ui.allocate_exact_size(egui::vec2(61., 58.), egui::Sense::click());
            let frame = rect.shrink(8.);
            ui.painter().rect_stroke(frame, 0., egui::Stroke::new(1., crate::pal().border), egui::StrokeKind::Inside);
            for k in 0u8..9 {
                let p = frame.min + egui::vec2(f32::from(k % 3) * frame.width() * 0.5, f32::from(k / 3) * frame.height() * 0.5);
                if response.clicked() && response.interact_pointer_pos().is_some_and(|q| q.distance(p) < 11.) {
                    self.settings.anchor = k;
                }
                if self.settings.anchor == k {
                    ui.painter().circle_filled(p, 7., crate::pal().select_fill);
                }
                ui.painter().circle_filled(p, 3.3, if self.settings.anchor == k { crate::pal().accent } else { crate::pal().text });
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t(msg!("Show master")));
            ui.radio_value(&mut self.settings.above, true, t(msg!("Above layout")));
            ui.radio_value(&mut self.settings.above, false, t(msg!("Below layout")));
        });
    }

    fn identification(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.info.excluded, t(msg!("Exclude from the ID sequence")));
        if self.info.excluded {
            self.info.automatic = false;
        }
        ui.add_enabled_ui(!self.info.excluded, |ui| {
            ui.radio_value(&mut self.info.automatic, true, t(msg!("Automatic ID from subset and book")));
        });
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.info.automatic, false, t(msg!("Custom ID")));
            ui.add_enabled(
                !self.info.automatic,
                egui::TextEdit::singleline(&mut self.number).desired_width(218.).hint_text(t("Automatic")),
            );
        });
        ui.horizontal(|ui| {
            caption(ui, 144., t(msg!("Layout name")));
            ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(272.));
        });
        if self.info.automatic {
            ui.weak(format!("{} · {}", t(msg!("Layout ID")), if self.number.is_empty() { t("Automatic") } else { &self.number }));
        }
    }

    fn extra(&mut self, ui: &mut egui::Ui, m: &Model) {
        if self.editor.is_some() {
            section(ui, msg!("Drawing placement"), true, |ui| {
                ui.radio_value(&mut self.settings.grid, false, t(msg!("Arrange new drawings automatically")));
                ui.radio_value(&mut self.settings.grid, true, t(msg!("Snap drawings to grid")));
                if self.settings.grid {
                    ui.horizontal(|ui| {
                        ui.label(t("Columns"));
                        ui.add(egui::DragValue::new(&mut self.settings.columns).range(1..=64));
                        ui.label(t("Rows"));
                        ui.add(egui::DragValue::new(&mut self.settings.rows).range(1..=64));
                    });
                } else {
                    ui.weak(t(msg!("New drawings use the available print area and avoid the title block.")));
                }
            });
            ui.checkbox(&mut self.settings.default_master, t(msg!("Use as default master layout")));
            return;
        }
        section(ui, msg!("Drawing IDs on this layout"), true, |ui| {
            ui.checkbox(&mut self.info.continued, t(msg!("Continue IDs from previous layout")));
            crate::layouts::sequence(ui, &mut self.info.drawings, "drawing-format");
        });
        let book = &m.browser.book;
        section(ui, msg!("Revision history"), true, |ui| {
            crate::layouts::history(
                ui,
                &mut self.info.revisions,
                "sheet-revisions",
                msg!("New change"),
                book.by_revision.then_some(&book.changes),
            );
            if !book.issues.is_empty() {
                ui.menu_button(t(msg!("Add from issue history")), |ui| {
                    for issue in &book.issues {
                        if ui.button(issue.join("  ")).clicked() {
                            if !self.info.revisions.contains(issue) {
                                self.info.revisions.push(issue.clone());
                            }
                            ui.close();
                        }
                    }
                });
            }
        });
        section(ui, msg!("Layout information"), true, |ui| {
            egui::ScrollArea::vertical().id_salt("layout-fields").max_height(164.).show(ui, |ui| {
                for field in crate::layouts::fields(book) {
                    ui.horizontal(|ui| {
                        caption(ui, 145., t(&field));
                        ui.add(
                            egui::TextEdit::singleline(self.info.values.entry(field).or_default()).desired_width(ui.available_width() - 8.),
                        );
                    });
                }
            });
        });
    }
}
