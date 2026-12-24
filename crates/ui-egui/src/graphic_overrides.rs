//! A combination owns an ordered list of shared rules. Edits in the nested
//! rule dialog are provisional until both dialogs have been accepted.
use super::{
    BimApp,
    lang::{category, t},
    objects::section,
    popup,
};
use egui::{Button, Color32, Context, Id as UiId, Sense, Ui, vec2};
use openarchistudio_core::{
    graphic_overrides::{Catalogue, Combination, Criterion, Ink, Rule, Scope, Test},
    graphics,
    model::{Element, Id, Model},
    phasing::Status,
};
use openarchistudio_i18n::msg;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const NONE: &str = msg!("No Overrides");
const COMBOS: &str = msg!("Graphic Override Combinations");
const RULES: &str = msg!("Graphic Override Rules");

fn name(c: &Catalogue, k: u32) -> &str {
    c.combinations.get(&k).map_or(t(NONE), |v| &v.name)
}
fn ordered(c: &Catalogue) -> Vec<u32> {
    let mut keys: Vec<_> = c.combinations.keys().copied().filter(|k| *k != 0).collect();
    keys.sort_by_cached_key(|k| name(c, *k).to_lowercase());
    keys
}
pub(super) fn combo(ui: &mut Ui, m: &Model, id: Id, chosen: &mut Option<u32>, drawing: bool) {
    let c = &m.project_layers.overrides.catalogue;
    let inherited = if let Some(Element::Viewport(v)) = m.elements.get(id) {
        format!("{} · {}", t(msg!("Source view")), name(c, m.graphic_combination(v.view)))
    } else {
        String::new()
    };
    let selected = if drawing && chosen.is_none() { &inherited } else { name(c, chosen.unwrap_or_default()) };
    egui::ComboBox::from_id_salt(("graphic-override", id)).width(ui.available_width().clamp(125., 304.)).selected_text(selected).show_ui(
        ui,
        |ui| {
            if drawing {
                ui.selectable_value(chosen, None, &inherited);
                ui.separator();
            }
            ui.selectable_value(chosen, if drawing { Some(0) } else { None }, name(c, 0));
            for k in ordered(c) {
                ui.selectable_value(chosen, Some(k), name(c, k));
            }
        },
    );
}

#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct Editor {
    target: Option<Id>,
    c: Catalogue,
    set: u32,
    rule: u32,
    row: usize,
    rules: bool,
    parent: Option<Catalogue>,
    search: String,
    rule_search: String,
    error: Option<String>,
    add_on_accept: bool,
    focus: bool,
}

impl BimApp {
    pub(crate) fn open_graphic_overrides(&mut self, rules: bool) {
        let m = &self.session.model;
        let target = self.layer_id().filter(|&id| graphics::graphics_of(m, id).is_some());
        let set = target.map_or(0, |id| m.graphic_combination(m.guid(id)));
        let c = m.project_layers.overrides.catalogue.clone();
        let rule = c.combinations.get(&set).and_then(|v| v.rules.first()).or_else(|| c.rules.keys().next()).copied().unwrap_or_default();
        self.graphic_editor = Some(Editor { target, c, set, rule, rules, ..Default::default() });
    }
    pub(super) fn open_renovation_rules(&mut self, c: &Catalogue) {
        self.open_graphic_overrides(true);
        if let Some(editor) = &mut self.graphic_editor {
            editor.c = c.clone();
            editor.rule = c.rules.iter().find(|(_, r)| r.renovation).map_or(0, |(id, _)| *id);
        }
    }
    pub(crate) fn graphic_picker(&mut self, ui: &mut Ui) {
        let m = Arc::clone(&self.session.model);
        let Some(id) = self.layer_id().filter(|&v| graphics::graphics_of(&m, v).is_some()) else { return };
        let c = &m.project_layers.overrides.catalogue;
        let set = m.graphic_combination(m.guid(id));
        let active = name(c, set);
        ui.separator();
        let (r, response) = ui.allocate_exact_size(vec2(22., 21.), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t(COMBOS)));
        if response.hovered() {
            ui.painter().rect_filled(r, 2., ui.visuals().widgets.hovered.bg_fill);
        }
        let ink = ui.visuals().text_color();
        for (i, col) in [ink, crate::pal().accent].into_iter().enumerate() {
            let rect = egui::Rect::from_min_size(r.min + vec2(3. + i as f32 * 5., 3. + i as f32 * 5.), vec2(11., 10.));
            ui.painter().rect(rect, 1., ui.visuals().panel_fill, egui::Stroke::new(1.4, col), egui::StrokeKind::Inside);
            ui.painter().line_segment([rect.left_bottom() + vec2(2., -2.), rect.right_top() + vec2(-2., 2.)], (1., col));
        }
        if response.on_hover_text(t(COMBOS)).clicked() {
            self.open_graphic_overrides(false);
        }
        let b = ui
            .add_sized([122., 21.], Button::new(active.to_string()).frame_when_inactive(false).truncate())
            .on_hover_text(format!("{} · {active}", t(msg!("Graphic Overrides"))));
        egui::Popup::menu(&b).show(|ui| {
            ui.set_min_width(204.);
            for k in std::iter::once(0).chain(ordered(c)) {
                let mark = if k == set { "✓" } else { "   " };
                if ui.selectable_label(k == set, format!("{mark}  {}", name(c, k))).clicked() {
                    if k != set {
                        self.run("graphic_overrides", json!({"target":id,"set":k}));
                    }
                    ui.close();
                }
                if k == 0 {
                    ui.separator();
                }
            }
            ui.separator();
            for (rules, title) in [(false, COMBOS), (true, RULES)] {
                if ui.button(t(title)).clicked() {
                    self.open_graphic_overrides(rules);
                    ui.close();
                }
            }
        });
    }
    pub(crate) fn graphic_overrides_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.graphic_editor.take() else { return };
        let m = Arc::clone(&self.session.model);
        let rules = d.rules;
        let mut ok = false;
        let mut cancel = false;
        let width = (ctx.content_rect().width() - 42.).clamp(580., if rules { 944. } else { 860. });
        let height = (ctx.content_rect().height() - 138.).clamp(310., if rules { 608. } else { 366. });
        let modal = popup::Modal::new(UiId::new(("graphic-overrides", rules)), t(if rules { RULES } else { COMBOS })).width(width).show(
            ctx,
            |ui| {
                popup::body_salted(ui, rules, |ui| {
                    let available = ui.available_width();
                    let left = (available * 0.345).min(321.);
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(vec2(left, height), egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_width(left);
                            d.list(ui, &m, height);
                        });
                        let (line, _) = ui.allocate_exact_size(vec2(1., height), Sense::hover());
                        ui.painter().vline(line.center().x, line.y_range(), ui.visuals().widgets.noninteractive.bg_stroke);
                        let right = ui.available_width();
                        ui.allocate_ui_with_layout(vec2(right, height), egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_width(right);
                            if rules {
                                egui::ScrollArea::vertical()
                                    .id_salt("style")
                                    .max_height(height)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| d.edit(ui, &m, self));
                            } else {
                                d.combination(ui, &m, height)
                            }
                        });
                    });
                    if let Some(e) = &d.error {
                        ui.colored_label(crate::pal().error, e);
                    }
                });
                popup::footer(ui, |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ok = ui.add_sized([90., 24.], Button::new(t("OK"))).clicked();
                        cancel = ui.add_sized([90., 24.], Button::new(t("Cancel"))).clicked();
                    });
                });
            },
        );
        if cancel || modal.should_close() {
            if let Some(parent) = d.parent.take() {
                d.c = parent;
                d.rules = false;
                d.error = None;
                d.add_on_accept = false;
            } else {
                return;
            }
        } else if ok {
            let mut book = m.project_layers.overrides.clone();
            book.catalogue = d.c.clone();
            if let Err(e) = book.validate() {
                d.error = Some(e);
            } else if d.parent.take().is_some() {
                if d.add_on_accept && d.c.rules.contains_key(&d.rule) {
                    d.attach(d.rule);
                }
                d.rules = false;
                d.error = None;
                d.add_on_accept = false;
            } else if let Some(editor) = &mut self.renovation_editor {
                editor.rules = d.c;
                return;
            } else {
                let mut args = json!({"catalogue":d.c});
                if !rules
                    && let Some(id) = d.target
                    && m.graphic_combination(m.guid(id)) != d.set
                {
                    args["target"] = json!(id);
                    args["set"] = json!(d.set);
                }
                match self.exec("graphic_overrides", &args) {
                    Ok(_) => return,
                    Err(e) => d.error = Some(e),
                }
            }
        }
        self.graphic_editor = Some(d);
    }
}

fn next<T>(map: &BTreeMap<u32, T>) -> u32 {
    (1..=u32::MAX).find(|k| !map.contains_key(k)).unwrap_or_default()
}
fn unique(base: &str, names: impl Iterator<Item = String>) -> String {
    let taken: BTreeSet<_> = names.map(|s| s.to_lowercase()).collect();
    if !taken.contains(&base.to_lowercase()) {
        return base.into();
    }
    (2..).map(|i| format!("{base} {i}")).find(|s| !taken.contains(&s.to_lowercase())).unwrap_or_else(|| base.into())
}
fn panel(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    egui::Frame::new().fill(ui.visuals().extreme_bg_color).inner_margin(3).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        body(ui)
    });
}
fn swatch(ui: &mut Ui, c: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(22., 16.), Sense::hover());
    ui.painter().rect(r, 0., c, egui::Stroke::new(1., ui.visuals().text_color()), egui::StrokeKind::Inside);
}
pub(super) fn rgb(m: &Model, key: u32, c: Ink) -> Color32 {
    let rgb = match c {
        Ink::Color(rgb) => rgb,
        Ink::Category => return crate::pal().accent,
        Ink::Pen(0) => return Color32::TRANSPARENT,
        Ink::Pen(-1) => [255; 3],
        Ink::Pen(i) => m.pen_sets.sets.get(&key).and_then(|s| s.entry(i as u8)).map_or([0; 3], |p| p.rgb),
    };
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}
fn sample(ui: &mut Ui, m: &Model, key: u32, r: &Rule) {
    let color = |ink: Option<Ink>| ink.map(|c| rgb(m, key, c));
    let (line, _) = ui.allocate_exact_size(vec2(32., 16.), Sense::hover());
    if r.line.is_some() || r.pen.is_some() {
        let ink = color(r.pen).unwrap_or_else(|| ui.visuals().text_color());
        if r.line.as_ref().and_then(|n| m.line_patterns.get(n)).is_some_and(|p| p.is_dash()) {
            ui.painter().hline(line.left()..=line.left() + 11., line.center().y, (1.5, ink));
            ui.painter().hline(line.right() - 15. ..=line.right(), line.center().y, (1.5, ink));
        } else {
            ui.painter().hline(line.x_range(), line.center().y, (1.5, ink));
        }
    }
    if r.pattern.is_some() || r.background.is_some() || r.foreground.is_some() {
        crate::fillpatterns::swatch(
            ui,
            r.pattern.as_ref().and_then(|p| m.fill_patterns.get(p)),
            22.,
            color(r.foreground).unwrap_or(Color32::BLACK),
            color(r.background),
        );
    } else {
        ui.allocate_space(vec2(22., 16.));
    }
    if let Some(mat) = r.surface.as_ref().and_then(|k| m.materials.get(k)) {
        swatch(ui, rgb(m, key, Ink::Color(mat.color)));
    } else {
        ui.allocate_space(vec2(22., 16.));
    }
}
impl Editor {
    fn palette(&self, m: &Model) -> u32 {
        self.target.map_or(m.pen_sets.model, |id| m.pen_set(id))
    }
    fn create(&mut self, copy: bool) {
        if self.rules {
            let mut r = if copy { self.c.rules.get(&self.rule).cloned().unwrap_or_default() } else { Rule::default() };
            r.source = None;
            r.renovation = false;
            r.name = unique(if copy { &r.name } else { t(msg!("New rule")) }, self.c.rules.values().map(|r| r.name.clone()));
            self.rule = next(&self.c.rules);
            self.c.rules.insert(self.rule, r);
            self.rule_search.clear();
        } else {
            let mut s = if copy { self.c.combinations.get(&self.set).cloned().unwrap_or_default() } else { Combination::default() };
            s.source = None;
            s.name = unique(if copy { &s.name } else { t(msg!("New combination")) }, self.c.combinations.values().map(|v| v.name.clone()));
            self.set = next(&self.c.combinations);
            self.c.combinations.insert(self.set, s);
            self.search.clear();
            self.row = 0;
        }
        self.focus = true;
        self.error = None;
    }
    fn list(&mut self, ui: &mut Ui, m: &Model, h: f32) {
        let key = self.palette(m);
        let width = ui.available_width();
        let search = if self.rules { &mut self.rule_search } else { &mut self.search };
        ui.add_sized(
            [width, 25.],
            egui::TextEdit::singleline(search).hint_text(t(if self.rules {
                msg!("Search graphic override rules")
            } else {
                msg!("Search graphic override combinations")
            })),
        );
        let query = search.trim().to_lowercase();
        panel(ui, |ui| {
            egui::ScrollArea::vertical().id_salt(("list", self.rules)).auto_shrink([false, false]).max_height(h - 71.).show(ui, |ui| {
                ui.set_min_height(h - 74.);
                ui.spacing_mut().item_spacing = vec2(4., 1.);
                if self.rules {
                    for (phase, title) in [(true, msg!("Renovation")), (false, RULES)] {
                        let mut keys: Vec<_> =
                            self.c.rules.iter().filter(|(_, r)| r.renovation == phase && r.name.to_lowercase().contains(&query)).collect();
                        if keys.is_empty() && phase {
                            continue;
                        }
                        keys.sort_by_cached_key(|(_, r)| r.name.to_lowercase());
                        section(ui, title, true, |ui| {
                            for (&k, r) in keys {
                                ui.push_id(k, |ui| {
                                    ui.horizontal(|ui| {
                                        let w = (ui.available_width() - 95.).max(60.);
                                        let label = if r.inactive { format!("○  {}", r.name) } else { r.name.clone() };
                                        let resp = ui
                                            .add_sized([w, 22.], Button::selectable(k == self.rule, label).truncate())
                                            .on_hover_text(&r.name);
                                        if resp.clicked() {
                                            self.rule = k;
                                            self.error = None;
                                        }
                                        if k == self.rule && (self.focus || ui.is_sizing_pass()) {
                                            resp.scroll_to_me(None);
                                        }
                                        sample(ui, m, key, r);
                                    })
                                });
                            }
                        });
                    }
                } else {
                    for k in std::iter::once(0).chain(ordered(&self.c)) {
                        let label = name(&self.c, k);
                        if !label.to_lowercase().contains(&query) {
                            continue;
                        }
                        let r = ui
                            .add_sized([ui.available_width(), 23.], Button::selectable(k == self.set, label).truncate())
                            .on_hover_text(label);
                        if r.clicked() {
                            self.set = k;
                            self.row = 0;
                            self.error = None;
                        }
                        if self.set == k && self.focus {
                            r.scroll_to_me(None);
                        }
                        if k == 0 {
                            ui.separator();
                        }
                    }
                }
            });
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            let editable = if self.rules { self.c.rules.contains_key(&self.rule) } else { self.set != 0 };
            if ui.button(format!("+ {}", t(msg!("Create…")))).clicked() {
                self.create(false);
            }
            if ui.add_enabled(editable, Button::new(t("Duplicate"))).on_hover_text(t("Duplicate")).clicked() {
                self.create(true);
            }
            if ui.add_enabled(editable, Button::new("Aa")).on_hover_text(t("Rename")).clicked() {
                self.focus = true;
            }
            let used = if self.rules {
                self.c.rules.get(&self.rule).is_some_and(|r| r.renovation)
                    || self.c.combinations.values().any(|c| c.rules.contains(&self.rule))
            } else {
                m.project_layers.overrides.assigned.values().any(|k| *k == self.set)
            };
            if ui
                .add_enabled(editable && !used, Button::new("×"))
                .on_hover_text(t("Delete"))
                .on_disabled_hover_text(t(msg!("Remove assignments before deleting")))
                .clicked()
            {
                if self.rules {
                    self.c.rules.remove(&self.rule);
                    self.rule = self.c.rules.keys().next().copied().unwrap_or_default();
                } else {
                    self.c.combinations.remove(&self.set);
                    self.set = 0;
                }
                self.error = None;
            }
        });
    }
    fn attach(&mut self, k: u32) {
        if let Some(v) = self.c.combinations.get_mut(&self.set)
            && self.set != 0
            && !v.rules.contains(&k)
        {
            self.row = v.rules.len();
            v.rules.push(k);
        }
    }
    fn manage(&mut self, k: Option<u32>, new: bool) {
        self.parent = Some(self.c.clone());
        self.rules = true;
        self.rule_search.clear();
        self.error = None;
        self.rule = k.filter(|k| self.c.rules.contains_key(k)).or_else(|| self.c.rules.keys().next().copied()).unwrap_or_default();
        self.add_on_accept = new;
        if new {
            self.create(false);
        }
    }
    fn combination(&mut self, ui: &mut Ui, m: &Model, h: f32) {
        let palette = self.palette(m);
        let mut none = Combination { name: name(&self.c, 0).to_string(), ..Default::default() };
        let enabled = self.set != 0;
        let c = self.c.combinations.get_mut(&self.set).unwrap_or(&mut none);
        title(ui, &mut c.name, &mut self.focus, enabled);
        ui.add_space(6.);
        ui.label(t(msg!("Rule application order")));
        let mut edit = None;
        let mut reorder = None;
        panel(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("order").max_height(h - 145.).auto_shrink([false, false]).show(ui, |ui| {
                ui.set_min_height(h - 148.);
                ui.spacing_mut().item_spacing.y = 2.;
                for (i, &k) in c.rules.iter().enumerate() {
                    let Some(r) = self.c.rules.get(&k) else { continue };
                    let row = ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.;
                        ui.dnd_drag_source(UiId::new(("graphic-grip", i)), i, |ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(11., 18.), Sense::hover());
                            for x in [-2., 2.] {
                                for y in [-4., 0., 4.] {
                                    ui.painter().circle_filled(r.center() + vec2(x, y), 1.25, crate::pal().muted);
                                }
                            }
                        });
                        let w = (ui.available_width() - 129.).max(70.);
                        let label = if r.inactive { format!("○  {}", r.name) } else { r.name.clone() };
                        let b = ui.add_sized([w, 23.], Button::selectable(i == self.row, label).truncate()).on_hover_text(&r.name);
                        if b.clicked() {
                            self.row = i;
                        }
                        if b.double_clicked() {
                            edit = Some(k);
                        }
                        sample(ui, m, palette, r);
                        if ui.small_button("…").on_hover_text(t("Edit")).clicked() {
                            edit = Some(k);
                        }
                    });
                    if let Some(from) = row.response.dnd_release_payload::<usize>() {
                        reorder = Some((*from, i));
                    }
                }
                if !c.rules.is_empty() {
                    ui.add_space(9.);
                    ui.weak(t(msg!("Higher rules take priority for each attribute.")));
                }
            });
        });
        let mut add = None;
        let mut fresh = false;
        let mut manage = false;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(enabled, |ui| {
                ui.menu_button(format!("+ {}", t("Add")), |ui| {
                    ui.set_min_width(236.);
                    if ui.button(t(msg!("New rule"))).clicked() {
                        fresh = true;
                        ui.close();
                    }
                    ui.separator();
                    egui::ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                        let mut v: Vec<_> = self.c.rules.iter().filter(|(_, r)| !r.renovation).collect();
                        v.sort_by_cached_key(|(_, r)| r.name.to_lowercase());
                        for (&k, r) in v {
                            if ui.add_enabled(!c.rules.contains(&k), Button::new(&r.name).frame(false)).clicked() {
                                add = Some(k);
                                ui.close();
                            }
                        }
                    });
                });
                for (icon, delta) in [("↑", -1isize), ("↓", 1)] {
                    let n = self.row.wrapping_add_signed(delta);
                    if ui.add_enabled(n < c.rules.len(), Button::new(icon)).clicked() {
                        reorder = Some((self.row, n));
                    }
                }
                if ui.add_enabled(self.row < c.rules.len(), Button::new("×")).on_hover_text(t("Remove")).clicked() {
                    c.rules.remove(self.row);
                    self.row = self.row.min(c.rules.len().saturating_sub(1));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                manage = ui.button(t(msg!("Manage Rules…"))).clicked();
            });
        });
        if let Some((from, to)) = reorder
            && from < c.rules.len()
            && to < c.rules.len()
        {
            let k = c.rules.remove(from);
            c.rules.insert(to, k);
            self.row = to;
        }
        if manage {
            edit = c.rules.get(self.row).copied();
        }
        if let Some(k) = add {
            self.attach(k);
        }
        if fresh || manage || edit.is_some() {
            self.manage(edit, fresh);
        }
    }
    fn edit(&mut self, ui: &mut Ui, m: &Model, app: &mut BimApp) {
        let palette = self.palette(m);
        let Some(r) = self.c.rules.get_mut(&self.rule) else {
            ui.weak(t(msg!("Create a rule to define its criteria and style.")));
            return;
        };
        title(ui, &mut r.name, &mut self.focus, true);
        ui.add_space(4.);
        section(ui, msg!("Criteria"), true, |ui| {
            if let Some(status) = r.renovation_status() {
                ui.label(format!("{} · {}", t(msg!("Renovation")), t(crate::phasing::status_name(status))));
                return;
            }
            if r.inactive {
                ui.colored_label(crate::pal().error, t(msg!("Inactive source criterion. Check the criteria before enabling.")));
            }
            ui.horizontal(|ui| {
                let mut enabled = !r.inactive;
                if ui.checkbox(&mut enabled, t(msg!("Enabled"))).changed() {
                    r.inactive = !enabled;
                }
                ui.selectable_value(&mut r.any, false, t(msg!("Match all")));
                ui.selectable_value(&mut r.any, true, t(msg!("Match any")));
            });
            criteria(ui, m, r, &app.selection);
            let mut active = r.properties.is_some();
            if ui.checkbox(&mut active, t(msg!("Geometry and properties"))).changed() {
                r.properties = active.then(|| {
                    let of = r.criteria.iter().find_map(|c| match &c.test {
                        Test::Category(v) if !c.exclude && openarchistudio_core::schedule::categories().contains(&v.as_str()) => {
                            Some(v.clone())
                        }
                        _ => None,
                    });
                    graphics::ViewFilter { categories: vec![of.unwrap_or_else(|| "wall".into())], rules: Vec::new() }
                });
            }
            if let Some(f) = &mut r.properties {
                use openarchistudio_core::schedule;
                if f.categories.is_empty() {
                    f.categories.push("wall".into());
                }
                let cat = f.categories[0].clone();
                egui::ComboBox::from_id_salt("props-category").width(208.).selected_text(category(&cat, false)).show_ui(ui, |ui| {
                    for key in schedule::categories() {
                        if ui.selectable_label(key == cat, category(key, false)).clicked() && key != cat {
                            f.categories = vec![key.to_string()];
                            f.rules.clear();
                        }
                    }
                });
                let fields = schedule::fields(m, &f.categories[0]);
                let names: Vec<_> = fields.iter().map(|(n, _)| n.clone()).collect();
                let kind = |key: &str| fields.iter().find(|(n, _)| n == key).map_or(schedule::Kind::Text, |(_, k)| *k);
                egui::ScrollArea::horizontal().id_salt("property-rules").show(ui, |ui| {
                    app.filter_rows(ui, self.rule as u64, &mut f.rules, &names, &kind, m.units);
                });
            }
        });
        section(ui, msg!("Override Style"), true, |ui| style(ui, m, r, palette));
    }
}
fn title(ui: &mut Ui, name: &mut String, focus: &mut bool, enabled: bool) {
    ui.label(t("Name"));
    let resp = ui.add_enabled(enabled, egui::TextEdit::singleline(name).desired_width(ui.available_width()));
    if std::mem::take(focus) {
        resp.request_focus();
    }
}
fn criteria(ui: &mut Ui, m: &Model, r: &mut Rule, selection: &[Id]) {
    let mut remove = None;
    panel(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("terms").max_height(122.).auto_shrink([false, true]).show(ui, |ui| {
            ui.set_min_height(58.);
            if r.criteria.is_empty() {
                ui.label(t(msg!("All element types")));
            }
            for (i, c) in r.criteria.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    ui.horizontal(|ui| {
                        let label = match c.test {
                            Test::Category(_) => msg!("Element Type"),
                            Test::Layer(_) => "Layer",
                            Test::Story(_) => msg!("Home Story"),
                            Test::Status(_) => msg!("Renovation Status"),
                            Test::Element(_) => "ID",
                        };
                        ui.add_sized([129., 22.], egui::Label::new(t(label)).truncate());
                        egui::ComboBox::from_id_salt("op")
                            .width(97.)
                            .selected_text(t(if c.exclude { msg!("Is not") } else { msg!("Is") }))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut c.exclude, false, t(msg!("Is")));
                                ui.selectable_value(&mut c.exclude, true, t(msg!("Is not")));
                            });
                        let select = egui::ComboBox::from_id_salt("term").width((ui.available_width() - 38.).max(95.));
                        match &mut c.test {
                            Test::Category(v) => {
                                select.selected_text(category(v, false)).show_ui(ui, |ui| {
                                    let mut values = BTreeSet::from([
                                        "wall",
                                        "window",
                                        "door",
                                        "floor",
                                        "roof",
                                        "column",
                                        "beam",
                                        "stair",
                                        "component",
                                        "room",
                                        "region",
                                        "line",
                                        "dimension",
                                        "text",
                                        "tag",
                                        "annotation",
                                    ]);
                                    for e in m.elements.values().filter(|e| graphics::draws(m, e)) {
                                        values.insert(graphics::category_of(m, e));
                                    }
                                    let mut items: Vec<_> = values.into_iter().map(|cat| (category(cat, false), cat)).collect();
                                    items.sort();
                                    for (label, k) in items {
                                        ui.selectable_value(v, k.to_owned(), label);
                                    }
                                });
                            }
                            Test::Layer(k) => {
                                let layers = &m.project_layers.catalogue.layers;
                                select.selected_text(layers.get(k).map_or(t("Default"), |l| &l.name)).show_ui(ui, |ui| {
                                    ui.selectable_value(k, 0, t("Default"));
                                    for (&id, l) in layers {
                                        ui.selectable_value(k, id, &l.name);
                                    }
                                });
                            }
                            Test::Story(k) => {
                                let levels = m.levels();
                                select
                                    .selected_text(levels.iter().find(|(id, _)| m.guid(*id) == *k).map_or("—", |(_, l)| l.name.as_str()))
                                    .show_ui(ui, |ui| {
                                        for (id, l) in &levels {
                                            ui.selectable_value(k, m.guid(*id), &l.name);
                                        }
                                    });
                            }
                            Test::Status(s) => {
                                select.selected_text(t(crate::phasing::status_name(*s))).show_ui(ui, |ui| {
                                    for status in Status::ALL {
                                        ui.selectable_value(s, status, t(crate::phasing::status_name(status)));
                                    }
                                });
                            }
                            Test::Element(key) => {
                                let mut id = m.elements.id(*key).unwrap_or_default();
                                if ui.add(egui::DragValue::new(&mut id)).changed() && m.elements.get(id).is_some() {
                                    *key = m.guid(id);
                                }
                            }
                        }
                        if ui.small_button("×").clicked() {
                            remove = Some(i);
                        }
                    })
                });
            }
        });
    });
    if let Some(i) = remove {
        r.criteria.remove(i);
    }
    ui.add_enabled_ui(r.criteria.len() < 64, |ui| {
        ui.menu_button(format!("+ {}", t(msg!("Add criterion"))), |ui| {
            for (label, test) in [
                (msg!("Element Type"), Some(Test::Category("wall".into()))),
                ("Layer", Some(Test::Layer(0))),
                (msg!("Home Story"), m.levels().first().map(|(id, _)| Test::Story(m.guid(*id)))),
                (msg!("Renovation Status"), Some(Test::Status(Status::Existing))),
                ("ID", selection.first().or_else(|| m.elements.keys().next()).map(|&id| Test::Element(m.guid(id)))),
            ] {
                if ui.add_enabled(test.is_some(), Button::new(t(label))).clicked()
                    && let Some(test) = test
                {
                    r.criteria.push(Criterion { test, exclude: false });
                    ui.close();
                }
            }
        });
    });
}
fn scope(ui: &mut Ui, s: &mut Scope, surface: bool) {
    ui.spacing_mut().item_spacing.x = 2.;
    let mut button = |checked: &mut bool, kind: u8, label: &str| {
        let (r, mut response) = ui.allocate_exact_size(vec2(28., 24.), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t(label)));
        if response.clicked() {
            *checked = !*checked;
            response.mark_changed();
        }
        let v = ui.style().interact_selectable(&response, *checked);
        let pen = v.fg_stroke;
        let p = ui.painter();
        if *checked || response.hovered() {
            p.rect(r, 2., v.weak_bg_fill, v.bg_stroke, egui::StrokeKind::Inside);
        }
        let at = |x, y| r.center() + vec2(x, y);
        p.add(egui::Shape::closed_line(vec![at(-10., 3.), at(-4., -4.), at(10., -4.), at(4., 3.)], pen));
        if kind != 0 {
            p.add(egui::Shape::line(vec![at(-10., 3.), at(-10., 7.), at(4., 7.), at(10., 0.), at(10., -4.)], pen));
            p.line_segment([at(4., 3.), at(4., 7.)], pen);
        }
        for i in 0..3 {
            let x = (i as f32) * 4.;
            let seg = if kind == 2 { [at(x - 9., 7.), at(x - 6., 3.)] } else { [at(x - 7., 3.), at(x - 1., -4.)] };
            p.line_segment(seg, pen);
        }
        response.on_hover_text(t(label));
    };
    if !surface {
        button(&mut s.drafting, 0, msg!("Drafting fills"));
    }
    button(&mut s.cover, 1, if surface { msg!("Uncut surfaces") } else { msg!("Cover fills") });
    button(&mut s.cut, 2, if surface { msg!("Cut surfaces") } else { msg!("Cut fills") });
}
fn toggle<T>(ui: &mut Ui, title: &str, v: &mut Option<T>, default: impl FnOnce() -> T) {
    let mut on = v.is_some();
    let w = (ui.available_width() * 0.415).clamp(124., 232.);
    if ui.add_sized([w, 25.], egui::Checkbox::new(&mut on, t(title))).changed() {
        *v = on.then(default)
    }
}
fn ink(ui: &mut Ui, m: &Model, palette: u32, ink: &mut Ink, bg: bool) {
    let min = if bg { -1 } else { 1 };
    let text = match *ink {
        Ink::Pen(_) => "Pen",
        Ink::Color(_) => "Color",
        Ink::Category => msg!("Zone category"),
    };
    egui::ComboBox::from_id_salt("ink").width(86.).selected_text(t(text)).show_ui(ui, |ui| {
        if ui.selectable_label(matches!(ink, Ink::Pen(_)), t("Pen")).clicked() && !matches!(ink, Ink::Pen(_)) {
            *ink = Ink::Pen(1);
        }
        if ui.selectable_label(matches!(ink, Ink::Color(_)), t("Color")).clicked() {
            let c = rgb(m, palette, *ink);
            *ink = Ink::Color([c.r(), c.g(), c.b()]);
        }
        if bg {
            ui.selectable_value(ink, Ink::Category, t(msg!("Zone category")));
        }
    });
    match ink {
        Ink::Color(rgb) => {
            ui.color_edit_button_srgb(rgb);
        }
        Ink::Category => {
            swatch(ui, crate::pal().accent);
        }
        Ink::Pen(n) => {
            ui.add_sized([43., 22.], egui::DragValue::new(n).range(min..=255));
            let (rect, response) = ui.allocate_exact_size(vec2(32., 20.), Sense::click());
            ui.painter().rect(
                rect,
                1.,
                rgb(m, palette, Ink::Pen(*n)),
                egui::Stroke::new(1., ui.visuals().text_color()),
                egui::StrokeKind::Inside,
            );
            if *n == 0 {
                ui.painter().line_segment([rect.left_bottom(), rect.right_top()], (1., crate::pal().error));
            }
            egui::Popup::menu(&response).show(|ui| {
                if bg {
                    ui.horizontal(|ui| {
                        for (i, s) in [(0, "Transparent"), (-1, msg!("Window background"))] {
                            if ui.selectable_value(n, i, t(s)).clicked() {
                                ui.close();
                            }
                        }
                    });
                }
                ui.spacing_mut().item_spacing = vec2(1., 1.);
                for row in 0..13 {
                    ui.horizontal(|ui| {
                        for i in 1 + row * 20..=(20 + row * 20).min(255) {
                            let (r, b) = ui.allocate_exact_size(vec2(16., 16.), Sense::click());
                            ui.painter().rect_filled(r, 0., rgb(m, palette, Ink::Pen(i)));
                            if *n == i || b.hovered() {
                                ui.painter().rect_stroke(r, 0., (2., crate::pal().accent), egui::StrokeKind::Outside);
                            }
                            let hint = m
                                .pen_sets
                                .sets
                                .get(&palette)
                                .and_then(|s| s.entry(i as u8))
                                .map_or_else(|| i.to_string(), |p| format!("{i} · {:.2} mm · {}", p.mm, p.description));
                            if b.on_hover_text(hint).clicked() {
                                *n = i;
                                ui.close();
                            }
                        }
                    });
                }
            });
        }
    }
}
fn style(ui: &mut Ui, m: &Model, r: &mut Rule, palette: u32) {
    let width = (ui.available_width() * 0.415).clamp(124., 232.);
    ui.horizontal(|ui| {
        toggle(ui, msg!("Line Type"), &mut r.line, String::new);
        if let Some(n) = &mut r.line {
            egui::ComboBox::from_id_salt("line").width(206.).selected_text(if n.is_empty() { t("Solid") } else { n.as_str() }).show_ui(
                ui,
                |ui| {
                    ui.selectable_value(n, String::new(), t("Solid"));
                    for (k, v) in &m.line_styles {
                        if crate::linestyles::style_row(ui, m, Some(v), k == n, k) {
                            *n = k.clone();
                            ui.close();
                        }
                    }
                },
            );
        }
    });
    let pens = |ui: &mut Ui, label: &str, v: &mut Option<Ink>, s: Option<&mut Scope>, bg: bool| {
        ui.push_id(label, |ui| {
            ui.horizontal(|ui| {
                toggle(ui, label, v, || Ink::Pen(if bg { 0 } else { 1 }));
                if let Some(c) = v {
                    ink(ui, m, palette, c, bg);
                    if let Some(s) = s {
                        scope(ui, s, false);
                    }
                }
            })
        });
    };
    pens(ui, msg!("Line / Marker / Text Pen"), &mut r.pen, None, false);
    ui.horizontal(|ui| {
        toggle(ui, msg!("Fill pattern override"), &mut r.pattern, || {
            m.fill_patterns.iter().find(|(_, p)| p.is_solid()).map(|(k, _)| k.clone()).unwrap_or_default()
        });
        if let Some(n) = &mut r.pattern {
            crate::fillpatterns::swatch(ui, m.fill_patterns.get(n), 23., Color32::BLACK, Some(Color32::WHITE));
            egui::ComboBox::from_id_salt("pattern").width(151.).selected_text(n.as_str()).show_ui(ui, |ui| {
                for (name, p) in &m.fill_patterns {
                    ui.horizontal(|ui| {
                        crate::fillpatterns::swatch(ui, Some(p), 33., Color32::BLACK, Some(Color32::WHITE));
                        ui.selectable_value(n, name.clone(), name);
                    });
                }
            });
            scope(ui, &mut r.pattern_scope, false);
        }
    });
    ui.indent("hide-dividers", |ui| {
        ui.checkbox(&mut r.hide_dividers, t(msg!("Hide Skin Separators")));
    });
    pens(ui, msg!("Fill Foreground Pen"), &mut r.foreground, Some(&mut r.foreground_scope), false);
    pens(ui, msg!("Fill Background Pen"), &mut r.background, Some(&mut r.background_scope), true);
    ui.horizontal(|ui| {
        ui.add_sized([width, 25.], egui::Label::new(t(msg!("Pens and Colors"))));
        ui.vertical(|ui| {
            ui.radio_value(&mut r.color_only, true, t(msg!("Override pen color only")));
            ui.radio_value(&mut r.color_only, false, t(msg!("Override pen color and thickness")));
        });
    });
    ui.separator();
    ui.horizontal(|ui| {
        toggle(ui, msg!("Surface override"), &mut r.surface, || m.materials.keys().next().cloned().unwrap_or_default());
        if let Some(n) = &mut r.surface {
            if let Some(mat) = m.materials.get(n) {
                swatch(ui, rgb(m, palette, Ink::Color(mat.color)));
            }
            egui::ComboBox::from_id_salt("surface").width(161.).selected_text(n.as_str()).show_ui(ui, |ui| {
                for (k, mat) in &m.materials {
                    ui.horizontal(|ui| {
                        swatch(ui, rgb(m, palette, Ink::Color(mat.color)));
                        ui.selectable_value(n, k.clone(), k);
                    });
                }
            });
            scope(ui, &mut r.surface_scope, true);
        }
    });
    ui.horizontal(|ui| {
        ui.add_sized([width, 25.], egui::Checkbox::new(&mut r.hide_contours, t(msg!("Hide model contours"))));
        ui.add_enabled_ui(r.hide_contours, |ui| scope(ui, &mut r.contour_scope, true));
    });
}
