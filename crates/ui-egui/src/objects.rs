//! Parametric library browser. Edits are staged until OK. Instances use the project's
//! view overrides, so the plan pen and 3D colour never change the definition or its materials.
use super::*;
pub(crate) mod controls;
mod openings;
use openarchistudio_core::family::{Category, Family, Kind, Mark, Piece};
use openarchistudio_core::model::Component;
pub(crate) use openings::folder_row;

#[derive(Default, Clone, Copy, PartialEq)]
struct Appearance {
    pen: Option<[u8; 3]>,
    surface: Option<[u8; 3]>,
}

#[derive(Default)]
pub(crate) struct Library {
    pub dialog: Option<Dialog>,
    pub offset: Option<f64>,
    mirror: bool,
    anchor: Option<usize>,
    defaults: BTreeMap<&'static str, Appearance>,
}

pub(crate) struct Dialog {
    category: &'static str,
    ids: Vec<Id>,
    layer: Option<u32>,
    family: String,
    ty: String,
    search: String,
    mode: u8,
    orbit: f64,
    opening_lines: bool,
    list: bool,
    name_lang: crate::lang::Lang,
    labels: BTreeMap<String, BTreeMap<String, String>>,
    page: &'static str,
    transoms: BTreeMap<String, f64>,
    angle: f64,
    mirror: bool,
    offset: Option<f64>,
    anchor: Option<usize>,
    plan: Option<Id>,
    view: Option<Id>,
    appearance: Appearance,
    original: Appearance,
    error: Option<String>,
    edits: BTreeMap<String, Value>,
    // Move the centre in the same transaction when resizing from a jamb.
    opening_shift: f64,
    shared: bool,
    folder: Option<&'static str>,
    thumbnails: BTreeMap<String, Vec<Piece>>,
    link: bool,
    system: Option<(String, Arc<Family>)>,
    sill: Option<f64>,
    hand: bool,
    facing: bool,
}

impl BimApp {
    pub(crate) fn object_at(&self, m: &Model, family: String, type_name: String, level: Id, at: P2) -> Component {
        let options = &self.ac.objects;
        let regular = self.tool == Tool::Component;
        let mut c = Component {
            at,
            level: m.guid(level),
            angle: self.component_angle,
            mirrored: regular && options.mirror,
            offset: if regular { options.offset.unwrap_or_default() } else { 0.0 },
            family,
            type_name,
            host: None,
            panel: None,
            tilt: None,
            adaptive: None,
            params: Default::default(),
        };
        if regular
            && let Some(i) = options.anchor
            && let Some(nodes) = openarchistudio_core::snap::object_nodes(&c, m.component_pieces(&c).into_iter().flat_map(|x| x.outline))
        {
            c.at = at + (at - nodes[i]);
        }
        c
    }

    pub(crate) fn object_defaults(&self, category: &str, p: &mut Value) {
        let Some(a) = self.ac.objects.defaults.get(category) else { return };
        if let Some(rgb) = a.pen {
            p["plan_pen"] = json!(rgb);
            if let Some(id) = self.plan_key() {
                p["plan_view"] = json!(id);
            }
        }
        if let Some(rgb) = a.surface {
            p["model_fill"] = json!(rgb);
            if let Some(id) = self.active_3d() {
                p["model_view"] = json!(id);
            }
        }
    }

    pub(crate) fn open_element_settings(&mut self) {
        if self.family_doc() {
            self.edit_type();
            return;
        }
        if self.edit_drawing() || self.open_stair_settings() {
            return;
        }
        if self.selection.is_empty()
            && let Sheet::Paper(id) = self.sheet
        {
            self.open_select_title_block(Some(id));
            return;
        }
        let m = &self.session.model;
        let mut system = None;
        let mut sill = None;
        let pick = match self.selection.as_slice() {
            [] => match self.tool {
                Tool::Component => self.placing().map(|(f, ty)| ("component", f, ty)),
                Tool::Door | Tool::Window => {
                    let cat = if self.tool == Tool::Door { "door" } else { "window" };
                    let (f, ty) = self.opening_pick(cat);
                    f.zip(ty).or_else(|| m.default_family(cat).map(|(f, n)| (f.to_owned(), n.to_owned()))).map(|(f, n)| (cat, f, n))
                }
                _ => None,
            },
            [id] => m.elements.get(*id).and_then(|e| match e {
                Element::Component(c) if c.adaptive.is_none() && c.host.is_none() => {
                    Some(("component", c.family.clone(), c.type_name.clone()))
                }
                Element::Door(o) | Element::Window(o) => match &o.family {
                    Some(f) => Some((e.category(), f.clone(), o.type_name.clone())),
                    None => {
                        // Legacy openings stay system types. Use the project's default geometry only for a schematic preview.
                        let (template, _) = m.default_family(e.category())?;
                        let mut f = m.families.get(template)?.clone();
                        let types = if e.category() == "door" { &m.types.door } else { &m.types.window };
                        f.types = types
                            .iter()
                            .map(|(name, kind)| {
                                let mut fields =
                                    BTreeMap::from([("Width".to_string(), json!(kind.width)), ("Height".to_string(), json!(kind.height))]);
                                if e.category() == "window" {
                                    fields.insert("Sill Height".to_string(), json!(kind.sill));
                                }
                                (name.clone(), fields)
                            })
                            .collect();
                        system = Some((o.type_name.clone(), Arc::new(f)));
                        Some((e.category(), String::new(), o.type_name.clone()))
                    }
                },
                _ => None,
            }),
            _ => None,
        };
        let Some((category, family, ty)) = pick.filter(|(_, f, _)| {
            system.is_some() || m.families.get(f).is_some_and(|x| !x.is_annotation() && !x.is_paper() && x.adaptive.is_none())
        }) else {
            if self.type_subject().is_some() {
                self.edit_type();
            } else {
                self.show_palette(dock::Palette::Properties, true);
                self.docking.activate(dock::Palette::Properties);
            }
            return;
        };
        let state = &self.ac.objects;
        let (mut angle, mut mirror, mut offset) = (self.component_angle, state.mirror, state.offset);
        let mut plan = self.plan_key();
        let view = self.active_3d();
        let mut appearance = state.defaults.get(category).copied().unwrap_or_default();
        let (mut hand, mut facing) = (false, false);
        if let Some(&id) = self.selection.first() {
            if let Some(Element::Component(c)) = m.elements.get(id) {
                (angle, mirror, offset) = (c.angle, c.mirrored, Some(c.offset));
                plan = plan.or_else(|| m.elements.id(c.level));
            } else if let Some(Element::Door(o) | Element::Window(o)) = m.elements.get(id) {
                (hand, facing) = (o.flip_hand, o.flip_facing);
                if category == "window" {
                    sill = Some(o.sill);
                }
                plan = plan.or_else(|| m.wall(o.host).and_then(|w| m.elements.id(w.level)));
            }
            let over = |v: Id| self.graphics_for(v).elements.get(&m.guid(id)).cloned().unwrap_or_default();
            appearance.pen = plan.and_then(|v| over(v).projection.color);
            appearance.surface = view.and_then(|v| over(v).projection.fill);
        }
        self.ac.objects.dialog = Some(Dialog {
            ids: self.selection.clone(),
            layer: self.selection.first().map(|id| m.project_layer(*id)).or_else(|| self.tool_layer()),
            category,
            family,
            ty,
            angle,
            mirror,
            offset,
            anchor: state.anchor,
            appearance,
            original: appearance,
            plan,
            view,
            mode: if self.sheet == Sheet::View3D || category == "window" || category == "door" { 2 } else { 0 },
            orbit: 0.,
            list: false,
            name_lang: crate::lang::get(),
            labels: Default::default(),
            page: "",
            transoms: Default::default(),
            opening_lines: true,
            search: String::new(),
            error: None,
            edits: BTreeMap::new(),
            opening_shift: 0.,
            shared: false,
            folder: None,
            thumbnails: BTreeMap::new(),
            link: false,
            system,
            sill,
            hand,
            facing,
        });
    }

    /// Reuse the object editor's type isolation, validation and undo transaction.
    pub(crate) fn resize_in_box(&mut self, field: &str, size: f64, shift: f64) {
        if size <= 0. || self.ac.objects.dialog.is_some() {
            return;
        }
        self.open_element_settings();
        let Some(mut d) = self.ac.objects.dialog.take() else { return };
        let m = &self.session.model;
        let key = if d.system.is_some() {
            Some(field.to_owned())
        } else {
            m.families.get(&d.family).and_then(|f| {
                f.parameters
                    .iter()
                    .find(|p| {
                        (p.name == field || p.name == m.language.word(field))
                            && p.kind == Kind::Length
                            && !p.instance
                            && !p.reporting
                            && p.formula.is_none()
                    })
                    .map(|p| p.name.clone())
            })
        };
        if let Some(key) = key {
            d.edits.insert(key, json!(size));
            d.opening_shift = shift;
            match self.accept_object(&d) {
                Ok(()) => return,
                Err(err) => {
                    d.error = Some(err);
                    d.opening_shift = 0.;
                }
            }
        }
        self.ac.objects.dialog = Some(d);
    }

    fn accept_object(&mut self, d: &Dialog) -> Result<(), String> {
        if self.selection != d.ids {
            return Err(t(msg!("The selection changed. Open settings again.")).to_owned());
        }
        let system = d.system_family();
        let f = system.as_deref().or_else(|| self.session.model.families.get(&d.family)).ok_or_else(|| t("Object").to_owned())?;
        let original = f.types.get(&d.ty).ok_or_else(|| t("Type").to_owned())?;
        let mut ty = d.ty.clone();
        let mut changes = Vec::new();
        for (key, labels) in &d.labels {
            if !labels.is_empty() {
                changes.push(("family", json!({"name":key,"localized_names":labels})));
            }
        }
        if !d.edits.is_empty() {
            let mut values = original.clone();
            values.extend(d.edits.clone());
            if values != *original {
                if !d.shared {
                    let mut n = 2;
                    let base = d.ty.rsplit_once(" · ").filter(|(_, s)| s.parse::<usize>().is_ok()).map_or(d.ty.as_str(), |(base, _)| base);
                    loop {
                        ty = format!("{base} · {n}");
                        if !f.types.contains_key(&ty) {
                            break;
                        }
                        n += 1;
                    }
                }
                if system.is_some() {
                    let m = &self.session.model;
                    let types = if d.category == "door" { &m.types.door } else { &m.types.window };
                    let mut definition = *types.get(&d.ty).ok_or_else(|| t("Type").to_owned())?;
                    for (name, value) in &d.edits {
                        let v = value.as_f64().ok_or_else(|| name.clone())?;
                        match name.as_str() {
                            "Width" => definition.width = v,
                            "Height" => definition.height = v,
                            "Sill Height" => definition.sill = v,
                            _ => return Err(name.clone()),
                        }
                    }
                    let mut p = json!({"name":ty,"category":d.category,"width":definition.width,"height":definition.height});
                    if d.category == "window" {
                        p["sill"] = json!(definition.sill);
                    }
                    if let Some(op) = definition.operation {
                        p["operation"] = json!(op);
                    }
                    changes.push(("type", p));
                    if !d.shared {
                        changes.push(("type_parameter", json!({"category":d.category,"type":d.ty,"copy_to":ty})));
                    }
                } else {
                    changes.push(("family", json!({"name":d.family, "types":{ty.clone():values}})));
                    if !d.shared {
                        changes.push(("type_parameter", json!({"family":d.family,"type":d.ty,"copy_to":ty})));
                    }
                }
            }
        }
        if let Some(&id) = d.ids.first() {
            let Some(e) = self.session.model.elements.get(id) else { return Err(t("Object").to_owned()) };
            let mut params = json!({"id":id});
            if d.category == "component" {
                self.push_layer_change(id, d.layer, &mut changes);
            }
            if system.is_some() {
                if matches!(e,Element::Door(o)|Element::Window(o) if o.type_name!=ty) {
                    params["type"] = json!(ty);
                }
            } else if e.family() != Some((d.family.as_str(), ty.as_str())) {
                params["family"] = json!(d.family);
                params["type"] = json!(ty);
            }
            if let Element::Component(c) = e {
                if c.angle != d.angle {
                    params["angle"] = json!(d.angle);
                }
                if c.mirrored != d.mirror {
                    params["mirrored"] = json!(d.mirror);
                }
                if let Some(offset) = d.offset.filter(|&o| o != c.offset) {
                    params["offset"] = json!(offset);
                }
            } else if let Element::Door(o) | Element::Window(o) = e {
                if d.opening_shift != 0. {
                    params["offset"] = json!(o.offset + d.opening_shift);
                }
                if let Some(z) = d.sill.filter(|s| *s != o.sill) {
                    params["sill"] = json!(z);
                }
                if o.flip_hand != d.hand && d.category == "door" {
                    params["flip_hand"] = json!(d.hand);
                }
                if o.flip_facing != d.facing {
                    params["flip_facing"] = json!(d.facing);
                }
            }
            if params.as_object().is_some_and(|o| o.len() > 1) {
                changes.push(("modify", params));
            }
            if let Some(plan) = d.plan
                && d.appearance.pen != d.original.pen
            {
                let rgb = d.appearance.pen;
                changes
                    .push(("graphics", json!({"view":plan,"elements":{id.to_string():{"projection":{"color":rgb},"cut":{"color":rgb}}}})));
            }
            if d.appearance.surface != d.original.surface {
                let v = d.view.map_or_else(|| json!("{3D}"), |id| json!(id));
                changes.push(("graphics", json!({"view":v,"elements":{id.to_string():{"projection":{"fill":d.appearance.surface}}}})));
            }
            if !changes.is_empty() {
                self.exec_batch(t("Object Settings"), &changes)?;
            }
        } else {
            if !changes.is_empty() {
                self.exec_batch(t("Object Settings"), &changes)?;
            }
            if d.category == "component" {
                self.set_tool_layer(d.layer);
                self.component = Some((d.family.clone(), ty));
                self.component_angle = d.angle;
                self.ac.objects.anchor = d.anchor;
                self.ac.objects.mirror = d.mirror;
                self.ac.objects.offset = d.offset;
            } else {
                self.opening_families.insert(d.category, d.family.clone());
                self.types.insert(d.category, ty);
            }
            self.ac.objects.defaults.insert(d.category, d.appearance);
        }
        self.keep_visible_selection();
        Ok(())
    }

    pub(crate) fn object_settings_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.ac.objects.dialog.take() else { return };
        let m = Arc::clone(&self.session.model);
        let (mut ok, mut cancel, mut valid) = (false, false, false);
        let title = format!(
            "{} · {}",
            t(match d.category {
                "door" => msg!("Door Settings"),
                "window" => msg!("Window Settings"),
                _ => msg!("Object Settings"),
            }),
            t(if d.ids.is_empty() { "Default Settings" } else { "Selection Settings" })
        );
        let r = popup::Modal::new(UiId::new("ac-object"), title).width(914.).min_height(550.).show(ctx, |ui| {
            popup::body(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(331.);
                        ok |= browser(ui, &m, &mut d);
                    });
                    controls::divider(ui, 606.);
                    ui.vertical(|ui| {
                        ui.set_width(536.);
                        let system = d.system_family();
                        let Some(f) = system.as_deref().or_else(|| m.families.get(&d.family)) else { return };
                        ui.horizontal(|ui| {
                            let label = if system.is_some() { t(msg!("System type · schematic preview")) } else { alias(f, &d.family) };
                            let (r, tip) = ui.allocate_exact_size(vec2(324., 23.), Sense::hover());
                            ui.painter_at(r).text(
                                r.left_center() + vec2(2., 0.),
                                Align2::LEFT_CENTER,
                                label,
                                egui::FontId::proportional(14.),
                                pal().text,
                            );
                            tip.on_hover_text(label);

                            let old = d.ty.clone();
                            ComboBox::from_id_salt("object-type").width(176.).selected_text(&d.ty).show_ui(ui, |ui| {
                                for ty in f.types.keys() {
                                    ui.selectable_value(&mut d.ty, ty.clone(), ty);
                                }
                            });
                            if old != d.ty {
                                d.reset_type();
                            }
                        });
                        let instance = d.ids.first().and_then(|id| m.elements.get(*id));
                        let wall = match instance {
                            Some(Element::Door(o) | Element::Window(o)) => m.wall(o.host).map(|w| m.thickness(w)),
                            _ => None,
                        }
                        .unwrap_or(openarchistudio_core::family::DEFAULT_WALL);
                        let empty = BTreeMap::new();
                        let params = instance
                            .filter(|e| e.family().is_some_and(|(name, _)| name == d.family))
                            .and_then(|e| e.params())
                            .unwrap_or(&empty);
                        let mut geometry_error = None;
                        section(ui, msg!("Preview and Positioning"), true, |ui| {
                            ui.horizontal_top(|ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(241.);
                                    if d.category == "component" {
                                        ui.horizontal(|ui| {
                                            ui.add_sized([108., 21.], egui::Label::new(t("Offset")));
                                            let mut z = d.offset.unwrap_or(f.default_elevation);
                                            if ui.add(egui::DragValue::new(&mut z).speed(1.).suffix(" mm")).changed() {
                                                d.offset = Some(z);
                                            }
                                        });
                                    }
                                    parameter_rows(ui, &m, f, &mut d, true);
                                    if f.category.hosted() && !d.family.is_empty() {
                                        opening_measurements(ui, &m, f, &d);
                                        if openings::swings(f) {
                                            ui.checkbox(&mut d.opening_lines, t(msg!("Opening lines")));
                                        }
                                    }
                                    if d.category == "component" && d.ids.is_empty() && d.mode == 0 {
                                        ui.separator();
                                        ui.weak(t(msg!("Insertion point")));
                                        if ui.selectable_label(d.anchor.is_none(), t(msg!("Original origin"))).clicked() {
                                            d.anchor = None;
                                        }
                                        ui.small(t(msg!("Click a cross on the plan symbol")));
                                    }
                                });
                                ui.add_space(6.);
                                ui.vertical(|ui| {
                                    ui.set_width(25.);
                                    openings::preview_modes(ui, &mut d.mode);
                                });
                                ui.vertical(|ui| {
                                    ui.set_width(218.);
                                    let mut edits = d.edits.clone();
                                    if d.mode == 0 && f.category.hosted() {
                                        for name in ["Model Opening Angle", "Left Sash Angle", "Right Sash Angle"] {
                                            let key = m.language.word(name);
                                            if f.parameters.iter().any(|p| p.name == key) {
                                                edits.insert(key.to_owned(), json!(0.));
                                            }
                                        }
                                    }
                                    let mut changed;
                                    let draft = if edits.is_empty() {
                                        f
                                    } else {
                                        changed = f.clone();
                                        if let Some(set) = changed.types.get_mut(&d.ty) {
                                            set.extend(edits);
                                        }
                                        &changed
                                    };
                                    let geometry =
                                        draft.values_in(&d.ty, params, wall).and_then(|v| Ok((draft.pieces(&v)?, draft.marks(&v)?)));
                                    match geometry {
                                        Ok((pieces, marks)) => {
                                            let a = Preview {
                                                swings: openings::swing_lines(&m, f, &d),
                                                model: d.mode != 0,
                                                front: matches!(d.mode, 1 | 3),
                                                angle: (if d.category == "component" { d.angle } else { 0. })
                                                    + match d.mode {
                                                        2 => d.orbit,
                                                        3 => 90.,
                                                        _ => 0.,
                                                    },
                                                mirror: if d.category == "component" { d.mirror } else { d.facing },
                                                hand: d.category == "door" && d.hand,
                                                appearance: d.appearance,
                                            };
                                            let pick =
                                                (d.mode == 0 && d.ids.is_empty() && d.category == "component").then_some(&mut d.anchor);
                                            preview(ui, &m, &a, &pieces, &marks, if f.category.hosted() { 208. } else { 181. }, pick);
                                            if d.mode == 2 {
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 3.;
                                                    if controls::tool(ui, Icon::Rotate, msg!("Rotate preview"), false) {
                                                        d.orbit = (d.orbit + 90.).rem_euclid(360.);
                                                    }
                                                    ui.add(egui::DragValue::new(&mut d.orbit).speed(1.).suffix("°"))
                                                        .on_hover_text(t(msg!("Preview angle")));
                                                    if controls::tool(ui, Icon::ResetShape, msg!("Reset preview"), false) {
                                                        d.orbit = 0.;
                                                    }
                                                    ui.weak(t(msg!("Preview")));
                                                });
                                            }
                                        }
                                        Err(e) => {
                                            geometry_error = Some(e);
                                            ui.allocate_space(vec2(225., 180.));
                                        }
                                    }
                                    if d.category == "component" {
                                        ui.horizontal(|ui| {
                                            ui.label(t("Angle"));
                                            ui.add(egui::DragValue::new(&mut d.angle).speed(1.).suffix("°"));
                                            ui.checkbox(&mut d.mirror, t(msg!("Mirror object")));
                                        });
                                    } else if !d.ids.is_empty() {
                                        ui.horizontal(|ui| {
                                            let flips = m.door_flips((!d.family.is_empty()).then_some(d.family.as_str()), &d.ty);
                                            if d.category == "door" && flips.hand {
                                                ui.checkbox(&mut d.hand, t(msg!("Swap hinges")));
                                            }
                                            if d.category == "window" || flips.facing {
                                                ui.checkbox(&mut d.facing, t(msg!("Reverse facing")));
                                            }
                                        });
                                    }
                                });
                            });
                        });
                        let label = match d.category {
                            "door" => msg!("Door and opening settings"),
                            "window" => msg!("Window and opening settings"),
                            _ => msg!("Object Parameters"),
                        };
                        section(ui, label, true, |ui| {
                            opening_controls(ui, &m, f, &mut d);
                            if !d.family.is_empty() && m.families.get(&d.family).is_none_or(|active| !std::ptr::eq(f, active)) {
                                return;
                            }
                            ScrollArea::vertical()
                                .id_salt(("object-params", &d.family, d.page))
                                .max_height(171.)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    if (d.page.is_empty() || d.page == SHAPE)
                                        && let Some(z) = &mut d.sill
                                    {
                                        ui.horizontal(|ui| {
                                            ui.add_sized([194., 21.], egui::Label::new(t(msg!("Sill of selected window"))));
                                            ui.add(egui::DragValue::new(z).speed(1.).suffix(" mm"));
                                        });
                                    }
                                    if matches!(d.page, SHAPE | TRIM_IN | TRIM_OUT)
                                        && f.parameters.iter().any(|p| p.name == m.language.word("Top Transom Height"))
                                    {
                                        ui.horizontal_top(|ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width(315.);
                                                if d.page == SHAPE {
                                                    openings::shape(ui, &m, f, &mut d);
                                                }
                                                parameter_rows(ui, &m, f, &mut d, false);
                                            });
                                            openings::diagram(ui, &m, f, &d);
                                        });
                                    } else {
                                        parameter_rows(ui, &m, f, &mut d, false);
                                    }
                                });
                            ui.horizontal(|ui| {
                                if ui.add_enabled(!d.edits.is_empty(), egui::Button::new(t(msg!("Reset parameters")))).clicked() {
                                    d.reset_type();
                                }
                                ui.checkbox(&mut d.shared, t(msg!("Edit shared type")))
                                    .on_hover_text(t(msg!("Changes affect all instances of this type")));
                            });
                            if d.shared {
                                ui.colored_label(pal().error, t(msg!("Changes affect all instances of this type")));
                            }
                        });
                        section(ui, msg!("Floor plan and section"), false, |ui| {
                            ui.add_enabled_ui(d.plan.is_some() || d.ids.is_empty(), |ui| {
                                colour_option(ui, t(msg!("Plan pen")), &mut d.appearance.pen, [30, 60, 90]);
                            });
                        });
                        section(ui, msg!("Model · 3D"), false, |ui| {
                            colour_option(ui, t(msg!("Surface override")), &mut d.appearance.surface, [184, 143, 93]);
                        });
                        section(ui, msg!("Classification and properties"), false, |ui| {
                            ui.label(format!("{} · {}", t(folder(f.category)), d.ty));
                            object_names(ui, &mut d, f);
                            if let Some(id) = d.ids.first() {
                                ui.monospace(format!("ID {id}"));
                            }
                        });
                        if f.category.hosted()
                            && !d.family.is_empty()
                            && let Some(set) = f.types.get(&d.ty)
                        {
                            let value = |name: &str| {
                                let field = f.parameters.iter().find(|p| p.name == name || p.name == m.language.word(name))?;
                                d.edits.get(&field.name).or_else(|| set.get(&field.name)).unwrap_or(&field.value).as_f64()
                            };
                            if let (Some(h), Some(w), Some(b), Some(top)) =
                                (value("Height"), value("Width"), value("Frame Width"), value("Top Transom Height"))
                            {
                                let bottom = value("Bottom Transom Height").unwrap_or_default();
                                let clear = h - b * (if d.category == "door" { 1. } else { 2. }) - top - bottom;
                                if b <= 0. || w <= 2. * b || clear <= 0. || [top, bottom].iter().any(|&v| v != 0. && v <= b) {
                                    geometry_error = Some(
                                        t(msg!("Transom height must exceed the frame width and leave space for the leaves.")).to_string(),
                                    );
                                }
                            }
                        }
                        valid = geometry_error.is_none();
                        if let Some(err) = geometry_error.as_ref().or(d.error.as_ref()) {
                            ui.colored_label(pal().error, err);
                        }
                    });
                });
            });
            popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ok |= ui.add_enabled(valid, egui::Button::new(t("OK")).min_size(vec2(90., 24.))).clicked();
                    cancel = ui.add_sized([90., 24.], egui::Button::new(t("Cancel"))).clicked();
                    if ui.button(t(msg!("Restore original colours"))).clicked() {
                        d.appearance = Appearance::default();
                    }
                    if d.category == "component" {
                        self.layer_field(ui, &mut d.layer, d.ids.is_empty());
                        ui.label(t(msg!("Layer")));
                    } else {
                        if let Some(key) = d.layer
                            && let Some(layer) = m.project_layers.catalogue.layers.get(&key)
                        {
                            ui.label(t(&layer.name));
                        }
                        ui.weak(t(msg!("Layer of host wall")));
                    }
                });
            });
        });
        if cancel || r.should_close() {
            return;
        }
        if ok && valid {
            match self.accept_object(&d) {
                Ok(()) => return,
                Err(e) => d.error = Some(e),
            }
        }
        self.ac.objects.dialog = Some(d);
    }
}

impl Dialog {
    fn system_family(&self) -> Option<Arc<Family>> {
        if self.family.is_empty() { self.system.as_ref().map(|(_, f)| Arc::clone(f)) } else { None }
    }

    fn reset_type(&mut self) {
        self.edits.clear();
        self.transoms.clear();
        self.page = "";
        self.shared = false;
        self.error = None;
    }
}

pub(crate) fn section(ui: &mut Ui, label: &str, open: bool, body: impl FnOnce(&mut Ui)) {
    controls::bar(ui, label, open, body);
}

fn folder(category: Category) -> &'static str {
    match category {
        Category::Door => "Doors",
        Category::Window => "Windows",
        Category::Furniture | Category::Casework => "Furniture",
        Category::Plumbing | Category::Drain | Category::PipeFitting | Category::PipeAccessory => msg!("Plumbing"),
        Category::Lighting => msg!("Lighting"),
        Category::Generic => "Other",
        _ => msg!("Electrical equipment"),
    }
}

pub(super) fn alias<'a>(f: &'a Family, key: &'a str) -> &'a str {
    if f.localized_names.is_empty() {
        return key;
    }
    f.display_name(key, crate::lang::get().code())
}
fn object_names(ui: &mut Ui, d: &mut Dialog, f: &Family) {
    if d.family.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        ui.label(t(msg!("Library ID")));
        ui.monospace(if f.library_id.is_empty() { &d.family } else { &f.library_id });
    });
    let lang = &mut d.name_lang;
    ui.horizontal(|ui| {
        ComboBox::from_id_salt("name-language").width(139.).selected_text(lang.label()).show_ui(ui, |ui| {
            for l in crate::lang::Lang::ALL {
                ui.selectable_value(lang, l, l.label());
            }
        });
        let locale = lang.code();
        let original = f.localized_names.get(locale).cloned().unwrap_or_default();
        let mut name = d.labels.get(&d.family).and_then(|names| names.get(locale)).cloned().unwrap_or_else(|| original.clone());
        if ui.add(TextEdit::singleline(&mut name).desired_width(257.).hint_text(&d.family).id_salt((&d.family, locale))).changed() {
            let entries = d.labels.entry(d.family.clone()).or_default();
            if name == original {
                entries.remove(locale);
            } else {
                entries.insert(locale.to_string(), name);
            }
        }
    });
    ui.weak(t(msg!("The name applies to every instance in this project.")));
}
fn pick_entry(d: &mut Dialog, name: &str, ty: &str) {
    if name == d.family {
        return;
    }
    d.family = name.to_owned();
    d.ty = ty.to_owned();
    d.reset_type();
    d.orbit = 0.;
    if d.ids.is_empty() {
        d.offset = None;
        d.anchor = None;
    }
}

fn browser(ui: &mut Ui, m: &Model, d: &mut Dialog) -> bool {
    let mut ok = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.;
        if controls::tool(ui, Icon::TileView, msg!("Thumbnails"), !d.list) {
            d.list = false;
        }
        if controls::tool(ui, Icon::DetailList, msg!("List"), d.list) {
            d.list = true;
        }
        controls::search(ui, &mut d.search, msg!("Search library"), 278.);
    });
    let search = d.search.trim().to_lowercase();
    if let Some((name, _)) = &d.system
        && ui.selectable_label(d.family.is_empty(), format!("{} · {}", t(msg!("System type")), name)).clicked()
        && !d.family.is_empty()
    {
        d.ty = name.clone();
        d.family.clear();
        d.reset_type();
    }
    let families = m.families.iter().filter(|(_, f)| {
        !f.types.is_empty()
            && match d.category {
                "door" => f.category == Category::Door,
                "window" => f.category == Category::Window,
                _ => !f.category.hosted() && !f.is_paper() && !f.is_annotation() && f.adaptive.is_none(),
            }
    });
    let mut folders = BTreeMap::new();
    for (_, f) in families.clone() {
        *folders.entry(openings::group(f)).or_insert(0usize) += 1;
    }
    controls::well().show(ui, |ui| {
        ui.set_width(325.);
        ui.spacing_mut().item_spacing.y = 0.;
        ScrollArea::vertical().id_salt("library-tree").max_height(193.).auto_shrink([false, false]).show(ui, |ui| {
            if openings::folder_row(ui, t(msg!("Object Library")), d.folder.is_none(), 313.) {
                d.folder = None;
            }
            ui.indent("folder-tree", |ui| {
                for (name, n) in folders {
                    if openings::folder_row(ui, &format!("{}  ({})", t(name), n), d.folder == Some(name), 294.) {
                        d.folder = Some(name);
                    }
                }
            });
        });
    });
    let mut entries: Vec<_> = families
        .filter(|(name, f)| {
            d.folder.is_none_or(|key| key == openings::group(f))
                && (f.matches_name(name, &search) || f.types.keys().any(|key| key.to_lowercase().contains(&search)))
        })
        .collect();
    entries.sort_by_key(|(_, f)| match f.library_id.as_str() {
        "oas.casement-window" => 0,
        "oas.fixed-window" => 1,
        "oas.sliding-window" => 2,
        _ if f.category == Category::Furniture => 0,
        _ => 3,
    });
    controls::well().show(ui, |ui| {
        ui.set_width(325.);
        ui.spacing_mut().item_spacing = vec2(4., 4.);
        let columns = if d.list { 1 } else { 2 };
        let height = if d.list { 27. } else { 119. };
        if entries.is_empty() {
            ui.label(t(msg!("No matching objects")));
        }
        ScrollArea::vertical().id_salt(("object-pages", d.folder, &search, d.list)).max_height(370.).auto_shrink([false, false]).show_rows(
            ui,
            height,
            entries.len().div_ceil(columns),
            |ui, range| {
                for row in range {
                    ui.horizontal(|ui| {
                        for &(name, f) in &entries[row * columns..entries.len().min(row * columns + columns)] {
                            let first = f.types.keys().next().unwrap();
                            let selected = d.family == *name;
                            let label = alias(f, name);
                            let (rect, r) = ui.allocate_exact_size(vec2(if d.list { 311. } else { 152. }, height), Sense::click());
                            if !d.list {
                                let pieces = d
                                    .thumbnails
                                    .entry(name.clone())
                                    .or_insert_with(|| f.values(first, &Default::default()).and_then(|v| f.pieces(&v)).unwrap_or_default());
                                let image = Rect::from_min_max(rect.min + vec2(2., 2.), rect.max - vec2(2., 21.));
                                ui.scope_builder(
                                    egui::UiBuilder::new().max_rect(image).layout(egui::Layout::top_down(egui::Align::Center)),
                                    |ui| {
                                        preview(
                                            ui,
                                            m,
                                            &Preview { model: true, front: f.category.hosted(), ..Default::default() },
                                            pieces,
                                            &[],
                                            image.height(),
                                            None,
                                        );
                                    },
                                );
                                if selected || r.hovered() {
                                    ui.painter().rect_stroke(
                                        image,
                                        0.,
                                        Stroke::new(if selected { 2. } else { 1. }, controls::blue(ui)),
                                        StrokeKind::Inside,
                                    );
                                }
                            }
                            let text = if d.list { rect } else { Rect::from_min_max(pos2(rect.left(), rect.bottom() - 19.), rect.max) };
                            let p = ui.painter_at(text);
                            if selected || r.hovered() {
                                p.rect_filled(text, 0., if selected { controls::blue(ui) } else { controls::selected(ui) });
                            }
                            let ink = if selected { Color32::WHITE } else { pal().text };
                            if d.list {
                                let symbol = match f.category {
                                    Category::Door => Icon::Door,
                                    Category::Window => Icon::Window,
                                    _ => Icon::Component,
                                };
                                controls::picture(ui, symbol, text.left_center() + vec2(12., 0.), 16., ink);
                                p.text(
                                    text.left_center() + vec2(26., 0.),
                                    Align2::LEFT_CENTER,
                                    label,
                                    egui::FontId::proportional(13.),
                                    ink,
                                );
                            } else {
                                let galley = egui::WidgetText::from(egui::RichText::new(label).size(12.).color(ink)).into_galley(
                                    ui,
                                    Some(egui::TextWrapMode::Truncate),
                                    text.width() - 6.,
                                    egui::TextStyle::Small,
                                );
                                p.galley(text.center() - galley.size() * 0.5, galley, ink);
                            }
                            if r.clicked() {
                                pick_entry(d, name, first);
                            }
                            ok |= r.double_clicked();
                            r.on_hover_ui(|ui| {
                                ui.strong(label);
                                if name != label {
                                    ui.label(name);
                                }
                                if !f.library_id.is_empty() {
                                    ui.weak(&f.library_id);
                                }
                            });
                        }
                    });
                }
            },
        );
    });
    ok
}

const SHAPE: &str = msg!("Shape and transoms");
const FRAME: &str = msg!("Frame and leaf");
const SWING: &str = msg!("Opening type and angles");
const TRIM_OUT: &str = msg!("Exterior casing");
const TRIM_IN: &str = msg!("Interior casing");
const SILL: &str = msg!("Sill board settings");
const FINISH: &str = msg!("Part surfaces");

fn field_page(m: &Model, key: &str, kind: Kind) -> &'static str {
    let is = |names: &[&str]| names.iter().any(|name| key == *name || key == m.language.word(name));
    if is(&["Top Transom Height", "Bottom Transom Height", "Sash Count"]) {
        SHAPE
    } else if is(&["Sill Board", "Sill Projection", "Sill Thickness", "Sill Extension", "Sill Material"]) {
        SILL
    } else if is(&[
        "Outer Casing",
        "Outer Equal Sides",
        "Outer Right Width",
        "Outer Side Width",
        "Outer Head Width",
        "Outer Casing Depth",
        "Outer Casing Finish",
        "Outer Bottom Casing",
    ]) {
        TRIM_OUT
    } else if is(&[
        "Inner Casing",
        "Inner Equal Sides",
        "Inner Right Width",
        "Inner Side Width",
        "Inner Head Width",
        "Inner Casing Depth",
        "Inner Casing Finish",
        "Inner Bottom Casing",
    ]) {
        TRIM_IN
    } else if kind == Kind::Angle || is(&["Handle Height"]) {
        SWING
    } else if kind == Kind::Material {
        FINISH
    } else {
        FRAME
    }
}

// Keep the operation and IFC type consistent with the number of door leaves.
// The counterpart is another native definition. Preserve common dimensions and finishes.
fn door_count(ui: &mut Ui, m: &Model, d: &mut Dialog, f: &Family) {
    let names = [m.language.word("Single Door"), m.language.word("Double Door")];
    let Some(current) = names.iter().position(|name| *name == d.family) else { return };
    let mut choice = current;
    ui.horizontal(|ui| {
        ui.add_sized([194., 21.], egui::Label::new(t(msg!("Door leaves"))));
        ui.selectable_value(&mut choice, 0, "1");
        ui.selectable_value(&mut choice, 1, "2");
    });
    if current == choice {
        return;
    }
    let name = names[choice];
    let Some(target) = m.families.get(name).filter(|x| x.category == Category::Door) else { return };
    let Some(ty) = target.types.keys().next() else { return };
    let mut set = f.types[&d.ty].clone();
    set.extend(d.edits.clone());
    set.retain(|key, _| target.parameters.iter().any(|p| &p.name == key && !p.instance && !p.reporting && p.formula.is_none()));
    d.family = name.to_owned();
    d.ty = ty.clone();
    d.edits = set;
    d.shared = false;
    d.error = None;
}

fn opening_controls(ui: &mut Ui, m: &Model, f: &Family, d: &mut Dialog) {
    if d.category == "component" || d.family.is_empty() {
        d.page = "";
        return;
    }
    let pages: Vec<_> = [SHAPE, FRAME, SWING, SILL, TRIM_OUT, TRIM_IN, FINISH]
        .into_iter()
        .filter(|&p| {
            f.parameters.iter().any(|a| {
                !a.instance
                    && !a.reporting
                    && a.formula.is_none()
                    && !matches!(a.name.as_str(), "Width" | "Height" | "Sill Height")
                    && field_page(m, &a.name, a.kind) == p
            })
        })
        .collect();
    if pages.is_empty() {
        d.page = "";
        return;
    }
    let index = pages.iter().position(|p| *p == d.page).unwrap_or(0);
    d.page = pages[index];
    ui.horizontal(|ui| {
        if ui.add_enabled(index > 0, egui::Button::new("<")).clicked() {
            d.page = pages[index - 1];
        }
        if ui.add_enabled(index + 1 < pages.len(), egui::Button::new(">")).clicked() {
            d.page = pages[index + 1];
        }
        ComboBox::from_id_salt("opening-pages").width(303.).selected_text(t(d.page)).show_ui(ui, |ui| {
            for &page in &pages {
                ui.selectable_value(&mut d.page, page, t(page));
            }
        });
        ui.weak(format!("{} / {}", pages.iter().position(|v| *v == d.page).unwrap_or_default() + 1, pages.len()));
    });
    if d.page == SHAPE {
        if d.category == "door" {
            door_count(ui, m, d, f);
        }
    }
}

fn opening_measurements(ui: &mut Ui, m: &Model, f: &Family, d: &Dialog) {
    let Some(set) = f.types.get(&d.ty) else { return };
    let length = |name: &str| {
        let p = f.parameters.iter().find(|p| p.name == name || p.name == m.language.word(name))?;
        d.edits.get(&p.name).or_else(|| set.get(&p.name)).unwrap_or(&p.value).as_f64()
    };
    let (Some(w), Some(h), Some(b)) = (length("Width"), length("Height"), length("Frame Width")) else { return };
    let h = h
        - b * if d.category == "door" { 1. } else { 2. }
        - length("Top Transom Height").unwrap_or_default()
        - length("Bottom Transom Height").unwrap_or_default();
    ui.separator();
    ui.small(t(msg!("Inside frame · mm")));
    ui.strong(format!("{:.0} × {:.0}", w - 2. * b, h));
}

pub(crate) fn material_caption<'a>(m: &Model, key: &'a str) -> &'a str {
    const NAMES: &[&str] = &[
        "Timber",
        "Metal",
        "Glass",
        "Fabric",
        "Porcelain",
        "Concrete",
        "PVC",
        "Plaster",
        "Steel",
        "Brick",
        "Insulation",
        "Sand",
        "Concrete block",
        "Screed",
        "Gypsum board",
        "Ceramic tile",
        "Roof tiles",
        "Copper",
        "Grass",
        "Gravel",
        "Wood",
        "Paving",
        "Water",
        "Pine",
        "OSB",
        "MDF",
        "Siding",
        "Marble",
    ];
    m.language.find(key, NAMES).map_or(key, |english| crate::lang::get().project().word(english))
}

fn parameter_rows(ui: &mut Ui, m: &Model, f: &Family, d: &mut Dialog, dimensions: bool) {
    let Some(set) = f.types.get(&d.ty) else { return };
    let system = d.family.is_empty();
    let fields = f.parameters.iter().filter(|p| {
        !p.instance && !p.reporting && p.formula.is_none() && p.kind != Kind::FamilyType && (!system || set.contains_key(&p.name))
    });
    let primary = fields
        .clone()
        .filter(|p| {
            p.kind == Kind::Length
                && (!f.category.hosted()
                    || ["Width", "Height", "Sill Height"].iter().any(|name| p.name == *name || p.name == m.language.word(name)))
        })
        .take(3)
        .map(|p| p.name.as_str())
        .collect::<Vec<_>>();
    let value = |name: &str, edits: &BTreeMap<String, Value>| {
        edits
            .get(name)
            .or_else(|| set.get(name))
            .or_else(|| f.parameters.iter().find(|p| p.name == name).map(|p| &p.value))
            .cloned()
            .unwrap_or_default()
    };
    let mut visible = fields.filter(|p| primary.contains(&p.name.as_str()) == dimensions).collect::<Vec<_>>();
    if !dimensions && matches!(d.page, TRIM_OUT | TRIM_IN) {
        let order = if d.page == TRIM_OUT {
            ["Outer Casing", "Outer Equal Sides", "Outer Side Width", "Outer Right Width", "Outer Head Width"]
        } else {
            ["Inner Casing", "Inner Equal Sides", "Inner Side Width", "Inner Right Width", "Inner Head Width"]
        };
        visible.sort_by_key(|p| order.iter().position(|&n| p.name == n || p.name == m.language.word(n)).unwrap_or(order.len()));
    }
    for p in visible {
        let key = &p.name;
        if !dimensions && !d.page.is_empty() && field_page(m, key, p.kind) != d.page {
            continue;
        }
        let is = |s: &str| key == s || key == m.language.word(s);
        if !dimensions
            && d.page == SHAPE
            && f.parameters.iter().any(|p| p.name == m.language.word("Top Transom Height"))
            && (is("Top Transom Height") || is("Bottom Transom Height") || is("Sash Count"))
        {
            continue;
        }
        let equal = if d.page == TRIM_OUT { "Outer Equal Sides" } else { "Inner Equal Sides" };
        let coupled = value(m.language.word(equal), &d.edits).as_bool() == Some(true);
        if !dimensions && (is("Outer Right Width") || is("Inner Right Width")) && coupled {
            continue;
        }
        let switch = match d.page {
            TRIM_OUT => Some("Outer Casing"),
            TRIM_IN => Some("Inner Casing"),
            SILL => Some("Sill Board"),
            _ => None,
        };
        let active = dimensions
            || switch.is_none_or(|name| {
                let k = m.language.word(name);
                key == k || !f.parameters.iter().any(|p| p.name == k) || value(k, &d.edits).as_bool() == Some(true)
            });
        let mut v = value(key, &d.edits);
        let old = v.clone();
        ui.push_id(key, |ui| {
            if !active {
                ui.disable();
            }
            ui.horizontal(|ui| {
                if dimensions && f.category.hosted() {
                    controls::dimension(ui, !is("Width"), is("Sill Height"), key);
                }
                ui.add_sized(
                    [
                        if dimensions {
                            if f.category.hosted() { 79. } else { 108. }
                        } else if matches!(d.page, TRIM_OUT | TRIM_IN) {
                            170.
                        } else {
                            194.
                        },
                        21.,
                    ],
                    egui::Label::new(if key == "Sill Height" && d.sill.is_none() {
                        t(msg!("Sill level"))
                    } else if key == "Sill Height" && d.sill.is_some() {
                        t("Default Sill Height")
                    } else if is("Outer Equal Sides") || is("Inner Equal Sides") {
                        t(msg!("Equal side widths"))
                    } else if is("Outer Side Width") || is("Inner Side Width") {
                        t(if coupled { msg!("Side width") } else { msg!("Left width") })
                    } else if is("Outer Right Width") || is("Inner Right Width") {
                        t(msg!("Right width"))
                    } else {
                        t(key)
                    })
                    .truncate(),
                )
                .on_hover_text(key);
                match p.kind {
                    Kind::Material => {
                        let mut text = v.as_str().unwrap_or_default().to_owned();
                        crate::attributes::material_parameter(
                            ui,
                            m,
                            if matches!(d.page, TRIM_IN | TRIM_OUT) { 128. } else { 214. },
                            &mut text,
                        );
                        if v.as_str() != Some(text.as_str()) {
                            v = json!(text);
                        }
                    }
                    Kind::Text | Kind::Url => {
                        let mut text = v.as_str().unwrap_or_default().to_owned();
                        if ui.text_edit_singleline(&mut text).changed() {
                            v = json!(text);
                        }
                    }
                    Kind::YesNo => {
                        let mut checked = v.as_bool().unwrap_or_else(|| v.as_f64().unwrap_or_default() != 0.);
                        if ui.checkbox(&mut checked, "").changed() {
                            v = json!(checked);
                        }
                    }
                    _ => {
                        let mut x = v.as_f64().unwrap_or_default();
                        let mut drag = egui::DragValue::new(&mut x).speed(1.);
                        drag = match p.kind {
                            Kind::Length => drag.suffix(" mm"),
                            Kind::Angle if f.category.hosted() => drag.range(0.0..=180.).suffix("°"),
                            Kind::Angle => drag.suffix("°"),
                            Kind::Integer if key == m.language.word("Sash Count") => drag.range(1.0..=4.0).max_decimals(0),
                            Kind::Integer => drag.max_decimals(0),
                            Kind::Number => drag.speed(0.1),
                            _ => drag,
                        };
                        if ui.add_sized([100., 21.], drag).changed() {
                            v = if p.kind == Kind::Integer { json!(x.round() as i64) } else { json!(x) };
                        }
                    }
                }
            });
        });
        if old != v {
            if d.link && dimensions && primary.len() >= 2 && primary[..2].contains(&key.as_str()) {
                let other = primary[usize::from(primary[0] == key)];
                let before = old.as_f64().unwrap_or_default();
                if before > 0.
                    && let Some(n) = value(other, &d.edits).as_f64()
                {
                    d.edits.insert(other.to_string(), json!(n * v.as_f64().unwrap_or_default() / before));
                }
            }
            d.edits.insert(key.clone(), v);
            d.error = None;
        }
    }
    if dimensions && primary.len() >= 2 && d.category == "component" {
        ui.checkbox(&mut d.link, t(msg!("Keep proportions")));
    }
}

#[derive(Default)]
struct Preview {
    swings: Vec<[[f64; 3]; 3]>,
    front: bool,
    hand: bool,
    model: bool,
    mirror: bool,
    angle: f64,
    appearance: Appearance,
}
fn colour_option(ui: &mut Ui, name: &str, colour: &mut Option<[u8; 3]>, default: [u8; 3]) {
    ui.horizontal(|ui| {
        let mut enabled = colour.is_some();
        if ui.checkbox(&mut enabled, name).changed() {
            *colour = enabled.then_some(default);
        }
        if let Some(rgb) = colour {
            crate::colour::srgb(ui, rgb);
        }
    });
}

fn preview(ui: &mut Ui, m: &Model, d: &Preview, pieces: &[Piece], marks: &[Mark], height: f32, pick: Option<&mut Option<usize>>) {
    let (r, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), if pick.is_some() { Sense::click() } else { Sense::hover() });
    let p = ui.painter_at(r);
    p.rect(r, 0., pal().surface, Stroke::new(1., pal().border), StrokeKind::Inside);
    let angle = d.angle.to_radians();
    let (sin, cos) = angle.sin_cos();
    let proj = |[x, y, z]: [f64; 3]| {
        let x = if d.hand { -x } else { x };
        let y = if d.mirror { -y } else { y };
        let (x, y) = (x * cos - y * sin, x * sin + y * cos);
        if d.front {
            [x, -z, -y]
        } else if d.model {
            [(x + y) * 0.866, (x - y) * 0.5 - z, x - y + z]
        } else {
            [x, -y, z]
        }
    };
    let mut bounds = Rect::NOTHING;
    let mut include = |v: [f64; 3]| {
        let [x, y, _] = proj(v);
        bounds.extend_with(pos2(x as f32, y as f32));
    };
    for piece in pieces {
        for v in piece.tris.iter().flatten() {
            include(*v);
        }
    }
    if !d.model {
        for mark in marks {
            if let Mark::Line(path) = mark {
                for a in path {
                    include([a.0, a.1, 0.]);
                }
            }
        }
    }
    if !bounds.is_finite() || bounds.is_negative() {
        return;
    }
    let scale = ((r.width() - 28.) / bounds.width().max(1.)).min((r.height() - 28.) / bounds.height().max(1.));
    let screen = |v: [f64; 3]| {
        let [x, y, _] = proj(v);
        r.center() + (pos2(x as f32, y as f32) - bounds.center()) * scale
    };
    let colour = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
    let pen = Stroke::new(1.35, d.appearance.pen.map_or(pal().text, colour));
    if d.model {
        let mut tris = Vec::new();
        for piece in pieces {
            let rgb = d.appearance.surface.or_else(|| m.materials.get(&piece.material).map(|v| v.color)).unwrap_or([184, 173, 153]);
            for tri in &piece.tris {
                let depth = tri.iter().map(|v| proj(*v)[2]).sum::<f64>();
                let points = tri.map(screen);
                let a = points[1] - points[0];
                let b = points[2] - points[0];
                if (a.x * b.y - a.y * b.x > 0.) != (d.mirror ^ d.hand) {
                    continue;
                }
                let [a, b, c] = *tri;
                let u = std::array::from_fn::<_, 3, _>(|i| b[i] - a[i]);
                let v = std::array::from_fn::<_, 3, _>(|i| c[i] - a[i]);
                let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                let light = 0.63 + 0.36 * (n[2] + n[1] * 0.55).abs() / n.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-8);
                tris.push((depth, points, colour(rgb.map(|x| (x as f64 * light) as u8))));
            }
        }
        tris.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Draw a single mesh. Outlining individual triangles leaves spikes at acute corners.
        let mut mesh = egui::Mesh::default();
        for (_, points, c) in tris {
            let base = mesh.vertices.len() as u32;
            for pt in points {
                mesh.colored_vertex(pt, c);
            }
            mesh.add_triangle(base, base + 1, base + 2);
        }
        p.add(egui::Shape::mesh(mesh));
        for line in &d.swings {
            p.line(line.map(screen).to_vec(), Stroke::new(1.15, Color32::from_rgb(212, 101, 43)));
        }
    } else {
        let path = |pts: &[P2]| pts.iter().map(|a| screen([a.0, a.1, 0.])).collect::<Vec<_>>();
        for piece in pieces {
            p.add(egui::Shape::closed_line(path(&piece.outline), pen));
        }
        for mark in marks {
            if let Mark::Line(pts) = mark {
                p.add(egui::Shape::line(path(pts), pen));
            }
        }
        if let Some(anchor) = pick {
            let mut extent = Rect::NOTHING;
            for a in pieces.iter().flat_map(|piece| &piece.outline) {
                extent.extend_with(pos2(a.0 as f32, if d.mirror { -a.1 as f32 } else { a.1 as f32 }));
            }
            if extent.is_finite() && !extent.is_negative() {
                let nodes: [Pos2; 9] = std::array::from_fn(|i| {
                    let x = extent.left() + extent.width() * (i % 3) as f32 * 0.5;
                    let y = extent.bottom() - extent.height() * (i / 3) as f32 * 0.5;
                    screen([x as f64, if d.mirror { -y as f64 } else { y as f64 }, 0.])
                });
                let nearest = ui.input(|i| i.pointer.hover_pos()).and_then(|pt| {
                    nodes
                        .iter()
                        .enumerate()
                        .map(|(i, a)| (i, pt.distance(*a)))
                        .filter(|(_, r)| *r < 9.)
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|(i, _)| i)
                });
                if let Some(i) = nearest {
                    response.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
                    if response.clicked() {
                        *anchor = Some(i);
                    }
                }
                let ink = Color32::from_rgb(28, 114, 200);
                for (i, pt) in nodes.iter().enumerate() {
                    let size = if nearest == Some(i) { 5.5 } else { 3.5 };
                    let stroke = Stroke::new(1.6, ink);
                    for dy in [-size, size] {
                        let v = vec2(size, dy);
                        p.line_segment([*pt - v, *pt + v], stroke);
                    }
                }
                let active = anchor.map_or_else(|| screen([0.; 3]), |n| nodes[n]);
                p.rect_stroke(Rect::from_center_size(active, vec2(12., 12.)), 0., Stroke::new(2., ink), StrokeKind::Inside);
            }
        }
    }
}
