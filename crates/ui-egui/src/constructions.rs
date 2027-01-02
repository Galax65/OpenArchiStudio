//! Editable project constructions. Renames, deletes and property changes share one undo step.
use crate::{BimApp, lang::t, objects::section, popup, renames, style::pal};
use egui::{Align, Button, Color32, Context, DragValue, Grid, Id, Layout, RichText, ScrollArea, Sense, Slider, TextEdit, Ui, vec2};
use openarchistudio_core::model::{BuildingMaterial, FillOrientation, Material, Model, Pattern};
use openarchistudio_i18n::msg;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, PartialEq)]
struct Item {
    was: Option<String>,
    name: String,
    info: BuildingMaterial,
    density: f64,
    /// Its cut's fill pattern, empty while the cut is one drawn in code, `cut`, or shows none.
    pattern: String,
    cut: Pattern,
    gone: bool,
}
impl Item {
    fn from(name: &str, m: &Material) -> Option<Self> {
        Some(Self {
            was: Some(name.into()),
            name: name.to_owned(),
            info: m.building.clone()?,
            density: m.density,
            pattern: m.cut_pattern.clone().unwrap_or_default(),
            cut: m.cut,
            gone: false,
        })
    }
}
pub(crate) struct Dialog {
    rows: Vec<Item>,
    held: BTreeMap<String, Material>,
    picked: usize,
    sort: i8,
    reveal: bool,
    search: String,
    /// The classification listed alone, empty for all of them.
    class: String,
    filter: String,
    surfaces: String,
    catalog: bool,
    error: Option<String>,
    /// Leave for the Materials window, where a material the project has is made a building material.
    materials: bool,
}

/// Whether a search for `query`, in lower case, finds a building material: by its name, its code or its classification.
pub(crate) fn found(name: &str, b: &BuildingMaterial, query: &str) -> bool {
    query.is_empty() || [name, &b.code, &b.classification].iter().any(|s| s.to_lowercase().contains(query))
}

/// A material's name in the list: without the code the catalogue ends it with, which the ID column beside it shows.
fn short_name(r: &Item) -> &str {
    let code = r.info.code.trim();
    let short = r.name.trim_end().strip_suffix(code).filter(|_| !code.is_empty()).and_then(|n| n.trim_end().strip_suffix('·'));
    short.map(str::trim_end).filter(|n| !n.is_empty()).unwrap_or(&r.name)
}

fn color(m: &Model, n: i16) -> Color32 {
    if n == 0 {
        return Color32::TRANSPARENT;
    }
    if n < 0 {
        return Color32::WHITE;
    }
    m.pen_sets
        .sets
        .get(&m.pen_sets.model)
        .and_then(|s| s.entry(n as u8))
        .map_or(Color32::BLACK, |p| Color32::from_rgb(p.rgb[0], p.rgb[1], p.rgb[2]))
}

fn sample(ui: &mut Ui, m: &Model, key: &str, width: f32, fg: i16, bg: i16) {
    if let Some(p) = m.fill_patterns.get(key) {
        crate::fillpatterns::prepare_picture(ui, p, &m.images);
    }
    crate::fillpatterns::swatch(ui, m.fill_patterns.get(key), width, color(m, fg), Some(color(m, bg)));
}

fn chip(ui: &mut Ui, m: &Model, name: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(19., 19.), Sense::hover());
    if let Some(s) = m.materials.get(name) {
        let [a, b, c] = s.color;
        ui.painter().rect_filled(r, 0., Color32::from_rgb(a, b, c));
    }
    ui.painter().rect_stroke(r, 0., ui.visuals().widgets.noninteractive.bg_stroke, egui::StrokeKind::Inside);
}

fn pen(ui: &mut Ui, m: &Model, n: &mut i16, bg: bool) {
    use crate::pen_palette::{TRANSPARENT, WINDOW, pen_field};
    let (name, others) = if bg { (msg!("Background pen"), &[WINDOW, TRANSPARENT][..]) } else { (msg!("Foreground pen"), &[][..]) };
    pen_field(ui, m.pens_of(m.pen_sets.model), t(name), None, n, others);
}

impl Dialog {
    pub(crate) fn sampled(mut self, name: Option<&String>) -> Self {
        if let Some(n) = name
            && let Some(i) = self.rows.iter().position(|r| &r.name == n)
        {
            self.picked = i;
            self.reveal = true;
        }
        self
    }
    pub(crate) fn new(m: &Model) -> Self {
        let rows = m.materials.iter().filter_map(|(n, x)| Item::from(n, x)).collect();
        Self {
            rows,
            picked: 0,
            sort: 1,
            reveal: false,
            held: m.materials.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            search: String::new(),
            class: String::new(),
            filter: String::new(),
            surfaces: String::new(),
            catalog: false,
            error: None,
            materials: false,
        }
    }

    fn add(&mut self, m: &Model, copy: bool) {
        let template = copy.then(|| self.rows.get(self.picked)).flatten().filter(|x| !x.gone);
        let mut row = if let Some(r) = template {
            r.clone()
        } else {
            let Some((finish, _)) = m.materials.iter().find(|(_, x)| x.building.is_none()) else {
                self.error = Some(t(msg!("Choose a surface")).into());
                return;
            };
            Item {
                was: None,
                name: t(msg!("New building material")).to_string(),
                density: 0.,
                gone: false,
                pattern: m
                    .fill_patterns
                    .iter()
                    .find(|(_, p)| p.usage.cut && p.is_solid() && p.opacity() == 255)
                    .map(|(k, _)| k.clone())
                    .unwrap_or_default(),
                cut: Pattern::None,
                info: BuildingMaterial::new(finish.clone()),
            }
        };
        let base = row.name.clone();
        let mut n = 1;
        while m.materials.contains_key(&row.name) || self.rows.iter().any(|r| !r.gone && r.name == row.name) {
            row.name = format!("{base} ({n})");
            n += 1;
        }
        row.was = None;
        self.search.clear();
        self.class.clear();
        self.picked = self.rows.len();
        self.reveal = true;
        self.filter.clear();
        self.surfaces.clear();
        self.rows.push(row);
        self.catalog = false;
    }

    fn commands(&self, m: &Model) -> Result<Vec<(&'static str, Value)>, String> {
        if self.held.iter().ne(m.materials.iter()) {
            return Err(t(msg!("The catalogue has changed. Reopen it to continue.")).into());
        }
        let mut taken: BTreeSet<_> = m.materials.iter().filter_map(|(s, x)| x.building.is_none().then_some(s.as_str())).collect();
        let entries =
            self.rows.iter().map(|r| renames::Row { was: r.was.as_deref(), name: r.name.trim(), gone: r.gone }).collect::<Vec<_>>();
        let plan = renames::plan(&m.materials.keys().cloned().collect(), &entries);
        let mut out: Vec<_> = plan.renames.iter().map(|(n, to)| ("material", json!({"name":n,"rename":to}))).collect();
        for r in self.rows.iter().filter(|r| !r.gone) {
            let name = r.name.trim();
            if name.is_empty() || !taken.insert(name) {
                return Err(t(msg!("Give each material a unique name.")).into());
            }
            if r.was.as_ref().and_then(|n| Item::from(n, &m.materials[n])).as_ref() == Some(r) {
                continue;
            }
            let key = if r.pattern.is_empty() { json!(r.cut) } else { json!(r.pattern) };
            out.push(("material", json!({"name":name,"building":r.info,"density":r.density,"cut":key})));
        }
        out.extend(plan.deletes.iter().map(|n| ("material", json!({"name":n,"delete":true}))));
        Ok(out)
    }

    fn list(&mut self, ui: &mut Ui, m: &Model, height: f32) {
        let hint = t(msg!("Search building materials"));
        let field = ui.add(TextEdit::singleline(&mut self.search).hint_text(hint).desired_width(f32::INFINITY));
        field.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, hint));
        let q = self.search.trim().to_lowercase();
        let classes: BTreeSet<String> =
            self.rows.iter().filter(|r| !r.gone).map(|r| r.info.classification.trim().to_string()).filter(|c| !c.is_empty()).collect();
        if !classes.contains(&self.class) {
            self.class.clear();
        }
        if !classes.is_empty() {
            let all = t(msg!("All classifications"));
            let shown = if self.class.is_empty() { all } else { self.class.as_str() }.to_string();
            let width = ui.available_width();
            let list = crate::dropdown::sized(ui, "construction-class", width).selected_text(&shown).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.class, String::new(), all);
                for c in &classes {
                    ui.selectable_value(&mut self.class, c.clone(), c);
                }
            });
            list.response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, t(msg!("Classification"))));
        }
        let width = ui.available_width();
        let name_w = (width - 207.).max(60.);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            ui.add_space(42.);
            for (key, w, k) in [(1, name_w, "Name"), (2, 56., "ID"), (3, 88., msg!("Priority"))] {
                let arrow = if self.sort == key {
                    " ↑"
                } else if self.sort == -key {
                    " ↓"
                } else {
                    ""
                };
                if ui.add_sized([w, 20.], Button::new(RichText::new(format!("{}{arrow}", t(k))).strong()).frame(false).truncate()).clicked()
                {
                    self.sort = if self.sort == key { -key } else { key };
                }
            }
        });
        let mut order: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                !r.gone && (self.class.is_empty() || r.info.classification.trim() == self.class) && found(&r.name, &r.info, &q)
            })
            .collect();
        order.sort_by(|(_, a), (_, b)| {
            let cmp = match self.sort.abs() {
                2 => a.info.code.cmp(&b.info.code),
                3 => a.info.priority.cmp(&b.info.priority),
                _ => a.name.cmp(&b.name),
            };
            if self.sort < 0 { cmp.reverse() } else { cmp }
        });
        ScrollArea::vertical().id_salt("construction-list").max_height((height - 118.).max(110.)).auto_shrink([false, false]).show(
            ui,
            |ui| {
                for (i, r) in order {
                    let on = i == self.picked;
                    let response = ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.;
                            sample(ui, m, &r.pattern, 20., i16::from(r.info.foreground), r.info.background);
                            chip(ui, m, &r.info.finish);
                            let select =
                                ui.add_sized([name_w, 20.], Button::selectable(on, short_name(r)).truncate()).on_hover_text(&r.name);
                            ui.add_sized([56., 19.], egui::Label::new(&r.info.code).truncate());
                            ui.add_sized([28., 19.], egui::Label::new(r.info.priority.to_string()));
                            ui.add(egui::ProgressBar::new(f32::from(r.info.priority) / 999.).desired_width(51.).desired_height(11.));
                            select.clicked()
                        })
                        .inner
                    });
                    if on && self.reveal {
                        response.response.scroll_to_me(Some(Align::Center));
                        self.reveal = false;
                    }
                    if response.inner || response.response.interact(Sense::click()).clicked() {
                        self.picked = i;
                        self.catalog = false;
                        self.filter.clear();
                        self.surfaces.clear();
                    }
                }
            },
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("New")).clicked() {
                self.add(m, false);
            }
            let has = self.rows.get(self.picked).is_some_and(|r| !r.gone);
            if ui.add_enabled(has, Button::new(t("Duplicate"))).clicked() {
                self.add(m, true);
            }
            if ui.add_enabled(has, Button::new(t("Delete"))).clicked() {
                self.rows[self.picked].gone = true;
                self.picked = self.rows.iter().position(|r| !r.gone).unwrap_or_default();
            }
        });
    }

    fn detail(&mut self, ui: &mut Ui, m: &Model) {
        let Some(row) = self.rows.get_mut(self.picked).filter(|r| !r.gone) else {
            ui.label(t(msg!("Create a building material to start.")));
            ui.label(t(msg!("Or make one of a material the project has: pick it in Materials, then Make Building Material.")));
            self.materials = ui.button(t(msg!("Choose from Materials…"))).clicked();
            return;
        };
        let b = &mut row.info;
        let l = ui.label(t("Name"));
        ui.add(TextEdit::singleline(&mut row.name).desired_width(f32::INFINITY)).labelled_by(l.id);
        section(ui, msg!("Structure and appearance"), true, |ui| {
            let wide = (ui.available_width() - 133.).max(120.);
            ui.horizontal(|ui| {
                sample(ui, m, &row.pattern, 38., i16::from(b.foreground), b.background);
                let shown = if row.pattern.is_empty() { t(crate::materials::pattern_name(row.cut)) } else { &row.pattern }.to_string();
                crate::dropdown::sized(ui, "construction-fill", wide).selected_text(shown).show_ui(ui, |ui| {
                    ui.add(TextEdit::singleline(&mut self.filter).hint_text(t(msg!("Search fills"))));
                    let q = self.filter.trim().to_lowercase();
                    for (n, p) in m.fill_patterns.iter().filter(|(n, p)| p.usage.cut && n.to_lowercase().contains(&q)) {
                        ui.horizontal(|ui| {
                            crate::fillpatterns::swatch(ui, Some(p), 44., ui.visuals().text_color(), None);
                            if ui.selectable_value(&mut row.pattern, n.clone(), n).clicked() {
                                ui.close();
                            }
                        });
                    }
                });
                ui.vertical(|ui| {
                    let mut fg = i16::from(b.foreground);
                    pen(ui, m, &mut fg, false);
                    b.foreground = fg as u8;
                    pen(ui, m, &mut b.background, true);
                });
            });
            let options = [
                (FillOrientation::Project, msg!("Project origin")),
                (FillOrientation::Element, msg!("Element origin")),
                (FillOrientation::Layer, msg!("Fit to layer")),
            ];
            ui.horizontal(|ui| {
                ui.allocate_ui(egui::vec2(38., 22.), |ui| {
                    let (r, response) = ui.allocate_exact_size(egui::vec2(38., 22.), egui::Sense::hover());
                    crate::icons::paint(
                        ui.painter(),
                        crate::icons::Icon::Coordinates,
                        r.shrink2(egui::vec2(9., 1.)),
                        ui.visuals().text_color(),
                    );
                    response.on_hover_text(t(msg!("Fill orientation")));
                });
                let label = options.iter().find(|(k, _)| *k == b.orientation).unwrap_or(&options[0]).1;
                crate::dropdown::sized(ui, "construction-origin", wide).selected_text(t(label)).show_ui(ui, |ui| {
                    for (o, s) in options {
                        ui.selectable_value(&mut b.orientation, o, t(s));
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.allocate_ui(egui::vec2(38., 22.), |ui| chip(ui, m, &b.finish));
                crate::dropdown::sized(ui, "construction-surface", wide).selected_text(&b.finish).show_ui(ui, |ui| {
                    ui.add(TextEdit::singleline(&mut self.surfaces).hint_text(t(msg!("Search surfaces"))));
                    let q = self.surfaces.trim().to_lowercase();
                    for (n, x) in m.materials.iter().filter(|(n, x)| x.building.is_none() && n.to_lowercase().contains(&q)) {
                        ui.horizontal(|ui| {
                            chip(ui, m, n);
                            if ui.selectable_value(&mut b.finish, n.clone(), n).clicked() {
                                ui.close();
                            }
                            if let Some(k) = &x.surface_pattern {
                                sample(ui, m, k, 35., 1, -1);
                            }
                        });
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label(t(msg!("Intersection priority")));
                ui.spacing_mut().slider_width = (ui.available_width() - 75.).max(66.);
                ui.add(Slider::new(&mut b.priority, 0..=999));
            });
        });
        section(ui, msg!("Classification and properties"), true, |ui| {
            Grid::new("construction-info").num_columns(2).striped(true).show(ui, |ui| {
                for (k, v) in [
                    (msg!("Classification"), &mut b.classification),
                    ("ID", &mut b.code),
                    (msg!("Manufacturer"), &mut b.manufacturer),
                    ("Description", &mut b.description),
                ] {
                    ui.label(t(k));
                    ui.text_edit_singleline(v);
                    ui.end_row();
                }
            });
            ui.checkbox(&mut b.collisions, t(msg!("Include in collision detection")));
        });
        section(ui, msg!("Physical properties"), true, |ui| {
            if ui.add_enabled(self.held.values().any(|v| v.building.is_some()), Button::new(t(msg!("Load from catalogue…")))).clicked() {
                self.catalog = !self.catalog;
            }
            if self.catalog {
                ScrollArea::vertical().id_salt("catalog").max_height(122.).show(ui, |ui| {
                    for (name, mat) in &self.held {
                        if let Some(src) = &mat.building
                            && ui.selectable_label(false, format!("{}  ·  {} kg/m³", name, mat.density)).clicked()
                        {
                            b.conductivity = src.conductivity;
                            row.density = mat.density;
                            b.heat_capacity = src.heat_capacity;
                            b.embodied_energy = src.embodied_energy;
                            b.embodied_carbon = src.embodied_carbon;
                            self.catalog = false;
                        }
                    }
                });
            }
            Grid::new("construction-physics").num_columns(3).striped(true).show(ui, |ui| {
                for (label, v, unit) in [
                    (msg!("Thermal conductivity"), &mut b.conductivity, "W/(m·K)"),
                    (msg!("Density"), &mut row.density, "kg/m³"),
                    (msg!("Specific heat capacity"), &mut b.heat_capacity, "J/(kg·K)"),
                    (msg!("Embodied energy"), &mut b.embodied_energy, "MJ/kg"),
                    (msg!("Embodied carbon"), &mut b.embodied_carbon, "kg CO₂/kg"),
                ] {
                    ui.label(t(label));
                    ui.add(DragValue::new(v).speed(0.01).fixed_decimals(3));
                    ui.label(unit);
                    ui.end_row();
                }
            });
        });
    }
}
impl BimApp {
    pub(crate) fn construction_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.constructions.take() else {
            return;
        };
        let m = self.session.model.clone();
        let (mut apply, mut close) = (false, false);
        let result = popup::Modal::new(Id::new("constructions"), t(msg!("Building Materials"))).width(968.).show(ctx, |ui| {
            popup::body(ui, |ui| {
                let h = popup::body_room(ui).clamp(315., 680.);
                let w = ui.available_width();
                ui.horizontal_top(|ui| {
                    ui.set_max_height(h);
                    let left = (w * 0.5).max(270.);
                    ui.allocate_ui_with_layout(vec2(left, h), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(left);
                        d.list(ui, &m, h);
                    });
                    let (divider, _) = ui.allocate_exact_size(vec2(1., h), Sense::hover());
                    ui.painter().rect_filled(divider, 0., ui.visuals().widgets.noninteractive.bg_stroke.color);
                    ui.vertical(|ui| {
                        ui.set_width((w - left - 30.).max(320.));
                        ScrollArea::vertical().id_salt("construction-detail").max_height(h).show(ui, |ui| d.detail(ui, &m));
                    });
                });
            });
            popup::footer(ui, |ui| {
                if let Some(e) = &d.error {
                    ui.colored_label(pal().error, e);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    apply = ui.add_sized([90., 25.], Button::new(t("OK"))).clicked();
                    close = ui.add_sized([90., 25.], Button::new(t("Cancel"))).clicked();
                });
            });
        });
        if close || result.should_close() {
            return;
        }
        if d.materials {
            self.materials_dialog = Some(crate::materials::MaterialsDialog::new(&m, self.favorites_path.as_ref()));
            return;
        }
        if apply {
            match d
                .commands(&m)
                .and_then(|ops| if ops.is_empty() { Ok(()) } else { self.exec_batch("Building Materials", &ops).map(|_| ()) })
            {
                Ok(()) => return,
                Err(e) => d.error = Some(e),
            }
        }
        self.constructions = Some(d);
    }
}
