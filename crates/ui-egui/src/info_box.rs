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
    let response = response.on_hover_text(format!(
        "{} · {}",
        t(label),
        match field {
            "angle" | "slope" => "°",
            "risers" => "×",
            _ => "mm",
        }
    ));
    if response.has_focus() {
        ui.data_mut(|d| d.insert_temp(key, buffer.clone()));
    } else {
        ui.data_mut(|d| d.remove::<String>(key));
    }
    if editable && response.lost_focus() && buffer != now && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        return crate::properties::number(&buffer).filter(|v| v.is_finite());
    }
    None
}

#[derive(Copy, Clone, Default, PartialEq)]
pub(crate) enum Anchor {
    Left,
    #[default]
    Centre,
    Right,
}

impl Anchor {
    fn factor(self) -> f64 {
        match self {
            Self::Left => -0.5,
            Self::Centre => 0.,
            Self::Right => 0.5,
        }
    }
}

/// Remains in reach even when the last property is several screens away.
pub(crate) fn expander(ui: &mut Ui, expanded: &mut bool) {
    let title = if *expanded { msg!("Collapse Info Box · use the wheel to scroll") } else { msg!("Expand Info Box to show all groups") };
    let (r, hit) = ui.allocate_exact_size(vec2(21., 40.), Sense::click());
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, t(title)));
    let p = ui.painter();
    p.rect(
        r,
        2.,
        if *expanded || hit.hovered() { controls::selected(ui) } else { pal().surface },
        Stroke::new(1., pal().border),
        StrokeKind::Inside,
    );
    let direction = if *expanded { -1. } else { 1. };
    for dy in [-3., 3.] {
        let c = r.center() + vec2(0., dy);
        p.add(Shape::line(
            vec![c + vec2(-5., -direction * 2.), c + vec2(0., direction * 2.), c + vec2(5., -direction * 2.)],
            Stroke::new(1.5, pal().text),
        ));
    }
    if hit.on_hover_text(format!("{}\n{}", t(title), t(msg!("Scroll with the mouse wheel")))).clicked() {
        *expanded = !*expanded;
    }
}

fn action(ui: &mut Ui, icon: Icon, width: f32, label: &str, selected: bool) -> bool {
    let response = button(ui, width, label, false);
    let r = response.rect;
    if selected {
        ui.painter().rect_filled(r.shrink(1.), 1., controls::selected(ui));
    }
    controls::picture(ui, icon, r.left_center() + vec2(15., 0.), 19., if selected { controls::blue(ui) } else { pal().text });
    if width > 36. {
        caption(ui, Rect::from_min_max(r.min + vec2(29., 0.), r.max - vec2(4., 0.)), t(label), pal().text);
    }
    response.clicked()
}

fn group<R>(ui: &mut Ui, width: f32, body: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(vec2(width, 42.), egui::Layout::left_to_right(Align::Center), body).inner
}

// Reserve the whole pair before wrapping. Width/height and top/base stay on one row.
type Field<'a> = (&'a str, &'a str, f64, bool);
fn pair(ui: &mut Ui, id: Id, icon: Icon, fields: [Field<'_>; 2]) -> [Option<f64>; 2] {
    group(ui, 108., |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(23., HEIGHT), Sense::hover());
        controls::picture(ui, icon, r.center(), 22., pal().text);
        ui.allocate_ui_with_layout(vec2(78., 40.), egui::Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().interact_size.y = 17.;
            ui.spacing_mut().item_spacing.y = 1.;
            fields.map(|(key, label, value, on)| measurement(ui, id, key, label, value, on))
        })
        .inner
    })
}
fn single(ui: &mut Ui, id: Id, icon: Icon, (key, label, value, on): Field<'_>) -> Option<f64> {
    group(ui, 108., |ui| {
        let (r, response) = ui.allocate_exact_size(vec2(22., HEIGHT), Sense::hover());
        controls::picture(ui, icon, r.center(), 19., pal().text);
        response.on_hover_text(t(label));
        measurement(ui, id, key, label, value, on)
    })
}

fn anchors(ui: &mut Ui, anchor: &mut Anchor, door: bool) {
    group(ui, 110., |ui| {
        for (point, title) in [
            (Anchor::Left, msg!("Keep left jamb")),
            (Anchor::Centre, msg!("Keep opening centre")),
            (Anchor::Right, msg!("Keep right jamb")),
        ] {
            let b = button(ui, 34., title, false);
            let r = b.rect;
            let p = ui.painter();
            if point == *anchor {
                p.rect_filled(r.shrink(1.), 1., controls::selected(ui));
            }
            let at = |x, y| r.center() + vec2(x, y + x * 0.2);
            let pen = Stroke::new(1.2, pal().text);
            p.add(Shape::line(vec![at(-11., 8.), at(-11., -9.), at(11., -9.), at(11., 8.)], pen));
            let y = if door { 8. } else { 4. };
            p.add(Shape::line(vec![at(-5., y), at(-5., -4.), at(5., -4.), at(5., y)], pen));
            if !door {
                p.line_segment([at(-5., y), at(5., y)], pen);
            }
            p.circle_filled(at(point.factor() as f32 * 10., y), 2.5, controls::blue(ui));
            if b.clicked() {
                *anchor = point;
            }
        }
    });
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
                            self.run("modify", json!({"ids":self.selection,"location":location.name()}));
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

    fn wall_constraints(&mut self, ui: &mut Ui, model: &Model, id: Id, wall: &openarchistudio_core::model::Wall) {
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
                    ui.label(format!(
                        "{} · {}",
                        t(if upper && wall.trim_top {
                            "Trim top to surface"
                        } else if upper {
                            "Top is Attached"
                        } else {
                            "Base is Attached"
                        }),
                        kind
                    ));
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
                let [h, z] = pair(
                    ui,
                    id,
                    Icon::StairLevels,
                    [
                        ("height", "Height", height, w.top_level.is_none() && (w.attach_top.is_none() || w.trim_top)),
                        (
                            "base_offset",
                            if w.base_unlinked { "Project Zero" } else { "Base Offset" },
                            w.base_offset,
                            w.attach_base.is_none(),
                        ),
                    ],
                );
                if let Some(n) = h {
                    self.run("modify", json!({"id":id,"height":n}));
                }
                if let Some(n) = z {
                    self.run("modify", json!({"id":id,"base_offset":n}));
                }
                if let Some(ty) = model.types.wall.get(&w.type_name) {
                    self.type_size(ui, ty.thickness, "Thickness");
                }
            }
            Element::Door(o) | Element::Window(o) => {
                let door = matches!(e, Element::Door(_));
                if let Some(size) = model.opening_nominal(e) {
                    anchors(ui, &mut self.ac.opening_anchor, door);
                    let factor = self.ac.opening_anchor.factor();
                    let mut editable = |name| {
                        o.object
                            .as_ref()
                            .is_none_or(|key| model.objects.get(key).is_some_and(|f| self.editable_dimension(model, id, f, name)))
                    };
                    let [w, h] = pair(
                        ui,
                        id,
                        Icon::Dimension,
                        [("width", "Width", size.width, editable("Width")), ("opening-height", "Height", size.height, editable("Height"))],
                    );
                    if let Some(n) = w {
                        self.resize_in_box("Width", n, (size.width - n) * factor);
                    }
                    if let Some(n) = h {
                        self.resize_in_box("Height", n, 0.);
                    }
                    let label = if door { "Base Offset" } else { "Sill Height" };
                    let [base, head] = pair(
                        ui,
                        id,
                        Icon::Level,
                        [("sill", label, o.sill, true), ("head", msg!("Head height"), o.sill + size.height, true)],
                    );
                    if let Some(n) = base.or_else(|| head.map(|v| v - size.height)) {
                        self.run("modify", json!({"id":id,"sill":n}));
                    }
                    let along = factor * size.width;
                    if let Some(n) = single(ui, id, Icon::Move, ("jamb", msg!("Opening position along wall"), o.offset + along, true)) {
                        self.run("modify", json!({"id":id,"offset":n-along}));
                    }
                }
                if let Some(flips) = model.opening_flips(e) {
                    if flips.hand && action(ui, Icon::Flip, 113., msg!("Mirror opening"), o.flip_hand) {
                        self.run("modify", json!({"id":id,"flip_hand":!o.flip_hand}));
                    }
                    if flips.facing
                        && action(
                            ui,
                            Icon::Rotate,
                            if flips.hand { 32. } else { 113. },
                            if flips.hand { msg!("Flip facing") } else { msg!("Mirror opening") },
                            o.flip_facing,
                        )
                    {
                        self.run("modify", json!({"id":id,"flip_facing":!o.flip_facing}));
                    }
                }
                self.opening_mark(ui, id, &o.mark);
            }
            Element::Component(c) if c.adaptive.is_none() => {
                if c.host.is_none() {
                    self.home_story(ui, model, id);
                }
                if let Some(f) = model.objects.get(&c.object)
                    && let Ok(v) = f.values(&c.type_name, &c.params)
                {
                    let [height, width, depth] = ["Height", "Width", "Depth"].map(|name| {
                        let p = crate::objects::dimension_parameter(f, model, name)?;
                        let openarchistudio_core::object::Val::Number(n) = v.get(&p.name)? else {
                            return None;
                        };
                        let editable = c.host.is_none() && self.editable_dimension(model, id, f, name);
                        Some((name, name, *n, editable))
                    });
                    let mut shown = false;
                    if c.host.is_none() {
                        if let Some(height) = height {
                            let [h, z] = pair(ui, id, Icon::StairLevels, [height, ("offset", "Offset", c.offset, true)]);
                            if let Some(n) = h {
                                self.resize_in_box("Height", n, 0.);
                            }
                            if let Some(n) = z {
                                self.run("modify", json!({"id":id,"offset":n}));
                            }
                            shown = true;
                        } else if let Some(n) = single(ui, id, Icon::Level, ("offset", "Offset", c.offset, true)) {
                            self.run("modify", json!({"id":id,"offset":n}));
                        }
                    }
                    match (width, depth) {
                        (Some(width), Some(depth)) => {
                            let [w, d] = pair(ui, id, Icon::Dimension, [width, depth]);
                            if let Some(n) = w {
                                self.resize_in_box("Width", n, 0.);
                            }
                            if let Some(n) = d {
                                self.resize_in_box("Depth", n, 0.);
                            }
                            shown = true;
                        }
                        (Some(field), None) | (None, Some(field)) => {
                            if let Some(n) = single(ui, id, Icon::Dimension, field) {
                                self.resize_in_box(field.0, n, 0.);
                            }
                            shown = true;
                        }
                        (None, None) => {}
                    }
                    if !shown && action(ui, Icon::Dimension, 126., msg!("Object Settings"), false) {
                        self.open_element_settings();
                    }
                }
                if c.host.is_none() {
                    if action(ui, Icon::Flip, 32., msg!("Mirror object"), c.mirrored) {
                        self.run("modify", json!({"id":id,"mirrored":!c.mirrored}));
                    }
                    if let Some(n) = single(ui, id, Icon::Rotate, ("angle", "Rotation", c.angle, true)) {
                        self.run("modify", json!({"id":id,"angle":n}));
                    }
                }
            }
            Element::Stair(st) => self.stair_dimensions(ui, model, id, st),
            Element::Floor(f) => {
                self.home_story(ui, model, id);
                if let Some(ty) = model.types.floor.get(&f.type_name) {
                    let offset = if self.ac.slab_bottom { ty.thickness } else { 0. };
                    let label = if self.ac.slab_bottom { msg!("Slab bottom elevation") } else { msg!("Slab top elevation") };
                    let z = group(ui, 108., |ui| {
                        let icon = button(ui, 27., msg!("Edit type properties"), false);
                        controls::picture(ui, Icon::Floor, icon.rect.center(), 21., pal().text);
                        if icon.clicked() {
                            self.edit_type();
                        }
                        ui.allocate_ui_with_layout(vec2(78., 40.), egui::Layout::top_down(Align::Min), |ui| {
                            ui.spacing_mut().interact_size.y = 17.;
                            ui.spacing_mut().item_spacing.y = 1.;
                            if ui
                                .add_sized(vec2(76., 18.), egui::Button::new(millimetres(ty.thickness)))
                                .on_hover_text(t("Thickness"))
                                .clicked()
                            {
                                self.edit_type();
                            }
                            measurement(ui, id, "slab_z", label, f.offset - offset, true)
                        })
                        .inner
                    });
                    if let Some(n) = z {
                        self.run("modify", json!({"id":id,"offset":n+offset}));
                    }
                    group(ui, 73., |ui| {
                        for (bottom, title) in [(false, msg!("Slab top elevation")), (true, msg!("Slab bottom elevation"))] {
                            let b = button(ui, 34., title, false);
                            let r = b.rect;
                            if bottom == self.ac.slab_bottom {
                                ui.painter().rect_filled(r.shrink(1.), 1., controls::selected(ui));
                            }
                            let slab = Rect::from_center_size(r.center(), vec2(20., 10.));
                            ui.painter().rect(slab, 0., pal().bar, Stroke::new(1., pal().muted), StrokeKind::Inside);
                            let y = if bottom { slab.bottom() } else { slab.top() };
                            ui.painter().hline(slab.x_range(), y, Stroke::new(2., controls::blue(ui)));
                            if b.clicked() {
                                self.ac.slab_bottom = bottom;
                            }
                        }
                    });
                } else if let Some(n) = single(ui, id, Icon::Level, ("offset", "Offset", f.offset, true)) {
                    self.run("modify", json!({"id":id,"offset":n}));
                }
                let mut structural = f.structural;
                if ui.checkbox(&mut structural, t("Structural")).changed() {
                    self.run("modify", json!({"id":id,"structural":structural}));
                }
                if let Some(n) = single(ui, id, Icon::Rotate, ("slope", msg!("Slab slope"), f.slope, true)) {
                    self.run("modify", json!({"id":id,"slope":n}));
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

    fn opening_mark(&mut self, ui: &mut Ui, id: Id, mark: &str) {
        group(ui, 122., |ui| {
            let (r, response) = ui.allocate_exact_size(vec2(21., HEIGHT), Sense::hover());
            controls::picture(ui, Icon::Tag, r.center(), 18., pal().text);
            response.on_hover_text(t("Mark"));
            let key = ui.make_persistent_id(("opening-mark", id));
            let mut text = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_else(|| mark.to_owned());
            let hit = ui
                .add(TextEdit::singleline(&mut text).id(key).hint_text(t("Mark")).desired_width(83.).margin(egui::Margin::symmetric(4, 9)))
                .on_hover_text(t("Mark"));
            if hit.has_focus() {
                ui.data_mut(|d| d.insert_temp(key, text.clone()));
            } else {
                ui.data_mut(|d| d.remove::<String>(key));
            }
            if hit.lost_focus() && text != mark && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.run("modify", json!({"id":id,"mark":text}));
            }
        });
    }

    pub(crate) fn selection_identity(&mut self, ui: &mut Ui, model: &Model) {
        let [id] = self.selection.as_slice() else { return };
        let Some(e) = model.elements.get(*id) else { return };
        controls::divider(ui, HEIGHT);
        let response = button(ui, 99., msg!("Copy element ID"), false);
        let r = response.rect;
        controls::picture(ui, crate::properties::icon(e.category()), r.left_center() + vec2(14., 0.), 18., pal().text);
        caption(ui, Rect::from_min_max(r.min + vec2(28., 0.), r.max), &format!("ID {id}"), pal().text);
        if response.clicked() {
            ui.ctx().copy_text(id.to_string());
        }
    }

    fn stair_dimensions(&mut self, ui: &mut Ui, m: &Model, id: Id, st: &openarchistudio_core::model::Stair) {
        use openarchistudio_core::model::StairLine;
        let (base, top) = m.stair_span(st);
        let height = top - base;
        let (count, rise, _) = m.flight_of(st, height);
        let sketched = !st.sketch.is_empty();
        let line = button(ui, 123., "Location Line", true);
        let name = |l| match l {
            StairLine::Centre => "Run: Center",
            StairLine::Left => "Run: Left",
            StairLine::Right => "Run: Right",
        };
        let draw = |ui: &Ui, r: Rect, l| {
            let loc = match l {
                StairLine::Left => Location::ExteriorFinish,
                StairLine::Right => Location::InteriorFinish,
                StairLine::Centre => Location::Centre,
            };
            reference(ui, Rect::from_center_size(r.left_center() + vec2(15., 0.), vec2(23., 23.)), loc);
            caption(ui, Rect::from_min_max(r.min + vec2(30., 0.), r.max - vec2(13., 0.)), t(name(l)), pal().text);
        };
        draw(ui, line.rect, st.line);
        egui::Popup::menu(&line).width(160.).show(|ui| {
            for l in [StairLine::Left, StairLine::Centre, StairLine::Right] {
                let hit = button(ui, 155., name(l), false);
                if l == st.line {
                    ui.painter().rect_filled(hit.rect.shrink(1.), 1., controls::selected(ui));
                }
                draw(ui, hit.rect, l);
                if hit.clicked() {
                    self.run("modify", json!({"id":id,"line":l}));
                    ui.close();
                }
            }
        });

        if let Some(n) = single(ui, id, Icon::Move, ("offset", msg!("Baseline offset"), st.offset, !sketched)) {
            self.run("modify", json!({"id":id,"offset":n}));
        }
        self.home_story(ui, m, id);
        let upper = button(ui, 134., msg!("Link to upper story"), true);
        let label = st.top_level.and_then(|key| m.level(key)).map_or(t("Unconnected"), |l| l.name.as_str());
        controls::picture(ui, Icon::StairLevels, upper.rect.left_center() + vec2(14., 0.), 18., pal().text);
        caption(ui, Rect::from_min_max(upper.rect.min + vec2(27., 0.), upper.rect.max - vec2(15., 0.)), label, pal().text);
        egui::Popup::menu(&upper).width(190.).show(|ui| {
            ui.spacing_mut().interact_size.y = 22.;
            if ui.selectable_label(st.top_level.is_none(), t("Unconnected")).clicked() {
                self.run("modify", json!({"id":id,"top_level":null,"height":height,"top_offset":0}));
                ui.close();
            }
            ScrollArea::vertical().max_height(240.).show(ui, |ui| {
                for (key, level) in m.levels().into_iter().rev() {
                    if level.elevation - st.top_offset > base
                        && ui.selectable_label(st.top_level == Some(m.guid(key)), &level.name).clicked()
                    {
                        self.run("modify", json!({"id":id,"top_level":key}));
                        ui.close();
                    }
                }
            });
        });
        let [h, z] =
            pair(ui, id, Icon::StairLevels, [("height", "Height", height, true), ("base_offset", "Base Offset", st.base_offset, true)]);
        if let Some(n) = h {
            if st.top_level.is_some() {
                self.run("modify", json!({"id":id,"top_offset":st.top_offset+height-n}));
            } else {
                self.run("modify", json!({"id":id,"height":n}));
            }
        }
        if let Some(n) = z {
            self.run("modify", json!({"id":id,"base_offset":n}));
        }
        if let Some(n) = single(ui, id, Icon::Dimension, ("width", msg!("Stair width"), st.width, !sketched)) {
            self.run("modify", json!({"id":id,"width":n}));
        }
        let [n, r] = pair(
            ui,
            id,
            Icon::Stair,
            [("risers", msg!("Riser count"), f64::from(count), !sketched), ("riser", msg!("Actual riser height"), rise, !sketched)],
        );
        if let Some(n) = n.filter(|n| *n >= 1. && n.fract() == 0.) {
            self.run("modify", json!({"id":id,"riser":height/n}));
        }
        if let Some(n) = r.filter(|n| *n > 0.) {
            self.run("modify", json!({"id":id,"riser":n}));
        }
        if let Some(n) = single(ui, id, Icon::Dimension, ("tread", msg!("Going depth"), st.tread, !sketched)) {
            self.run("modify", json!({"id":id,"tread":n}));
        }
        if !sketched && action(ui, Icon::Link, 32., msg!("Keep going depth"), st.lock_going) {
            self.run("modify", json!({"id":id,"lock_going":!st.lock_going}));
        }
        for (page, icon, title, width) in [
            (3, Icon::Check, msg!("Rules and Standards"), 148.),
            (1, Icon::Stair, "Structure", 120.),
            (2, Icon::Materials, msg!("Stair finishes"), 98.),
            (4, Icon::Section, "Floor Plan Display", 32.),
            (5, Icon::Tag, "Numbering", 113.),
        ] {
            if action(ui, icon, width, title, false) {
                self.stair_page(page);
            }
        }
    }
    pub(crate) fn selection_graphics(&mut self, ui: &mut Ui) {
        let button = button(ui, 180., msg!("Floor Plan and Section"), false);
        controls::picture(ui, Icon::Section, button.rect.left_center() + vec2(15., 0.), 19., pal().text);
        caption(
            ui,
            Rect::from_min_max(button.rect.min + vec2(29., 0.), button.rect.max - vec2(5., 0.)),
            t("Floor Plan and Section"),
            pal().text,
        );
        if button.clicked() {
            self.override_selection();
        }
    }

    fn level_and_offset(&mut self, ui: &mut Ui, model: &Model, id: Id, offset: f64) {
        self.home_story(ui, model, id);
        if let Some(n) = single(ui, id, Icon::Level, ("offset", "Offset", offset, true)) {
            self.run("modify", json!({"id":id,"offset":n}));
        }
    }
    fn home_story(&mut self, ui: &mut Ui, model: &Model, id: Id) {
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
