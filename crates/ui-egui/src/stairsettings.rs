//! Stair settings. Geometry belongs to the flight, finishes and drawing conventions to its type.
use super::*;
use crate::objects::section;
use openarchistudio_core::model::{Construction, FinishProfile, StairLine, StairType};
const PAGES: [&str; 6] = [
    msg!("Geometry and Positioning"),
    msg!("Structure"),
    msg!("Stair finishes"),
    msg!("Rules and Standards"),
    msg!("Floor Plan Display"),
    msg!("Numbering"),
];

pub(crate) struct Dialog {
    id: Option<Id>,
    level: Id,
    layer: Option<u32>,
    top: Option<Option<Id>>,
    height: String,
    base_offset: f64,
    top_offset: f64,
    width: f64,
    riser: f64,
    going: f64,
    offset: f64,
    line: StairLine,
    lock: bool,
    multi: bool,
    sketch: usize,
    name: String,
    kind: StairType,
    page: usize,
    error: Option<String>,
}
impl BimApp {
    pub(crate) fn stair_page(&mut self, page: usize) {
        if self.open_stair_settings()
            && let Some(d) = self.ac.stair.as_mut()
        {
            d.page = page;
        }
    }

    pub(crate) fn open_stair_settings(&mut self) -> bool {
        let m = &self.session.model;
        let (id, st) = match self.selection.as_slice() {
            [id] => match m.elements.get(*id) {
                Some(Element::Stair(st)) => (Some(*id), Some(st)),
                _ => return false,
            },
            [] if matches!(self.tool, Tool::Stair(_)) => (None, None),
            _ => return false,
        };
        let Some(level) =
            st.and_then(|s| m.elements.id(s.level)).or_else(|| self.plan_level()).or_else(|| m.levels().first().map(|(id, _)| *id))
        else {
            return false;
        };
        let name = st
            .map(|s| s.type_name.clone())
            .or_else(|| self.types.get("stair").cloned())
            .or_else(|| m.default_type("stair").map(str::to_string))
            .unwrap_or_default();
        let kind = m.types.stair.get(&name).cloned().unwrap_or_default();
        let rules = openarchistudio_core::codes::limits_of(m, &name).rules;
        self.ac.stair = Some(Dialog {
            id,
            level,
            layer: id.map(|key| m.project_layer(key)).or_else(|| self.tool_layer()),
            top: st.map(|s| s.top_level.and_then(|g| m.elements.id(g))).map(Some).unwrap_or(self.stair_top),
            height: st.map_or_else(|| self.stair_height.clone(), |s| m.units.length(s.height)),
            base_offset: st.map_or(0., |s| s.base_offset),
            top_offset: st.map_or(0., |s| s.top_offset),
            width: st.map_or_else(|| m.units.parse(&self.stair_width).unwrap_or(1000.), |s| s.width),
            riser: st.map_or_else(|| m.units.parse(&self.stair_riser).unwrap_or(rules.riser), |s| s.riser),
            going: st.map_or_else(|| m.units.parse(&self.stair_tread).unwrap_or(rules.going), |s| s.tread),
            line: st.map_or(self.stair_line, |s| s.line),
            offset: st.map_or_else(|| m.units.parse(&self.stair_offset).unwrap_or(0.), |s| s.offset),
            lock: st.map_or(self.stair_lock_going, |s| s.lock_going),
            multi: st.map_or(self.stair_multistorey, |s| s.multistorey),
            sketch: st.map_or(0, |s| s.sketch.len()),
            name,
            kind,
            page: 0,
            error: None,
        });
        true
    }
    fn accept_stair(&mut self, d: &Dialog) -> Result<(), String> {
        let m = &self.session.model;
        if self.selection.as_slice() != d.id.as_slice() {
            return Err(t("The selection changed. Open settings again.").to_string());
        }
        let mut batch = Vec::new();
        if let Some(old) = m.types.stair.get(&d.name)
            && old != &d.kind
        {
            let k = &d.kind;
            let mut p = json!({"name":d.name,"category":"stair","construction":k.built(),"waist":k.waist,
              "stringer_width":k.stringer_width,"stringer_depth":k.stringer_depth,"carriage_width":k.carriage_width,
              "carriage_depth":k.carriage_depth,"tread_thickness":k.tread_thickness,"riser_thickness":k.riser_thickness,
              "nosing":k.nosing,"material":k.material,"landing_stringers":k.landing_stringers,"tread_cover":k.tread_cover,
              "riser_cover":k.riser_cover,"cover_nosing":k.cover_nosing,"cover_side":k.cover_side,"cover_material":k.cover_material,
              "finish_profile":k.finish_profile,"numbers":k.numbers,"walk_rounded":k.walk_rounded,"plan":k.plan});
            p["free_waist"] = json!(k.free_waist);
            p["waist_start"] = json!(k.waist_start);
            p["tread_gap"] = json!(k.tread_gap);
            p["riser_gap"] = json!(k.riser_gap);
            p["start_tread"] = json!(k.start_tread);
            p["end_tread"] = json!(k.end_tread);
            if k.rules != old.rules {
                p["rules"] = json!({"riser_min":k.rules.riser_min,"riser_max":k.rules.riser_max,
                "going_min":k.rules.going_min,"going_max":k.rules.going_max,"step_min":k.rules.step_min,"step_max":k.rules.step_max,
                "ratio_min":k.rules.ratio_min,"ratio_max":k.rules.ratio_max,"sum_min":k.rules.sum_min,"sum_max":k.rules.sum_max,
                "pitch_min":k.rules.pitch_min,"pitch_max":k.rules.pitch_max});
            }
            batch.push(("type", p));
        }
        let units = m.units;
        if let Some(id) = d.id {
            let Some(Element::Stair(st)) = m.elements.get(id) else { return Err(t("Stairs").to_string()) };
            self.push_layer_change(id, d.layer, &mut batch);
            let mut p = json!({"id":id});
            for (key, v, was) in [
                ("base_offset", json!(d.base_offset), json!(st.base_offset)),
                ("top_offset", json!(d.top_offset), json!(st.top_offset)),
                ("width", json!(d.width), json!(st.width)),
                ("tread", json!(d.going), json!(st.tread)),
                ("riser", json!(d.riser), json!(st.riser)),
                ("line", json!(d.line), json!(st.line)),
                ("offset", json!(d.offset), json!(st.offset)),
                ("type", json!(d.name), json!(st.type_name)),
                ("lock_going", json!(d.lock), json!(st.lock_going)),
                ("multistorey", json!(d.multi), json!(st.multistorey)),
            ] {
                if v != was {
                    p[key] = v;
                }
            }
            let top = d.top.flatten();
            if top != st.top_level.and_then(|g| m.elements.id(g)) {
                p["top_level"] = json!(top);
            }
            if top.is_none() && d.height != units.length(st.height) {
                p["height"] = json!(units.parse(&d.height));
            }
            if p.as_object().is_some_and(|o| o.len() > 1) {
                batch.push(("modify", p));
            }
        }
        if !batch.is_empty() {
            self.exec_batch(t(msg!("Stair Settings")), &batch)?;
        }
        if d.id.is_none() {
            self.set_tool_layer(d.layer);
            self.stair_width = units.length(d.width);
            self.stair_height = d.height.clone();
            self.stair_top = d.top;
            let printed = units.length(d.riser);
            self.stair_riser =
                if units.parse(&printed) == Some(d.riser) { printed } else { format!("{} mm", (d.riser * 1000.).ceil() / 1000.) };
            self.stair_tread = units.length(d.going);
            self.stair_offset = units.length(d.offset);
            self.stair_line = d.line;
            self.stair_lock_going = d.lock;
            self.stair_multistorey = d.multi;
            self.types.insert("stair", d.name.clone());
        }
        self.keep_visible_selection();
        Ok(())
    }
    pub(crate) fn stair_settings_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.ac.stair.take() else { return };
        let m = Arc::clone(&self.session.model);
        let (mut ok, mut cancel) = (false, false);
        let r = popup::Modal::new(UiId::new("ac-stair"), t(msg!("Stair Settings"))).width(785.).show(ctx, |ui| {
            let mut valid = false;
            popup::body(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(215.);
                        crate::objects::controls::well().show(ui, |ui| {
                            ui.set_width(209.);
                            ui.set_min_height(if d.page == 0 { 587. } else { 430. });
                            ui.spacing_mut().item_spacing.y = 1.;
                            for &i in &[0usize, 3, 1, 2, 4, 5] {
                                let key = PAGES[i];
                                let (r, response) = ui.allocate_exact_size(vec2(202., 26.), Sense::click());
                                if response.clicked() {
                                    d.page = i;
                                }
                                let p = ui.painter();
                                if d.page == i || response.hovered() {
                                    p.rect_filled(
                                        r,
                                        0.,
                                        if d.page == i {
                                            crate::objects::controls::selected(ui)
                                        } else {
                                            pal().border.gamma_multiply(0.35)
                                        },
                                    );
                                }
                                let a = r.left_center() + vec2(if matches!(i, 3 | 5) { 24. } else { 7. }, 0.);
                                let pen = Stroke::new(1.2, pal().text);
                                if matches!(i, 3 | 5) {
                                    p.line(vec![a - vec2(12., 14.), a - vec2(12., 0.), a - vec2(4., 0.)], pen);
                                }
                                let symbol = match i {
                                    0 => Icon::Stair,
                                    1 => Icon::LayerStack,
                                    2 => Icon::Materials,
                                    3 => Icon::DetailList,
                                    4 => Icon::Plan,
                                    _ => Icon::Tag,
                                };
                                crate::objects::controls::picture(ui, symbol, a + vec2(8., 0.), 16., pal().text);
                                let name = if i == 0 { t("Stairs") } else { t(key) };
                                p.text(a + vec2(22., 0.), Align2::LEFT_CENTER, name, egui::FontId::proportional(13.), pal().text);
                            }
                            ui.separator();
                            ui.weak(t(msg!("Home Story")));
                            if let Some(level) = m.level(d.level) {
                                ui.strong(&level.name);
                            }
                            ui.weak(t("Type"));
                            ui.label(&d.name);
                        });
                        ui.separator();
                        ui.weak(t(if d.id.is_some() { "Selection Settings" } else { "Default Settings" }));
                    });
                    ui.add_space(10.);
                    ui.vertical(|ui| {
                        ui.set_width(510.);
                        ui.set_min_height(454.);
                        ui.horizontal(|ui| {
                            crate::dropdown::label(ui, 133., t("Type"));
                            let was = d.name.clone();
                            crate::dropdown::field(ui, "stair-choice").selected_text(&d.name).show_ui(ui, |ui| {
                                for name in m.types.stair.keys() {
                                    ui.selectable_value(&mut d.name, name.clone(), name);
                                }
                            });
                            if was != d.name {
                                d.kind = m.types.stair.get(&d.name).cloned().unwrap_or_default();
                                d.error = None;
                            }
                        });
                        let top = d.top.unwrap_or_else(|| m.level_above(d.level).and_then(|g| m.elements.id(g)));
                        let h = top.map_or_else(
                            || m.units.parse(&d.height).unwrap_or_default(),
                            |id| m.elevation(id) - m.elevation(d.level) + d.base_offset - d.top_offset,
                        );
                        let n = if d.sketch > 0 { d.sketch } else { (h / d.riser - 1e-9).ceil().clamp(1., 1000000.) as usize };
                        valid = h > 0. && (50.0..=500.).contains(&d.riser) && (50.0..=2000.).contains(&d.going) && d.width > 0. && n > 0;
                        if valid {
                            diagram(ui, &m, &d, n, h);
                        } else {
                            ui.colored_label(pal().error, t(msg!("Check stair dimensions")));
                        }
                        let k = &mut d.kind;
                        ui.push_id(d.page, |ui| {
                            if d.page == 0 {
                                section(ui, PAGES[0], true, |ui| {
                                    ui.horizontal(|ui| {
                                        height_options(ui, &m, d.level, &mut d.top, &mut d.height, "stair-high");
                                    });
                                    if d.id.is_some() {
                                        ui.horizontal(|ui| {
                                            ui.label(t(msg!("Base offset")));
                                            ui.add(egui::DragValue::new(&mut d.base_offset).speed(1.).suffix(" mm"));
                                            if top.is_some() {
                                                ui.label(t(msg!("Top offset")));
                                                ui.add(egui::DragValue::new(&mut d.top_offset).speed(1.).suffix(" mm"));
                                            }
                                        });
                                    }
                                    row(ui, "Width", &mut d.width);
                                    ui.add_enabled_ui(d.sketch == 0, |ui| {
                                        let mut count = n;
                                        let min = (h / 500.).ceil().max(1.) as usize;
                                        let max = (h / 50.).floor().max(min as f64) as usize;
                                        ui.horizontal(|ui| {
                                            ui.add_sized([205., 22.], egui::Label::new(t(msg!("Number of risers"))));
                                            let mut changed =
                                                ui.add(egui::DragValue::new(&mut count).speed(0.1).range(min..=max)).changed();
                                            if ui.add_enabled(count > min, egui::Button::new("−")).clicked() {
                                                count -= 1;
                                                changed = true;
                                            }
                                            if ui.add_enabled(count < max, egui::Button::new("+")).clicked() {
                                                count += 1;
                                                changed = true;
                                            }
                                            if changed && h > 0. {
                                                // The engine derives count by ceil(rise / limit). Round upward at its 0.001 mm input precision.
                                                d.riser = (h * 1000. / count as f64).ceil() / 1000.;
                                            }
                                            ui.weak(format!("× {:.2} mm", h / count.max(1) as f64));
                                        });
                                        row(ui, msg!("Maximum riser"), &mut d.riser);
                                        row(ui, msg!("Going"), &mut d.going);
                                        ui.checkbox(&mut d.lock, t("Lock Tread Depth"));
                                    });
                                    if d.top.flatten().is_some() {
                                        ui.checkbox(&mut d.multi, t("Multistorey"));
                                    } else {
                                        d.multi = false;
                                    }
                                });
                                section(ui, "Location Line:", true, |ui| {
                                    ui.horizontal(|ui| {
                                        for (v, key) in [
                                            (StairLine::Left, "Run: Left"),
                                            (StairLine::Centre, "Run: Center"),
                                            (StairLine::Right, "Run: Right"),
                                        ] {
                                            ui.selectable_value(&mut d.line, v, t(key));
                                        }
                                    });
                                    row(ui, "Offset", &mut d.offset);
                                });
                                ui.add_enabled_ui(!d.name.is_empty(), |ui| rules(ui, &m, k, h / n.max(1) as f64, d.going, true));
                            } else {
                                ui.weak(t(msg!("Changes affect all instances of this type")));
                                ui.add_enabled_ui(!d.name.is_empty(), |ui| match d.page {
                                    1 => {
                                        section(ui, msg!("Flight and landing"), true, |ui| {
                                            let mut method = k.built();
                                            ui.horizontal(|ui| {
                                                for (v, key, label) in [
                                                    (Construction::Monolithic, "monolithic", msg!("Monolithic")),
                                                    (Construction::Carriage, "carriage", msg!("Carriage")),
                                                    (Construction::Treads, "treads", msg!("Treads")),
                                                    (Construction::Stringers, "stringers", msg!("Stringers")),
                                                ] {
                                                    let inner = ui.vertical(|ui| {
                                                        ui.set_width(112.);
                                                        ui.horizontal(|ui| {
                                                            ui.add_space(38.);
                                                            crate::stairtype::construction_icon(ui, key);
                                                        });
                                                        ui.add_sized([107., 24.], egui::Button::selectable(method == v, t(label))).clicked()
                                                    });
                                                    if inner.inner || inner.response.interact(Sense::click()).clicked() {
                                                        method = v;
                                                    }
                                                }
                                            });
                                            if k.built() != method {
                                                k.construction = Some(method);
                                            }
                                            match method {
                                                Construction::Monolithic => {
                                                    row(ui, msg!("Waist thickness"), &mut k.waist);
                                                    if k.profile.is_square() {
                                                        if ui
                                                            .checkbox(&mut k.free_waist, t(msg!("Extend the slab below the floor")))
                                                            .changed()
                                                            && k.free_waist
                                                        {
                                                            k.start_tread = false;
                                                            k.end_tread = true;
                                                        }
                                                        if k.free_waist {
                                                            row(ui, msg!("Start Offset"), &mut k.waist_start);
                                                        }
                                                    }
                                                }
                                                Construction::Stringers => {
                                                    row(ui, "Width", &mut k.stringer_width);
                                                    row(ui, "Depth", &mut k.stringer_depth);
                                                }
                                                Construction::Carriage => {
                                                    row(ui, "Width", &mut k.carriage_width);
                                                    row(ui, "Depth", &mut k.carriage_depth);
                                                }
                                                Construction::Treads => {}
                                            }
                                            if method != Construction::Monolithic {
                                                row(ui, msg!("Tread thickness"), &mut k.tread_thickness);
                                                row(ui, msg!("Riser thickness"), &mut k.riser_thickness);
                                            }
                                            if matches!(method, Construction::Carriage | Construction::Stringers) {
                                                ui.checkbox(&mut k.landing_stringers, t(msg!("Support landings")));
                                            }
                                            material(ui, &m, "Material", &mut k.material);
                                        });
                                    }
                                    2 => {
                                        section(ui, msg!("Tread"), true, |ui| {
                                            row(ui, msg!("Nosing"), &mut k.nosing);
                                            finish_row(ui, msg!("Tread finish thickness"), &mut k.tread_cover);
                                            if k.free_waist && k.monolithic() && k.profile.is_square() {
                                                row(ui, msg!("Gap"), &mut k.tread_gap);
                                            }
                                            row(ui, msg!("Finish projection"), &mut k.cover_nosing);
                                            row(ui, msg!("Side projection"), &mut k.cover_side);
                                            ui.horizontal(|ui| {
                                                for (v, label) in FinishProfile::ALL.into_iter().zip([
                                                    msg!("Square"),
                                                    msg!("Rounded"),
                                                    msg!("Chamfered"),
                                                    msg!("Bullnose"),
                                                ]) {
                                                    ui.selectable_value(&mut k.finish_profile, v, t(label));
                                                }
                                            });
                                        });
                                        section(ui, msg!("Riser"), true, |ui| {
                                            finish_row(ui, msg!("Riser finish thickness"), &mut k.riser_cover);
                                            if k.free_waist && k.monolithic() && k.profile.is_square() {
                                                row(ui, msg!("Gap"), &mut k.riser_gap);
                                            }
                                        });
                                        material(ui, &m, msg!("Finish material"), &mut k.cover_material);
                                    }
                                    3 => rules(ui, &m, k, h / n.max(1) as f64, d.going, true),
                                    4 => section(ui, PAGES[4], true, |ui| {
                                        let ways = crate::stairtype::plan_ways();
                                        for (label, v) in [
                                            (msg!("Above"), &mut k.plan.above),
                                            (msg!("Home Story"), &mut k.plan.same),
                                            (msg!("Below"), &mut k.plan.below),
                                        ] {
                                            ui.horizontal(|ui| {
                                                crate::dropdown::label(ui, 133., t(label));
                                                let now = ways.iter().find(|(k, _)| k == v).map_or("", |(_, s)| *s);
                                                crate::dropdown::field(ui, label).selected_text(t(now)).show_ui(ui, |ui| {
                                                    for (k, name) in &ways {
                                                        ui.selectable_value(v, *k, t(name));
                                                    }
                                                });
                                            });
                                        }
                                        ui.checkbox(&mut k.walk_rounded, t(msg!("Rounded walking line")));
                                    }),
                                    _ => section(ui, PAGES[5], true, |ui| {
                                        ui.checkbox(&mut k.numbers, t(msg!("Number treads on plan")));
                                    }),
                                });
                            }
                        });
                        if let Some(e) = &d.error {
                            ui.colored_label(pal().error, e);
                        }
                    });
                });
            });
            popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ok = ui.add_enabled(valid, egui::Button::new(t("OK")).min_size(vec2(90., 24.))).clicked();
                    cancel = ui.add_sized([90., 24.], egui::Button::new(t("Cancel"))).clicked();
                    self.layer_field(ui, &mut d.layer, d.id.is_none());
                    ui.label(t(msg!("Layer")));
                });
            });
        });
        if cancel || r.should_close() {
            return;
        }
        if ok {
            match self.accept_stair(&d) {
                Ok(()) => return,
                Err(e) => d.error = Some(e),
            }
        }
        self.ac.stair = Some(d);
    }
}
fn row(ui: &mut Ui, label: &str, value: &mut f64) {
    ui.horizontal(|ui| {
        ui.add_sized([205., 22.], egui::Label::new(t(label)));
        ui.add(egui::DragValue::new(value).speed(1.).suffix(" mm"));
    });
}
fn finish_row(ui: &mut Ui, label: &str, value: &mut f64) {
    ui.horizontal(|ui| {
        let mut active = *value > 0.;
        let id = ui.make_persistent_id(("finish", label));
        if ui.add_sized([205., 22.], egui::Checkbox::new(&mut active, t(label))).changed() {
            if active {
                *value = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(20.);
            } else {
                ui.data_mut(|d| d.insert_temp(id, *value));
                *value = 0.;
            }
        }
        ui.add_enabled(active, egui::DragValue::new(value).speed(1.).suffix(" mm"));
    });
}
fn rules(ui: &mut Ui, m: &Model, k: &mut StairType, rise: f64, going: f64, open: bool) {
    section(ui, PAGES[3], open, |ui| {
        let project = m.stair_rules();
        let r = &mut k.rules;
        let actual = rise.is_finite() && rise > 0. && going > 0.;
        crate::objects::controls::well().show(ui, |ui| {
            ui.set_width(473.);
            ui.spacing_mut().item_spacing = vec2(4., 1.);
            for (label, min, max, base, measured) in [
                (msg!("Riser"), &mut r.riser_min, &mut r.riser_max, Some((project.riser_min, project.riser_max)), rise),
                (msg!("Going"), &mut r.going_min, &mut r.going_max, Some((project.going_min, project.going_max)), going),
                ("2R + T", &mut r.step_min, &mut r.step_max, Some((project.step_min, project.step_max)), 2. * rise + going),
                ("R / T", &mut r.ratio_min, &mut r.ratio_max, None, rise / going),
                ("R + T", &mut r.sum_min, &mut r.sum_max, None, rise + going),
                (msg!("Pitch angle"), &mut r.pitch_min, &mut r.pitch_max, None, rise.atan2(going).to_degrees()),
            ] {
                let (speed, suffix, precision) = if label == "R / T" {
                    (0.01, "", 2)
                } else if label == msg!("Pitch angle") {
                    (0.1, "°", 1)
                } else {
                    (1., "", 1)
                };
                ui.horizontal(|ui| {
                    let lo = min.or(base.map(|b| b.0));
                    let hi = max.or(base.map(|b| b.1));
                    let outside = actual && (lo.is_some_and(|x| measured < x) || hi.is_some_and(|x| measured > x));
                    let ink = if outside { pal().error } else { pal().text };
                    let (rect, _) = ui.allocate_exact_size(vec2(132., 23.), Sense::hover());
                    ui.painter_at(rect).text(
                        rect.left_center() + vec2(4., 0.),
                        Align2::LEFT_CENTER,
                        t(label),
                        egui::FontId::proportional(13.),
                        pal().text,
                    );
                    for (v, key, inherited) in [(min, "Min", lo), (max, "Max", hi)] {
                        let mut on = v.is_some();
                        let mut x = inherited.unwrap_or(if actual { measured } else { 0. });
                        if ui.add_sized([55., 22.], egui::Checkbox::new(&mut on, t(key))).changed() {
                            *v = on.then_some(x);
                        }
                        if on {
                            if ui.add_sized([66., 21.], egui::DragValue::new(&mut x).speed(speed).suffix(suffix)).changed() {
                                *v = Some(x);
                            }
                        } else {
                            let text = inherited.map_or_else(|| "—".to_string(), |n| format!("{n}{suffix}"));
                            ui.add_sized([66., 21.], egui::Label::new(egui::RichText::new(text).color(pal().muted)));
                        }
                    }
                    if actual {
                        ui.colored_label(ink, format!("{measured:.precision$}{suffix}")).on_hover_text(t(msg!("Current value")));
                    }
                });
            }
        });
        ui.weak(t(msg!("Unchecked limits follow project rules")));
    });
}
fn material(ui: &mut Ui, m: &Model, key: &str, v: &mut String) {
    ui.horizontal(|ui| {
        crate::dropdown::label(ui, 133., t(key));
        crate::dropdown::field(ui, key).selected_text(v.as_str()).show_ui(ui, |ui| {
            ui.selectable_value(v, String::new(), t("Default"));
            for n in m.materials.keys() {
                ui.selectable_value(v, n.clone(), n);
            }
        });
    });
}

/// Axonometric detail of a straight flight. Use a short run of real-size
/// steps so the support and finish are legible even on a tall storey.
fn flight_detail(ui: &Ui, r: egui::Rect, m: &Model, d: &Dialog, n: usize, rise: f64) {
    let k = &d.kind;
    let count = n.min(8);
    let len = d.going * count as f64;
    let height = rise * count as f64;
    let w = d.width;
    let ink = Stroke::new(0.7, Color32::from_rgb(80, 87, 94));
    let p = ui.painter_at(r);
    let scale = (270. / (len * 0.78 + w * 0.64)).min(115. / (height + len * 0.20 + w * 0.28 + k.slab().max(k.tread())));
    let origin = r.left_center() + vec2(16., ((height + len * 0.20 - w * 0.28) * scale * 0.5) as f32);
    let project =
        |x: f64, y: f64, z: f64| origin + vec2(((0.78 * x + 0.64 * y) * scale) as f32, ((-0.20 * x + 0.28 * y - z) * scale) as f32);
    let color = |name: &str, fallback: [u8; 3]| {
        let [red, g, b] = m.materials.get(name).map_or(fallback, |mat| mat.color);
        Color32::from_rgb(red, g, b)
    };
    let body = color(&k.material, [181, 188, 195]);
    let cover = color(&k.cover_material, [200, 159, 108]);
    let face = |points: [egui::Pos2; 4], c: Color32| p.add(egui::Shape::convex_polygon(points.to_vec(), c, ink));
    let beam = |a: f64, b: f64, depth: f64, z: f64| {
        let low = z - depth;
        face([project(0., a, z), project(len, a, height + z), project(len, b, height + z), project(0., b, z)], body);
        face([project(0., a, z), project(0., b, z), project(0., b, low), project(0., a, low)], body.gamma_multiply(0.68));
        face(
            [project(0., b, z), project(len, b, height + z), project(len, b, height + low), project(0., b, low)],
            body.gamma_multiply(0.84),
        );
    };
    if let Some((width, depth)) = k.side_stringers() {
        beam(0., width, depth, 0.);
    }
    if let Some((width, depth)) = k.centre_stringer() {
        beam((w - width) / 2., (w + width) / 2., depth, -k.tread());
    }
    if k.monolithic() {
        beam(0., w, k.slab(), 0.);
    }
    for i in (0..count).rev() {
        let x = i as f64 * d.going;
        let y = x + d.going;
        let z = (i + 1) as f64 * rise;
        let front = x - k.nosing - if k.tread_cover > 0. { k.cover_nosing } else { 0. };
        let over = if k.tread_cover > 0. { k.cover_side } else { 0. };
        let top = z + k.tread_cover;
        let tread = if k.tread_cover > 0. { cover } else { body };
        if k.monolithic() || k.riser_thickness > 0. || k.riser_cover > 0. {
            let at = x - k.riser_cover;
            let riser = if k.riser_cover > 0. { cover } else { body };
            face([project(at, 0., z), project(at, w, z), project(at, w, z - rise), project(at, 0., z - rise)], riser.gamma_multiply(0.72));
        }
        let base = if k.monolithic() { z - rise } else { z - k.tread() };
        let end = if k.monolithic() { z } else { base };
        if k.monolithic() {
            p.add(egui::Shape::convex_polygon(
                vec![project(x, w, z), project(y, w, z), project(x, w, base)],
                body.gamma_multiply(0.86),
                ink,
            ));
        } else {
            face([project(x, w, z), project(y, w, z), project(y, w, end), project(x, w, base)], body.gamma_multiply(0.86));
        }
        if !k.monolithic() || k.tread_cover > 0. {
            let bottom = if k.monolithic() { z } else { base };
            face(
                [
                    project(front, -over, top),
                    project(front, w + over, top),
                    project(front, w + over, bottom),
                    project(front, -over, bottom),
                ],
                tread.gamma_multiply(0.74),
            );
        }
        face([project(front, -over, top), project(y, -over, top), project(y, w + over, top), project(front, w + over, top)], tread);
    }
    if let Some((width, depth)) = k.side_stringers() {
        beam(w - width, w, depth, 0.);
    }
}

fn diagram(ui: &mut Ui, m: &Model, d: &Dialog, n: usize, h: f64) {
    let (r, _) = ui.allocate_exact_size(vec2(497., 140.), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 2., ui.visuals().extreme_bg_color);
    let shown = n.min(100);
    let scale = (285. / (d.going * shown as f64)).min(107. / h);
    let dx = (d.going * scale) as f32;
    let dy = (h * scale / shown as f64) as f32;
    let ink = ui.visuals().text_color();
    if matches!(d.page, 1 | 2) {
        flight_detail(ui, r, m, d, n, h / n as f64);
    } else {
        let mut at = r.left_bottom() + vec2(13., -16.);
        for i in 0..shown {
            let top = at - vec2(0., dy);
            let end = top + vec2(dx, 0.);
            p.line_segment([at, top], Stroke::new(1.3, ink));
            p.line_segment([top, end], Stroke::new(1.5, ink));
            if d.kind.tread_cover > 0. {
                p.line_segment([top + vec2(0., 1.5), end + vec2(0., 1.5)], Stroke::new(2., Color32::from_rgb(193, 133, 67)));
            }
            if d.kind.numbers && shown <= 25 {
                p.text(top - vec2(0., 2.), Align2::CENTER_BOTTOM, i + 1, egui::FontId::proportional(10.), ink);
            }
            at = end;
        }
    }
    let rise = h / n as f64;
    let pitch = rise.atan2(d.going).to_degrees();
    p.text(
        r.right_center() - vec2(13., 0.),
        Align2::RIGHT_CENTER,
        format!("{n} × {rise:.1} mm\nH = {h:.0} mm\n2R + T = {:.1} mm\n{pitch:.1}°", 2. * rise + d.going),
        egui::FontId::proportional(14.),
        ink,
    );
}
