//! Source properties are edited once for all placements. The imported metadata
//! remains available even when a projection has no live counterpart.
use super::*;
use openarchistudio_core::{
    graphics::{self, Detail, Group},
    ids::Guid,
};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Edit {
    name: String,
    pub(super) options: Option<Guid>,
    structure: graphics::StructureDisplay,
    dimension_format: Option<openarchistudio_core::dims::DimensionFormat>,
    code: Option<String>,
    code_mode: usize,
    from_source: bool,
    design: std::collections::BTreeMap<String, String>,
    zoom: Option<[P2; 2]>,
    original_zoom: Option<[P2; 2]>,
    original_rotation: f64,
    rotation: f64,
    current_zoom: bool,
    ignore: bool,
    fit: bool,
    scale: f64,
    detail: Detail,
    style: graphics::VisualStyle,
    edges: bool,
    pub(super) filter: Option<filters::Filter>,
    sun: graphics::Sun,
    projection: graphics::Projection,
    reference: String,
    angles: [f64; 2],
    filter_all: bool,
    edit_angles: bool,
    replace: bool,
    selected_only: bool,
}

fn projection_pen(ui: &mut egui::Ui, m: &Model, key: u32, label: &str, value: &mut Option<u8>) {
    ui.horizontal(|ui| {
        let mut uniform = value.is_some();
        if ui.checkbox(&mut uniform, t(label)).changed() {
            *value = uniform.then_some(1);
        }
        if let Some(number) = value {
            indexed_pen(ui, m, key, number);
        }
    });
}
fn indexed_pen(ui: &mut egui::Ui, m: &Model, key: u32, number: &mut u8) {
    let set = m.pens_of(key);
    crate::pen_palette::pen_field_u8(ui, set, t(msg!("Pen")), None, number, &[]);
    if let Some(pen) = set.entry(*number) {
        ui.label(format!("{:.2} mm", pen.mm));
    }
}

impl BimApp {
    pub(crate) fn edit_working_3d(&mut self) {
        let mut preview = self.session.model.clone();
        let id = std::sync::Arc::make_mut(&mut preview).insert(Element::View3D(openarchistudio_core::model::View3D::default_view()));
        self.edit_source_view(preview.guid(id));
        if let Some(d) = &mut self.select_title_block {
            d.working_3d = Some(preview);
        }
    }

    pub(crate) fn edit_source_view(&mut self, source: Guid) {
        self.open_select_title_block(None);
        if let Some(d) = &mut self.select_title_block {
            d.source = Some(source);
        }
    }
}

impl SelectTitleBlock {
    pub(super) fn view_panel(&mut self, ui: &mut egui::Ui, m: &Model, key: Guid, app: &BimApp) {
        let original = m.browser.sources.iter().find(|v| v.id == key);
        let id = m.elements.id(key);
        let live = id.and_then(|id| graphics::graphics_of(m, id).map(|g| (id, g)));
        let name = m.view_name(key).or_else(|| original.map(|v| v.name.as_str())).unwrap_or("—");
        let document = match m.elements.get(key) {
            Some(Element::View3D(v)) => v.document.as_ref().map(|d| (v, d)),
            _ => None,
        };
        let draft = live.map(|(id, g)| {
            self.view_edits.entry(id).or_insert_with(|| Edit {
                name: name.to_string(),
                code: g.view_code.clone(),
                code_mode: match g.view_code.as_deref() {
                    None => 0,
                    Some("") => 1,
                    Some(_) => 2,
                },
                from_source: g.view_name_from_source,
                options: g.model_options_id,
                structure: g.structure,
                dimension_format: g.dimension_format,
                design: g.options.clone(),
                zoom: g.zoom,
                original_zoom: g.zoom,
                original_rotation: g.rotation,
                rotation: g.rotation,
                fit: g.zoom_fit,
                ignore: g.zoom_ignore,
                current_zoom: false,
                scale: graphics::scale_of(m, id),
                detail: g.detail,
                sun: g.sun,
                projection: g.projection.clone(),
                style: g.resolved(m).style,
                reference: document.map(|(_, d)| d.reference.clone()).unwrap_or_default(),
                angles: document.map_or([0., 0.], |(v, _)| [v.azimuth, v.elevation]),
                filter_all: false,
                filter: matches!(m.elements.get(id), Some(Element::View3D(_))).then(|| filters::Filter::of(m, id, &g.resolved(m))),
                edit_angles: false,
                replace: false,
                selected_only: false,
                edges: matches!(m.elements.get(id),Some(Element::View3D(v)) if v.display.edges),
            })
        });
        let mut draft = draft;
        if document.is_none()
            && let (Some((id, g)), Some(entry)) = (live, draft.as_deref_mut())
        {
            ui.horizontal(|ui| {
                let from = app.graphic_view().and_then(|v| v.as_u64().or_else(|| app.active_3d()));
                if ui.add_enabled(from.is_some(), egui::Button::new(t(msg!("Get current window settings")))).clicked()
                    && let Some(src) = from
                    && let Some(saved) = graphics::graphics_of(m, src)
                {
                    let source = saved.resolved(m);
                    self.source_combos.insert(id, m.layer_combination(src));
                    self.pen_sets.insert(id, m.pen_set(src));
                    self.graphic_sets.insert(id, m.project_layers.overrides.assigned.get(&m.guid(src)).copied());
                    if g.controlled_by(m, Group::Phase).is_none() {
                        self.renovation_sets.insert(id, m.renovation_name(m.guid(src)).map(str::to_owned));
                    }
                    if !matches!(m.elements.get(id), Some(Element::View3D(_))) && g.controlled_by(m, Group::Scale).is_none() {
                        entry.scale = graphics::scale_of(m, src);
                    }
                    if g.controlled_by(m, Group::Detail).is_none() {
                        entry.detail = source.detail;
                    }
                    if g.controlled_by(m, Group::Options).is_none() {
                        entry.design = source.options.clone();
                    }
                    entry.structure = source.structure;
                    entry.dimension_format = source.dimension_format;
                    entry.options = source.model_options_id.or(if matches!(m.elements.get(src), Some(Element::View3D(_))) {
                        self.options.model
                    } else {
                        self.options.plan
                    });
                    if let (Some(Element::View3D(v)), Some(Element::View3D(_))) = (m.elements.get(src), m.elements.get(id)) {
                        if g.controlled_by(m, Group::Style).is_none() {
                            entry.style = source.style;
                        }
                        if let Some(filter) = &mut entry.filter {
                            filter.take_from(filters::Filter::of(m, src, &source), g.controlled_by(m, Group::Categories).is_none());
                        }
                        entry.edges = v.display.edges;
                        entry.sun = source.sun;
                        entry.projection = source.projection.clone();
                    }
                    if m.plan_level(src).is_some() && m.plan_level(id).is_some() {
                        if g.controlled_by(m, Group::Range).is_none() {
                            self.ranges.insert(id, m.view_range_of(src));
                        }
                        if let Some((frame, rotation)) = capture(app, m, src) {
                            entry.zoom = Some(frame);
                            entry.rotation = rotation;
                            entry.fit = false;
                            entry.current_zoom = true;
                        }
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(format!("{} 1", t(msg!("Editable views"))));
                });
            });
        }
        section(ui, if document.is_some() { msg!("General data") } else { msg!("Identification") }, true, |ui| {
            if document.is_some()
                && let Some(entry) = draft.as_deref_mut()
            {
                ui.horizontal(|ui| {
                    value_label(ui, t(msg!("Reference ID")));
                    ui.add_sized([ui.available_width() - 2., 22.], egui::TextEdit::singleline(&mut entry.reference));
                });
            } else if let Some(entry) = draft.as_deref_mut() {
                code_control(ui, &mut entry.code, &mut entry.code_mode, original.map_or("", |s| s.code.as_str()));
            } else if let Some(source) = original {
                field(ui, "ID", if source.code.is_empty() { "—" } else { &source.code });
                field(ui, "Folder", &source.folder);
            }
            if let Some(entry) = draft.as_deref_mut() {
                ui.horizontal(|ui| {
                    if let Some(level) = m.plan_view(key).and_then(|v| m.level(v.level)) {
                        caption(ui, 106., t("Name"));
                        crate::dropdown::sized(ui, "name-source", 134.)
                            .selected_text(if entry.from_source { t(msg!("From source")) } else { t("Custom") })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut entry.from_source, true, t(msg!("From source")));
                                ui.selectable_value(&mut entry.from_source, false, t("Custom"));
                            });
                        if entry.from_source {
                            ui.label(&level.name);
                            return;
                        }
                    } else {
                        caption(ui, 106., t("Name"));
                    }
                    ui.add_sized([ui.available_width() - 2., 22.], egui::TextEdit::singleline(&mut entry.name));
                });
            } else {
                field(ui, "Name", name);
            }
            let source = m.plan_view(key).and_then(|v| m.view_name(v.level)).or_else(|| original.map(|v| v.kind.as_str())).unwrap_or(name);
            if let Some((v, _)) = document {
                field(ui, "Source", if v.camera.is_some() { t("Perspective") } else { t(msg!("Axonometry")) });
                field(ui, "Status", t(msg!("Automatically rebuilt model")));
            } else {
                field(ui, "Source", source);
            }
        });
        if let (Some((id, g)), Some(entry)) = (live, draft) {
            if let Some((v, doc)) = document {
                section(ui, msg!("3D Projection"), true, |ui| {
                    if let Some(members) = &doc.members {
                        field(ui, msg!("Isolated elements"), &members.len().to_string());
                    } else {
                        field(ui, "Source", t(msg!("Entire model")));
                    }
                    let [a, b] = doc.bounds;
                    field(ui, "Size", &format!("{:.1} × {:.1} mm", b.0 - a.0, b.1 - a.1));
                    ui.add_enabled_ui(!entry.replace, |ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .add_sized([206., 22.], egui::Button::new(t(msg!("Projection settings"))).selected(entry.edit_angles))
                                .clicked()
                            {
                                entry.edit_angles = !entry.edit_angles;
                            }
                            if doc.members.is_some() {
                                ui.checkbox(&mut entry.filter_all, t(msg!("Show entire model")));
                            }
                        });
                        if entry.edit_angles {
                            ui.horizontal(|ui| {
                                ui.label(t(msg!("View azimuth")));
                                ui.add(egui::DragValue::new(&mut entry.angles[0]).speed(0.5).range(-360.0..=360.).suffix("°"));
                                ui.label(t("Altitude"));
                                ui.add(egui::DragValue::new(&mut entry.angles[1]).speed(0.5).range(-89.0..=89.).suffix("°"));
                            });
                        }
                    });
                    if let Some((frame, selected, _)) = &self.projection {
                        ui.checkbox(&mut entry.replace, t(msg!("Redefine projection and visible elements from the 3D window")));
                        if entry.replace {
                            ui.horizontal(|ui| {
                                ui.label(t("Projection"));
                                ui.label(format!(
                                    "{:.1}° / {:.1}°",
                                    frame["azimuth"].as_f64().unwrap_or(v.azimuth),
                                    frame["elevation"].as_f64().unwrap_or(v.elevation)
                                ));
                                ui.add_enabled(
                                    !selected.is_empty(),
                                    egui::Checkbox::new(
                                        &mut entry.selected_only,
                                        format!("{} ({})", t(msg!("Selection only")), selected.len()),
                                    ),
                                );
                            });
                        }
                    }
                });
            }
            section(ui, msg!("General"), document.is_none(), |ui| {
                ui.horizontal(|ui| {
                    value_label(ui, t(msg!("Layer Combination")));
                    let combo = self.source_combos.entry(id).or_insert_with(|| m.layer_combination(id));
                    layout_combo(ui, m, id, combo);
                });
                if !matches!(m.elements.get(id), Some(Element::View3D(_))) {
                    ui.horizontal(|ui| {
                        value_label(ui, t("View Scale"));
                        ui.add_enabled_ui(g.controlled_by(m, Group::Scale).is_none(), |ui| {
                            ui.add_sized([92., 22.], egui::DragValue::new(&mut entry.scale).speed(1.).range(1.0..=100000.).prefix("1:"));
                            for n in [20, 50, 100, 200] {
                                if ui.small_button(format!("1:{n}")).clicked() {
                                    entry.scale = n as f64;
                                }
                            }
                        });
                    });
                }
                ui.horizontal(|ui| {
                    use graphics::StructureDisplay::*;
                    value_label(ui, t(msg!("Partial Structure Display")));
                    let labels = [
                        (EntireModel, msg!("Entire model")),
                        (WithoutFinishes, msg!("Without finishes")),
                        (CoreOnly, msg!("Core only")),
                        (LoadBearingCoreOnly, msg!("Core of load-bearing elements only")),
                    ];
                    let text = labels.iter().find(|(k, _)| *k == entry.structure).map_or("", |(_, s)| *s);
                    crate::dropdown::field(ui, ("structure", id)).selected_text(t(text)).show_ui(ui, |ui| {
                        for (key, name) in labels {
                            ui.selectable_value(&mut entry.structure, key, t(name));
                        }
                    });
                });
                ui.horizontal(|ui| {
                    value_label(ui, t(msg!("Detail Level")));
                    ui.add_enabled_ui(g.controlled_by(m, Group::Detail).is_none(), |ui| {
                        crate::dropdown::field(ui, ("detail", id)).selected_text(t(entry.detail.name())).show_ui(ui, |ui| {
                            for v in Detail::ALL {
                                ui.selectable_value(&mut entry.detail, v, t(v.name()));
                            }
                        });
                    });
                });
                ui.horizontal(|ui| {
                    value_label(ui, t(msg!("Pen set")));
                    let value =
                        self.pen_sets.entry(id).or_insert_with(|| m.pen_sets.assigned.get(&m.guid(id)).copied().unwrap_or_default());
                    crate::pen_sets::combo(ui, m, id, value, false);
                });
                ui.horizontal(|ui| {
                    caption(ui, 193., t(msg!("Model View Options")));
                    let model = matches!(m.elements.get(id), Some(Element::View3D(_)));
                    options::combo(ui, &self.options, &mut entry.options, model, column_width(ui));
                    if ui.add_sized([EDIT_BUTTON, 22.], egui::Button::new("…")).on_hover_text(t(msg!("Model View Options"))).clicked() {
                        let current = entry.options.or(if model { self.options.model } else { self.options.plan });
                        self.options_editor = Some(options::Editor::for_view(&self.options, id, current));
                    }
                });

                ui.horizontal(|ui| {
                    value_label(ui, t(msg!("Graphic Overrides")));
                    let value =
                        self.graphic_sets.entry(id).or_insert_with(|| m.project_layers.overrides.assigned.get(&m.guid(id)).copied());
                    crate::graphic_overrides::combo(ui, m, id, value, false);
                });
                ui.horizontal(|ui| {
                    value_label(ui, t(msg!("Renovation")));
                    let value = self.renovation_sets.entry(id).or_insert_with(|| m.renovation_name(m.guid(id)).map(str::to_owned));
                    ui.add_enabled_ui(g.controlled_by(m, Group::Phase).is_none(), |ui| crate::renovation::combo(ui, m, id, value, false));
                });
            });
            if !m.option_sets.is_empty() {
                section(ui, msg!("Design Options"), true, |ui| {
                    ui.add_enabled_ui(g.controlled_by(m, Group::Options).is_none(), |ui| {
                        for (name, set) in &m.option_sets {
                            ui.horizontal(|ui| {
                                value_label(ui, name);
                                let mut selected = entry.design.get(name).cloned();
                                crate::dropdown::field(ui, ("design", name))
                                    .selected_text(selected.as_ref().unwrap_or(&set.primary))
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut selected, None, format!("{} · {}", set.primary, t("Default")));
                                        for choice in &set.options {
                                            ui.selectable_value(&mut selected, Some(choice.clone()), choice);
                                        }
                                    });
                                if let Some(value) = selected {
                                    entry.design.insert(name.clone(), value);
                                } else {
                                    entry.design.remove(name);
                                }
                            });
                        }
                    });
                });
            }
            if !matches!(m.elements.get(id), Some(Element::View3D(_))) {
                section(ui, msg!("2D / 3D Documents"), true, |ui| {
                    let plan = m.plan_level(id);
                    if let Some(level) = plan
                        && ui
                            .add_enabled(
                                g.controlled_by(m, Group::Range).is_none() && m.plan_source(id) == m.guid(id),
                                egui::Button::new(t(msg!("Floor plan cut plane…"))).min_size(egui::vec2(ui.available_width() - 2., 24.)),
                            )
                            .clicked()
                    {
                        let value = self.ranges.get(&id).cloned().unwrap_or_else(|| m.view_range_of(id));
                        self.range_editor =
                            Some((id, crate::viewrange::RangeForm::new(m, &value, crate::viewrange::Mode::Plan(m.guid(level)))));
                    }
                    dimension_format(ui, entry);
                    zoom_row(ui, entry, capture(app, m, id), plan.is_some());
                });
            }

            if matches!(m.elements.get(id), Some(Element::View3D(_))) {
                section(ui, if document.is_some() { msg!("Model Display") } else { msg!("3D only") }, true, |ui| {
                    if let Some(Element::View3D(v)) = m.elements.get(id) {
                        if let Some(filter) = &entry.filter
                            && ui
                                .add(
                                    egui::Button::new(t(msg!("Filter and Cut Elements in 3D…")))
                                        .min_size(egui::vec2(ui.available_width() - 2., 24.)),
                                )
                                .clicked()
                        {
                            self.filter_editor = Some(filters::Dialog { id, filter: filter.clone(), search: String::new() });
                        }
                        let key = self.pen_sets.get(&id).copied().filter(|n| *n != 0).unwrap_or_else(|| m.pen_set(id));
                        if v.document.is_some() {
                            ui.strong(t(msg!("Cut elements")));
                            ui.push_id("cut", |ui| {
                                ui.checkbox(&mut entry.projection.cut_fill, t(msg!("Cut surface fill")));
                                projection_pen(ui, m, key, msg!("Uniform cut pen"), &mut entry.projection.cut_pen);
                            });
                            ui.separator();
                        }
                        ui.horizontal(|ui| {
                            value_label(ui, if v.document.is_some() { t(msg!("Visible elements")) } else { t(msg!("3D Style")) });
                            ui.add_enabled_ui(g.controlled_by(m, Group::Style).is_none(), |ui| {
                                crate::dropdown::field(ui, ("surface-style", id)).selected_text(t(entry.style.name())).show_ui(ui, |ui| {
                                    for style in graphics::VisualStyle::ALL {
                                        ui.selectable_value(&mut entry.style, style, t(style.name()));
                                    }
                                });
                            });
                        });
                        ui.horizontal(|ui| {
                            value_label(ui, "");
                            ui.add_enabled(
                                entry.style == graphics::VisualStyle::Shaded,
                                egui::Checkbox::new(&mut entry.edges, t("Show Edges")),
                            );
                        });
                        if v.document.is_some() {
                            ui.push_id("visible", |ui| {
                                ui.add_enabled(
                                    entry.style == graphics::VisualStyle::Shaded,
                                    egui::Checkbox::new(&mut entry.projection.shaded_fill, t(msg!("Shade surface colours"))),
                                );
                                projection_pen(ui, m, key, msg!("Uniform outline pen"), &mut entry.projection.outline_pen);
                                ui.checkbox(&mut entry.projection.transparency, t("Transparency"));
                            });
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut entry.projection.hidden_edges, t(msg!("Hidden edges")));
                                if entry.projection.hidden_edges {
                                    let style = &mut entry.projection.hidden_style;
                                    crate::dropdown::field(ui, ("hidden-style", id))
                                        .selected_text(style.as_deref().unwrap_or(t("Automatic")))
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(style, None, t("Automatic"));
                                            for name in m.line_styles.keys() {
                                                ui.selectable_value(style, Some(name.clone()), name);
                                            }
                                        });
                                    indexed_pen(ui, m, key, &mut entry.projection.hidden_pen);
                                }
                            });
                            ui.separator();
                        }
                    }
                    if matches!(m.elements.get(id), Some(Element::View3D(_))) {
                        let source = self
                            .projection
                            .as_ref()
                            .and_then(|(frame, _, sun)| (frame["view"].as_u64() != Some(id)).then_some(*sun))
                            .or_else(|| {
                                let window = m.default_3d().filter(|v| *v != id)?;
                                Some(graphics::graphics_of(m, window)?.sun)
                            });
                        ui.horizontal_wrapped(|ui| {
                            ui.label(t(msg!("Sun position saved with this view")));
                            if let Some(sun) = source
                                && ui.small_button(t(msg!("Copy sun position from the 3D window"))).clicked()
                            {
                                entry.sun.azimuth = sun.azimuth;
                                entry.sun.altitude = sun.altitude;
                            }
                        });
                    }
                    crate::display::solar(ui, &mut entry.sun);
                });
            }
        } else if original.is_some() {
            ui.colored_label(crate::pal().error, t(msg!("Only the source settings are available for this view.")));
        }
        if let Some(src) = original {
            section(ui, msg!("Original settings"), false, |ui| {
                field(ui, "Scale", &format!("1:{}", src.scale));
                for (title, value) in [
                    (msg!("Layer Combination"), &src.layers),
                    (msg!("Pen set"), &src.pens),
                    (msg!("Model view"), &src.model_options),
                    (msg!("Graphic Overrides"), &src.overrides),
                    (msg!("Renovation"), &src.renovation),
                    (msg!("Dimensions"), &src.dimensions),
                ] {
                    field(ui, title, if value.is_empty() { "—" } else { value });
                }
                if let Some([a, b]) = src.zoom {
                    field(ui, "Zoom", &format!("{:.1}, {:.1}  –  {:.1}, {:.1} mm", a.0, a.1, b.0, b.1));
                }
            });
        }
        section(ui, msg!("Drawing placement"), false, |ui| {
            for (_, e) in m.elements.iter() {
                if let Element::Viewport(v) = e
                    && v.view == key
                    && let Some(s) = m.sheet(v.sheet)
                {
                    field(ui, &s.number, &format!("{} · 1:{:.2} · {:.1}°", s.name, v.scale, v.angle));
                }
            }
            if live.is_none()
                && let Some(src) = original
            {
                for p in &src.placements {
                    if let Some(s) = m.sheet(p.sheet) {
                        field(ui, &s.number, &format!("{} · 1:{:.2} · {:.1}°", s.name, p.scale, p.angle));
                    }
                }
            }
        });
    }

    pub(super) fn view_commands(&self, m: &Model, out: &mut Vec<(&str, serde_json::Value)>) {
        let start = out.len();
        if self.options != m.model_options {
            out.push(("model_options", json!({"catalogue":self.options})));
        }
        for (&id, value) in &self.ranges {
            if &m.view_range_of(id) != value {
                out.push(("modify", json!({"ids":[id],"view_range":crate::viewrange::range_json(value)})));
            }
        }
        for (&id, entry) in &self.view_edits {
            if let Some(g) = graphics::graphics_of(m, id) {
                let mut patch = json!({"view":id});
                if entry.dimension_format != g.dimension_format {
                    patch["dimension_format"] = json!(entry.dimension_format);
                }
                if entry.structure != g.structure {
                    patch["structure"] = json!(entry.structure);
                }
                if entry.from_source != g.view_name_from_source {
                    patch["view_name_from_source"] = json!(entry.from_source);
                }
                if entry.code != g.view_code {
                    patch["view_code"] = json!(entry.code);
                }
                if entry.options != g.model_options_id {
                    patch["model_options"] = json!(entry.options);
                }
                if entry.design != g.options {
                    for key in m.option_sets.keys() {
                        if entry.design.get(key) != g.options.get(key) {
                            patch["options"][key] = json!(entry.design.get(key));
                        }
                    }
                }
                if entry.zoom != g.zoom || entry.rotation != g.rotation || entry.ignore != g.zoom_ignore || entry.fit != g.zoom_fit {
                    patch["zoom"] = json!(entry.zoom);
                    patch["rotation"] = json!(entry.rotation);
                    patch["zoom_ignore"] = json!(entry.ignore);
                    patch["zoom_fit"] = json!(entry.fit);
                }
                if patch.as_object().is_some_and(|o| o.len() > 1) {
                    out.push(("graphics", patch));
                }
                if entry.replace
                    && let Some((frame, selected, _)) = &self.projection
                {
                    let mut capture = frame.clone();
                    capture["replace"] = json!(id);
                    capture["reference"] = json!(entry.reference);
                    if entry.selected_only && !selected.is_empty() {
                        capture["ids"] = json!(selected);
                    }
                    out.push(("document_3d", capture));
                } else if let Some(Element::View3D(v)) = m.elements.get(id)
                    && let Some(doc) = &v.document
                {
                    let changed = entry.angles != [v.azimuth, v.elevation];
                    if changed || entry.reference != doc.reference || entry.filter_all {
                        let mut params = json!({"view":id,"replace":id,"reference":entry.reference});
                        if changed {
                            let [a, b] = doc.bounds;
                            params["azimuth"] = json!(entry.angles[0]);
                            params["elevation"] = json!(entry.angles[1]);
                            params["width"] = json!(b.0 - a.0);
                            params["height"] = json!(b.1 - a.1);
                        }
                        if entry.filter_all {
                            params["ids"] = serde_json::Value::Null;
                        }
                        out.push(("document_3d", params));
                    }
                }
                if entry.sun != g.sun || entry.projection != g.projection {
                    out.push(("graphics", json!({"view":id,"sun":entry.sun,"projection":entry.projection})));
                }
                if let Some(Element::View3D(v)) = m.elements.get(id) {
                    if let Some(filter) = &entry.filter {
                        filter.changes(&filters::Filter::of(m, id, &g.resolved(m)), id, out);
                    }
                    if v.display.edges != entry.edges {
                        out.push(("graphic_display_options", json!({"view":id,"edges":entry.edges})));
                    }
                    if entry.style != g.resolved(m).style {
                        out.push(("visual_style", json!({"view":id,"style":entry.style.name()})));
                    }
                }
                if !entry.from_source && entry.name.trim() != m.view_name(id).unwrap_or_default() {
                    let args = if m.level(id).is_some() {
                        json!({"level":id,"plan":"floor","rename":entry.name.trim()})
                    } else {
                        json!({"id":id,"rename":entry.name.trim()})
                    };
                    out.push(("rename", args));
                }
                if entry.scale != graphics::scale_of(m, id) {
                    out.push(("scale", json!({"view":id,"scale":entry.scale})));
                }
                if g.detail != entry.detail {
                    out.push(("detail", json!({"view":id,"detail":entry.detail.name()})));
                }
            }
        }
        for (&view, &key) in &self.source_combos {
            if key != m.layer_combination(view) {
                out.push(("layers", json!({"view":view,"combination":key})));
            }
        }
        for (&id, value) in &self.renovation_sets {
            let old = if matches!(m.elements.get(id), Some(Element::Viewport(_))) {
                m.project_layers.overrides.drawing_filters.get(&m.guid(id)).map(String::as_str)
            } else {
                m.renovation_name(m.guid(id))
            };
            if value.as_deref() != old {
                out.push(("renovation_filters", json!({"target":id,"set":value})));
            }
        }
        for (&id, &key) in &self.graphic_sets {
            if key != m.project_layers.overrides.assigned.get(&m.guid(id)).copied() {
                out.push(("graphic_overrides", json!({"target":id,"set":key})));
            }
        }
        for (&id, &key) in &self.pen_sets {
            if key != m.pen_sets.assigned.get(&m.guid(id)).copied().unwrap_or_default() {
                let target = if matches!(m.elements.get(id), Some(Element::Viewport(_) | Element::Image(_))) { "drawing" } else { "view" };
                out.push(("pen_sets", json!({(target):id,"set":key})));
            }
        }
        if self.working_3d.is_some() {
            // The preview's temporary id must never escape, including in a shared project.
            let batch = &mut out[start..];
            for (cmd, params) in batch.iter_mut() {
                match *cmd {
                    "model_options" => continue,
                    "rename" => {
                        if let Some(fields) = params.as_object_mut() {
                            fields.remove("id");
                            fields.insert("view".into(), json!("{3D}"));
                        }
                    }
                    "renovation_filters" | "graphic_overrides" => params["target"] = json!("{3D}"),
                    _ => params["view"] = json!("{3D}"),
                }
            }
            batch.sort_by_key(|(cmd, _)| *cmd == "rename");
        }
    }
}

impl BimApp {
    pub(super) fn saved_range_dialog(&mut self, ctx: &Context, mut d: SelectTitleBlock, id: Id, mut form: crate::viewrange::RangeForm) {
        let (mut apply, mut cancel) = (false, false);
        let r = Modal::new(UiId::new("source-plane"), t(msg!("Floor plan cut plane"))).width(748.).show(ctx, |ui| {
            crate::popup::body_salted(ui, id, |ui| {
                form.show(ui, &self.session.model);
                if let Some(e) = &d.error {
                    ui.colored_label(crate::pal().error, e);
                }
            });
            crate::popup::footer(ui, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    apply = ui.add_sized([90., 24.], egui::Button::new(t("OK"))).clicked();
                    cancel = ui.add_sized([90., 24.], egui::Button::new(t("Cancel"))).clicked();
                });
            });
        });
        d.error = None;
        if apply {
            match form.range(&self.session.model) {
                Ok(value) => {
                    d.ranges.insert(id, value);
                }
                Err(e) => {
                    d.error = Some(e);
                    d.range_editor = Some((id, form));
                }
            }
        } else if !cancel && !r.should_close() {
            d.range_editor = Some((id, form));
        }
        self.select_title_block = Some(d);
    }
}

fn capture(app: &BimApp, m: &Model, id: Id) -> Option<([P2; 2], f64)> {
    let view = app.canvas.view(id)?;
    if view.width == 0 || view.height == 0 || !view.scale.is_finite() || view.scale <= 0. {
        return None;
    }
    let half = P2(f64::from(view.width), f64::from(view.height)) * (0.5 / view.scale);
    let centre = P2(view.cx, view.cy);
    let angle = if m.plan_level(id).is_some() {
        let base = openarchistudio_core::render::view_angle(m, id) - graphics::graphics_of(m, id)?.rotation;
        (view.angle - base) % 360.
    } else {
        0.
    };
    Some(([centre - half, centre + half], angle))
}

fn code_control(ui: &mut egui::Ui, code: &mut Option<String>, chosen: &mut usize, parent: &str) {
    ui.horizontal(|ui| {
        caption(ui, 106., t("ID"));
        let inherited = t(msg!("From source"));
        let mut mode = *chosen;
        let old = mode;
        let names = [inherited, t("None"), t("Custom")];
        crate::dropdown::sized(ui, "view-id-mode", 134.).selected_text(names[mode]).show_ui(ui, |ui| {
            for (i, name) in names.iter().enumerate() {
                ui.selectable_value(&mut mode, i, *name);
            }
        });
        if mode != old {
            *chosen = mode;
            *code = match mode {
                0 => None,
                1 => Some(String::new()),
                _ => Some(if parent.is_empty() { "01" } else { parent }.to_owned()),
            };
        }
        if let Some(text) = code.as_mut() {
            ui.add_enabled(mode == 2, egui::TextEdit::singleline(text).desired_width(ui.available_width() - 5.));
        } else {
            ui.label(if parent.is_empty() { "—" } else { parent });
        }
    });
}

// All value cells end on the same edge. Reserve the button gutter even
// on rows without a secondary action.
const EDIT_BUTTON: f32 = 26.;
fn column_width(ui: &egui::Ui) -> f32 {
    (ui.available_width() - ui.spacing().item_spacing.x - EDIT_BUTTON).max(0.)
}

fn value_label(ui: &mut egui::Ui, name: &str) {
    ui.set_max_width(column_width(ui));
    caption(ui, 193., name);
}

fn dimension_format(ui: &mut egui::Ui, entry: &mut Edit) {
    use openarchistudio_core::{dims::DimensionFormat, units::Units};
    ui.horizontal(|ui| {
        value_label(ui, t(msg!("Dimension standard")));
        let mut units = entry.dimension_format.map(|f| f.units);
        let title = units.map_or_else(|| t(msg!("Project settings")), |u| t(u.label()));
        crate::dropdown::field(ui, "drawing-units").selected_text(title).show_ui(ui, |ui| {
            ui.selectable_value(&mut units, None, t(msg!("Project settings")));
            for u in Units::ALL {
                ui.selectable_value(&mut units, Some(u), t(u.label()));
            }
        });
        if units != entry.dimension_format.map(|f| f.units) {
            entry.dimension_format = units.map(|units| DimensionFormat { units, decimals: None, trim_zeros: false });
        }
    });
    if let Some(fmt) = &mut entry.dimension_format
        && let Some(range) = fmt.units.decimals()
    {
        ui.horizontal(|ui| {
            value_label(ui, t(msg!("Decimal places")));
            let value = |n: u8| fmt.units.length_to(1234.56789, Some(n));
            crate::dropdown::field(ui, "drawing-precision")
                .selected_text(fmt.decimals.map_or_else(|| t("Default").to_owned(), value))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut fmt.decimals, None, t("Default"));
                    for n in range {
                        ui.selectable_value(&mut fmt.decimals, Some(n), value(n));
                    }
                });
        });
        ui.horizontal(|ui| {
            value_label(ui, "");
            ui.checkbox(&mut fmt.trim_zeros, t(msg!("Suppress trailing zeros")));
        });
    }
}

fn zoom_row(ui: &mut egui::Ui, entry: &mut Edit, window: Option<([P2; 2], f64)>, plan: bool) {
    ui.horizontal(|ui| {
        value_label(ui, t(msg!("View zoom")));
        let labels = [t(msg!("Original zoom")), t(msg!("Current zoom")), t(msg!("Fit in window"))];
        let mode = if entry.fit {
            2
        } else if entry.current_zoom {
            1
        } else {
            0
        };
        crate::dropdown::field(ui, "view-zoom").selected_text(labels[mode]).show_ui(ui, |ui| {
            if ui.selectable_label(mode == 0, labels[0]).clicked() {
                entry.zoom = entry.original_zoom;
                entry.rotation = entry.original_rotation;
                entry.fit = false;
                entry.current_zoom = false;
            }
            ui.add_enabled_ui(window.is_some(), |ui| {
                if ui.selectable_label(mode == 1, labels[1]).clicked()
                    && let Some((frame, rotation)) = window
                {
                    entry.zoom = Some(frame);
                    entry.rotation = rotation;
                    entry.fit = false;
                    entry.current_zoom = true;
                }
            });
            if ui.selectable_label(mode == 2, labels[2]).clicked() {
                entry.fit = true;
                entry.current_zoom = false;
                entry.zoom = None;
            }
        });
    });
    if plan {
        ui.horizontal(|ui| {
            value_label(ui, t("Rotation"));
            ui.add(egui::DragValue::new(&mut entry.rotation).suffix("°").speed(0.5).range(-360.0..=360.0));
        });
    }
    ui.checkbox(&mut entry.ignore, t(msg!("Ignore zoom and rotation when opening this view")));
}
