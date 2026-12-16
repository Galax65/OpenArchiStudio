//! Contextual controls for the selected element in the horizontal Info Box.
use super::*;
use crate::{attributes::caption, icons::Icon, objects::controls, properties::Subject};
use egui::{Align2, FontId, Rect, Sense, Shape, Stroke, StrokeKind, WidgetInfo, WidgetType};

pub(crate) const HEIGHT: f32 = 34.;

fn button(ui: &mut Ui, width: f32, tip: &str, menu: bool) -> Response {
    let (r, response) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(if menu { WidgetType::ComboBox } else { WidgetType::Button }, ui.is_enabled(), t(tip)));
    let hot = response.hovered() || response.has_focus();
    ui.painter().rect(
        r,
        1.,
        if hot { controls::selected(ui) } else { pal().surface },
        Stroke::new(1., if hot { controls::blue(ui) } else { pal().border }),
        StrokeKind::Inside,
    );
    if menu {
        let at = r.right_center() - vec2(8., 0.);
        ui.painter().add(Shape::convex_polygon(
            vec![at + vec2(-3.5, -2.), at + vec2(3.5, -2.), at + vec2(0., 2.5)],
            pal().text,
            Stroke::NONE,
        ));
    }
    response.on_hover_text(t(tip))
}

fn glyph(ui: &Ui, r: Rect, category: &str) {
    if category == "wall" {
        let c = r.center();
        let at = |x, y| c + vec2(x, y);
        let pen = Stroke::new(1.25, pal().text);
        ui.painter().add(Shape::closed_line(vec![at(-10., 10.), at(-10., -5.), at(7., -10.), at(7., 5.)], pen));
        ui.painter().add(Shape::line(vec![at(-10., 10.), at(-7., 11.), at(10., 6.), at(10., -9.), at(7., -10.)], pen));
        ui.painter().line_segment([at(7., 5.), at(10., 6.)], pen);
    } else {
        controls::picture(ui, crate::properties::icon(category), r.center(), 23., pal().text);
    }
}

fn reference(ui: &Ui, r: Rect, location: Location) {
    let c = r.center();
    let at = |x, y| c + vec2(x, y);
    let p = ui.painter();
    let border = Stroke::new(1., pal().muted);
    p.rect(Rect::from_center_size(c, vec2(19., 19.)), 0., pal().bar, border, StrokeKind::Inside);
    for i in -1..=1 {
        let d = i as f32 * 4.;
        p.line_segment([at(-9., d + 4.), at(9., d - 4.)], border);
    }
    let x = match location {
        Location::Centre | Location::CoreCentre => 0.,
        Location::ExteriorFinish => -9.,
        Location::InteriorFinish => 9.,
        Location::ExteriorCore => -5.,
        Location::InteriorCore => 5.,
    };
    p.line_segment([at(x, -11.), at(x, 11.)], Stroke::new(2., controls::blue(ui)));
}

fn millimetres(n: f64) -> String {
    format!("{n:.3}").trim_end_matches('0').trim_end_matches('.').into()
}

// Type a number, then commit a single undoable edit on Enter or loss of focus.
fn measurement(ui: &mut Ui, id: Id, field: &str, label: &str, value: f64, editable: bool) -> Option<f64> {
    let key = ui.make_persistent_id(("dimension", id, field));
    let now = millimetres(value);
    let mut buffer = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_else(|| now.clone());
    let padding = if ui.spacing().interact_size.y >= HEIGHT { 9 } else { 1 };
    let response =
        ui.add_enabled(editable, TextEdit::singleline(&mut buffer).id(key).desired_width(68.).margin(egui::Margin::symmetric(4, padding)));
    response.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, editable, t(label)));
    let response = response.on_hover_text(format!("{} · {}", t(label), if field == "angle" { "°" } else { "mm" }));
    if response.has_focus() {
        ui.data_mut(|d| d.insert_temp(key, buffer.clone()));
    } else {
        ui.data_mut(|d| d.remove::<String>(key));
    }
    if response.lost_focus() && buffer != now && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        return crate::properties::number(&buffer).filter(|v| v.is_finite());
    }
    None
}

impl BimApp {
    pub(crate) fn selection_header(&mut self, ui: &mut Ui, model: &Model, subject: Subject, held: bool) {
        ui.allocate_ui_with_layout(vec2(96., 44.), egui::Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing = vec2(3., 0.);
            ui.spacing_mut().interact_size.y = 21.;
            ui.label(RichText::new(format!("{}  {}", t(msg!("Current selection")), self.selection.len())).size(12.));
            ui.horizontal(|ui| {
                if controls::tool(ui, Icon::Filter, "Filter Selection", false) {
                    self.open_filter();
                }
                if controls::tool(ui, Icon::SelectById, "Select by ID", false) {
                    self.open_select_by_id();
                }
                if controls::tool(ui, Icon::Snaps, msg!("Snap Guides and Points"), self.snaps.alignment_guides) {
                    self.toggle_alignment_guides();
                }
            });
        });
        let (category, title) = match subject {
            Subject::Mixed(_) => ("", t("Multiple Categories").to_string()),
            _ => {
                let cat = self.selection.first().and_then(|id| model.elements.get(*id)).map_or("", |e| e.category());
                (cat, if cat == "component" { t(msg!("Object")).to_owned() } else { crate::lang::category(cat, false) })
            }
        };
        let width = (ui.painter().layout_no_wrap(title.clone(), FontId::proportional(13.), pal().text).size().x + 43.).clamp(82., 138.);
        let response = ui
            .add_enabled_ui(!held, |ui| {
                let response = button(ui, width, msg!("Selection Settings"), false);
                let r = response.rect;
                glyph(ui, Rect::from_center_size(r.left_center() + vec2(16., 0.), vec2(26., 26.)), category);
                caption(ui, Rect::from_min_max(r.min + vec2(32., 0.), r.max - vec2(5., 0.)), &title, pal().text);
                response
            })
            .inner;
        if response.on_hover_text(format!("{title} · Ctrl+T")).clicked() {
            self.open_element_settings();
        }
    }

    pub(crate) fn selection_geometry(&mut self, ui: &mut Ui, model: &Model) {
        let Some(&id) = self.selection.first() else { return };
        if let Some(w) = model.wall(id).filter(|_| self.selection.iter().all(|other| model.wall(*other).is_some())) {
            let shared = self.selection.iter().all(|other| model.wall(*other).is_some_and(|x| x.location == w.location));
            let field = button(ui, 131., "Location Line", true);
            let r = field.rect;
            reference(ui, Rect::from_center_size(r.left_center() + vec2(15., 0.), vec2(23., 23.)), w.location);
            let label = if shared { t(w.location.label()) } else { t("Multiple") };
            caption(ui, Rect::from_min_max(r.min + vec2(31., 0.), r.max - vec2(15., 0.)), label, pal().text);
            egui::Popup::menu(&field).width(212.).show(|ui| {
                ui.spacing_mut().interact_size.y = 23.;
                for location in Location::ALL {
                    ui.horizontal(|ui| {
                        let (r, response) = ui.allocate_exact_size(vec2(25., 24.), Sense::click());
                        reference(ui, r, location);
                        if ui.selectable_label(shared && w.location == location, t(location.label())).clicked() || response.clicked() {
                            self.run("modify", json!({"ids":self.selection,"location":location.name(),"keep":"body"}));
                            ui.close();
                        }
                    });
                }
            });
        }
        if self.flippable().len() == self.selection.len() {
            let flip = button(ui, 31., "Flip", false);
            controls::picture(ui, Icon::Flip, flip.rect.center(), 19., pal().text);
            if flip.clicked() {
                self.flip();
            }
        }
    }

    fn wall_constraints(&mut self, ui: &mut Ui, model: &Model, id: Id, wall: &bimcraft_core::model::Wall) {
        let none = t("Unconnected");
        let top = wall.top_level.and_then(|key| model.level(key)).map_or(none, |level| level.name.as_str());
        let bottom = if wall.base_unlinked { none } else { model.level(wall.level).map_or("", |level| level.name.as_str()) };
        let (r, _) = ui.allocate_exact_size(vec2(132., HEIGHT), Sense::hover());
        ui.painter().rect(r, 1., pal().surface, Stroke::new(1., pal().border), StrokeKind::Inside);
        for (upper, icon, label, heading, attached) in [
            (true, Icon::StairLevels, top, "Top Constraint", wall.attach_top.is_some()),
            (false, Icon::Home, bottom, "Base Constraint", wall.attach_base.is_some()),
        ] {
            let at = r.left_center() + vec2(0., if upper { -HEIGHT / 4. } else { HEIGHT / 4. });
            let rect = Rect::from_center_size(at + vec2(r.width() / 2., 0.), vec2(r.width(), HEIGHT / 2.));
            let hit = ui.interact(rect, ui.make_persistent_id(("constraint", id, upper)), Sense::click());
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, ui.is_enabled(), t(heading)));
            if hit.hovered() {
                ui.painter().rect_filled(rect.shrink(1.), 0., controls::selected(ui));
            }
            let ink = if attached { pal().muted } else { pal().text };
            controls::picture(ui, if attached { Icon::Attach } else { icon }, at + vec2(12., 0.), 14., ink);
            caption(ui, Rect::from_min_size(at + vec2(24., -8.), vec2(r.width() - 40., 16.)), label, ink);
            let arrow = rect.right_center() - vec2(8., 0.);
            ui.painter().add(Shape::convex_polygon(
                vec![arrow + vec2(-3., -2.), arrow + vec2(3., -2.), arrow + vec2(0., 2.)],
                ink,
                Stroke::NONE,
            ));
            let hit = hit.on_hover_text(format!("{} · {label}", t(heading)));
            egui::Popup::menu(&hit).width(241.).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ui.set_width(241.);
                ui.spacing_mut().interact_size.y = 22.;
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(20., 20.), Sense::hover());
                    controls::picture(ui, icon, r.center(), 16., pal().text);
                    ui.strong(t(heading));
                });
                ui.separator();
                if attached {
                    let host = if upper { wall.attach_top } else { wall.attach_base };
                    let kind =
                        host.and_then(|g| model.elements.get(g)).map(|e| crate::lang::category(e.category(), false)).unwrap_or_default();
                    ui.label(format!("{} · {}", t(if upper { "Top is Attached" } else { "Base is Attached" }), kind));
                    if ui.button(t("Detach Top/Base")).clicked() {
                        let key = if upper { "attach_top" } else { "attach_base" };
                        self.run("modify", json!({"ids":[id],(key):null}));
                        ui.close();
                    }
                    return;
                }
                let free = if upper { wall.top_level.is_none() } else { wall.base_unlinked };
                if ui.selectable_label(free, none).clicked() {
                    if !free {
                        if upper {
                            let height = model.own_top(wall) - model.own_base(wall);
                            self.run("modify", json!({"ids":[id],"top_level":null,"height":height,"top_offset":0}));
                        } else {
                            self.run("modify", json!({"ids":[id],"base_unlinked":true}));
                        }
                    }
                    ui.close();
                }
                controls::well().show(ui, |ui| {
                    ui.set_width(235.);
                    ScrollArea::vertical().max_height(240.).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        for (level, story) in model.levels().into_iter().rev() {
                            let chosen =
                                !free && if upper { Some(model.guid(level)) == wall.top_level } else { model.guid(level) == wall.level };
                            let valid = if upper {
                                story.elevation + wall.top_offset > model.own_base(wall)
                            } else {
                                wall.base_unlinked || wall.top_level.is_none() || story.elevation + wall.base_offset < model.own_top(wall)
                            };
                            let (row, response) = ui
                                .allocate_exact_size(vec2(ui.available_width(), 23.), if valid { Sense::click() } else { Sense::hover() });
                            if chosen || response.hovered() && valid {
                                ui.painter().rect_filled(row, 0., if chosen { controls::blue(ui) } else { controls::selected(ui) });
                            }
                            let ink = if chosen {
                                Color32::WHITE
                            } else if valid {
                                pal().text
                            } else {
                                pal().muted
                            };
                            controls::picture(ui, Icon::Level, row.left_center() + vec2(12., 0.), 15., ink);
                            caption(ui, Rect::from_min_max(row.min + vec2(25., 0.), row.max - vec2(77., 0.)), &story.name, ink);
                            ui.painter().text(
                                row.right_center() - vec2(6., 0.),
                                Align2::RIGHT_CENTER,
                                format!("{:+.3}", story.elevation / 1000.),
                                FontId::monospace(12.),
                                ink,
                            );
                            response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, valid, &story.name));
                            if valid && response.clicked() {
                                if !chosen {
                                    if upper {
                                        self.run("modify", json!({"ids":[id],"top_level":level}));
                                    } else {
                                        self.run("modify", json!({"ids":[id],"level":level,"base_unlinked":false}));
                                    }
                                }
                                ui.close();
                            }
                        }
                    });
                });
                let (key, label, value) = match (upper, free) {
                    (true, true) => ("height", "Height", wall.height),
                    (true, false) => ("top_offset", "Top Offset", wall.top_offset),
                    (false, true) => ("base_offset", "Project Zero", wall.base_offset),
                    (false, false) => ("base_offset", "Base Offset", wall.base_offset),
                };
                ui.horizontal(|ui| {
                    ui.label(t(label));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.small("mm");
                        ui.push_id("constraint-value", |ui| {
                            if let Some(new) = measurement(ui, id, key, label, value, true) {
                                self.run("modify", json!({"ids":[id],(key):new}));
                            }
                        });
                    });
                });
            });
        }
    }
    pub(crate) fn selection_dimensions(&mut self, ui: &mut Ui, model: &Model) {
        let [id] = self.selection.as_slice() else { return };
        let id = *id;
        let Some(e) = model.elements.get(id) else { return };
        match e {
            Element::Wall(w) => {
                let height = model.own_top(w) - model.own_base(w);
                self.wall_constraints(ui, model, id, w);
                let (r, _) = ui.allocate_exact_size(vec2(24., HEIGHT), Sense::hover());
                controls::picture(ui, Icon::StairLevels, r.center(), 23., pal().text);
                ui.allocate_ui_with_layout(vec2(79., 40.), egui::Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().interact_size.y = 17.;
                    ui.spacing_mut().item_spacing.y = 1.;
                    if let Some(n) = measurement(ui, id, "height", "Height", height, w.top_level.is_none() && w.attach_top.is_none()) {
                        self.run("modify", json!({"ids":[id],"height":n}));
                    }
                    if let Some(n) = measurement(
                        ui,
                        id,
                        "base_offset",
                        if w.base_unlinked { "Project Zero" } else { "Base Offset" },
                        w.base_offset,
                        w.attach_base.is_none(),
                    ) {
                        self.run("modify", json!({"ids":[id],"base_offset":n}));
                    }
                });
                if let Some(ty) = model.types.wall.get(&w.type_name) {
                    self.type_size(ui, ty.thickness, "Thickness");
                }
            }
            Element::Door(o) | Element::Window(o) => {
                if let Some(opening) = model.opening_type(e) {
                    let size = button(ui, 126., msg!("Object Settings"), false);
                    let r = size.rect;
                    controls::picture(ui, Icon::Dimension, r.left_center() + vec2(14., 0.), 18., pal().text);
                    caption(
                        ui,
                        Rect::from_min_max(r.min + vec2(28., 0.), r.max),
                        &format!("{} × {}", millimetres(opening.width), millimetres(opening.height)),
                        pal().text,
                    );
                    if size.clicked() {
                        self.open_element_settings();
                    }
                }
                controls::divider(ui, HEIGHT);
                let label = if matches!(e, Element::Door(_)) { "Base Offset" } else { "Sill Height" };
                let (r, _) = ui.allocate_exact_size(vec2(19., HEIGHT), Sense::hover());
                controls::picture(ui, Icon::Level, r.center(), 18., pal().text);
                ui.label(t(label));
                if let Some(n) = measurement(ui, id, "sill", label, o.sill, true) {
                    self.run("modify", json!({"ids":[id],"sill":n}));
                }
            }
            Element::Component(c) if c.adaptive.is_none() => {
                if let Some(f) = model.families.get(&c.family)
                    && let Ok(v) = f.values(&c.type_name, &c.params)
                {
                    let sizes = ["Width", "Depth", "Height"]
                        .iter()
                        .filter_map(|name| match v.get(model.language.word(name)).or_else(|| v.get(*name)) {
                            Some(bimcraft_core::family::Val::Number(n)) => Some(millimetres(*n)),
                            _ => None,
                        })
                        .collect::<Vec<_>>();
                    if !sizes.is_empty() {
                        let size = button(ui, 176., msg!("Object Settings"), false);
                        let r = size.rect;
                        controls::picture(ui, Icon::Dimension, r.left_center() + vec2(14., 0.), 18., pal().text);
                        caption(ui, Rect::from_min_max(r.min + vec2(28., 0.), r.max), &sizes.join(" × "), pal().text);
                        if size.clicked() {
                            self.open_element_settings();
                        }
                    }
                }
                if c.host.is_none() {
                    self.level_and_offset(ui, model, id, c.offset);
                    let (r, response) = ui.allocate_exact_size(vec2(22., HEIGHT), Sense::hover());
                    controls::picture(ui, Icon::Rotate, r.center(), 18., pal().text);
                    response.on_hover_text(t("Rotation"));
                    if let Some(n) = measurement(ui, id, "angle", "Rotation", c.angle, true) {
                        self.run("modify", json!({"ids":[id],"angle":n}));
                    }
                    ui.label("°");
                }
            }
            Element::Floor(f) => {
                self.level_and_offset(ui, model, id, f.offset);
                if let Some(ty) = model.types.floor.get(&f.type_name) {
                    self.type_size(ui, ty.thickness, "Thickness");
                }
            }
            Element::Roof(r) => {
                self.level_and_offset(ui, model, id, r.offset);
                if let Some(ty) = model.types.roof.get(&r.type_name) {
                    self.type_size(ui, ty.thickness, "Thickness");
                }
            }
            Element::Ceiling(c) => {
                self.level_and_offset(ui, model, id, c.offset);
                if let Some(ty) = model.types.ceiling.get(&c.type_name) {
                    self.type_size(ui, ty.thickness, "Thickness");
                }
            }
            _ => {}
        }
    }

    pub(crate) fn selection_graphics(&mut self, ui: &mut Ui) {
        let button = button(ui, 29., msg!("Floor Plan and Section"), false);
        controls::picture(ui, Icon::Section, button.rect.center(), 19., pal().text);
        if button.clicked() {
            self.override_selection();
        }
    }

    fn level_and_offset(&mut self, ui: &mut Ui, model: &Model, id: Id, offset: f64) {
        if let Some(key) = model.elements.get(id).and_then(|e| model.level_of(e))
            && let Some(l) = model.level(key)
        {
            let base = button(ui, 119., msg!("Home Story"), true);
            controls::picture(ui, Icon::Home, base.rect.left_center() + vec2(13., 0.), 17., pal().text);
            caption(ui, Rect::from_min_max(base.rect.min + vec2(26., 0.), base.rect.max - vec2(15., 0.)), &l.name, pal().text);
            egui::Popup::menu(&base).width(183.).show(|ui| {
                ui.spacing_mut().interact_size.y = 22.;
                ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                    for (level, story) in model.levels() {
                        if ui.selectable_label(model.guid(level) == key, &story.name).clicked() {
                            self.run("modify", json!({"ids":[id],"level":level}));
                            ui.close();
                        }
                    }
                });
            });
        }
        let (r, response) = ui.allocate_exact_size(vec2(22., HEIGHT), Sense::hover());
        controls::picture(ui, Icon::Level, r.center(), 18., pal().text);
        response.on_hover_text(t("Offset"));
        if let Some(n) = measurement(ui, id, "offset", "Offset", offset, true) {
            self.run("modify", json!({"ids":[id],"offset":n}));
        }
    }

    fn type_size(&mut self, ui: &mut Ui, size: f64, label: &str) {
        let entry = button(ui, 75., msg!("Edit type properties"), false);
        controls::picture(ui, Icon::Dimension, entry.rect.left_center() + vec2(14., 0.), 18., pal().text);
        caption(ui, Rect::from_min_max(entry.rect.min + vec2(27., 0.), entry.rect.max), &millimetres(size), pal().text);
        if entry.on_hover_text(format!("{} · mm", t(label))).clicked() {
            self.edit_type();
        }
    }
}
