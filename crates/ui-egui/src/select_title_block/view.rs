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
    scale: f64,
    detail: Detail,
    style: graphics::VisualStyle,
    edges: bool,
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
    ui.add(egui::DragValue::new(number).range(1..=255));
    if let Some(set) = m.pen_sets.sets.get(&key)
        && let Some(pen) = set.entry(*number)
    {
        let [r, g, b] = pen.rgb;
        let ink = egui::Color32::from_rgb(r, g, b);
        let b = ui.add_sized([54., 19.], egui::Button::new("").fill(ink));
        egui::Popup::menu(&b).show(|ui| {
            egui::Grid::new("projection-pens").spacing(egui::vec2(1., 1.)).min_col_width(0.).min_row_height(0.).show(ui, |ui| {
                for n in 1..=255u8 {
                    let Some(p) = set.entry(n) else {
                        continue;
                    };
                    let [r, g, b] = p.rgb;
                    let pick = ui
                        .add_sized([16., 16.], egui::Button::new("").fill(egui::Color32::from_rgb(r, g, b)))
                        .on_hover_text(format!("{n}  ·  {:.2} mm  {}", p.mm, p.description));
                    if pick.clicked() {
                        *number = n;
                        ui.close();
                    }
                    if n % 20 == 0 {
                        ui.end_row();
                    }
                }
            });
        });
        ui.label(format!("{:.2} mm", pen.mm));
    }
}

impl BimApp {
    pub(crate) fn edit_source_view(&mut self, source: Guid) {
        self.open_select_title_block(None);
        if let Some(d) = &mut self.select_title_block {
            d.source = Some(source);
        }
    }
}

impl SelectTitleBlock {
    pub(super) fn view_panel(&mut self, ui: &mut egui::Ui, m: &Model, key: Guid) {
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
                scale: graphics::scale_of(m, id),
                detail: g.detail,
                sun: g.sun,
                projection: g.projection.clone(),
                style: g.resolved(m).style,
                reference: document.map(|(_, d)| d.reference.clone()).unwrap_or_default(),
                angles: document.map_or([0., 0.], |(v, _)| [v.azimuth, v.elevation]),
                filter_all: false,
                edit_angles: false,
                replace: false,
                selected_only: false,
                edges: matches!(m.elements.get(id),Some(Element::View3D(v)) if v.display.edges),
            })
        });
        let mut draft = draft;
        section(ui, if document.is_some() { msg!("General data") } else { msg!("Identification") }, true, |ui| {
            if document.is_some()
                && let Some(entry) = draft.as_deref_mut()
            {
                ui.horizontal(|ui| {
                    caption(ui, 144., t(msg!("Reference ID")));
                    ui.add_sized([ui.available_width() - 2., 22.], egui::TextEdit::singleline(&mut entry.reference));
                });
            } else if let Some(source) = original {
                field(ui, "ID", if source.code.is_empty() { "—" } else { &source.code });
                field(ui, "Folder", &source.folder);
            }
            if let Some(entry) = draft.as_deref_mut() {
                ui.horizontal(|ui| {
                    caption(ui, 144., t("Name"));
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
                field(ui, "GUID", &key.to_string());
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
            section(ui, msg!("Model Display"), true, |ui| {
                if let Some(Element::View3D(v)) = m.elements.get(id) {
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
                        caption(ui, 144., t(msg!("Visible elements")));
                        ui.add_enabled_ui(g.controlled_by(m, Group::Style).is_none(), |ui| {
                            ComboBox::from_id_salt(("surface-style", id)).width(200.).selected_text(t(entry.style.name())).show_ui(
                                ui,
                                |ui| {
                                    for style in graphics::VisualStyle::ALL {
                                        ui.selectable_value(&mut entry.style, style, t(style.name()));
                                    }
                                },
                            );
                        });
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
                                ComboBox::from_id_salt(("hidden-style", id))
                                    .width(166.)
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
                    let source =
                        self.projection.as_ref().and_then(|(frame, _, sun)| (frame["view"].as_u64() != Some(id)).then_some(*sun)).or_else(
                            || {
                                let window = m.default_3d().filter(|v| *v != id)?;
                                Some(graphics::graphics_of(m, window)?.sun)
                            },
                        );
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
            section(ui, msg!("General"), document.is_none(), |ui| {
                ui.horizontal(|ui| {
                    caption(ui, 144., t(msg!("Layer Combination")));
                    let combo = self.source_combos.entry(id).or_insert_with(|| m.layer_combination(id));
                    layout_combo(ui, m, id, combo);
                });
                ui.horizontal(|ui| {
                    caption(ui, 144., t(msg!("Pen set")));
                    let value =
                        self.pen_sets.entry(id).or_insert_with(|| m.pen_sets.assigned.get(&m.guid(id)).copied().unwrap_or_default());
                    crate::pen_sets::combo(ui, m, id, value, false);
                });
                ui.horizontal(|ui| {
                    caption(ui, 144., t(msg!("Graphic Overrides")));
                    let value =
                        self.graphic_sets.entry(id).or_insert_with(|| m.project_layers.overrides.assigned.get(&m.guid(id)).copied());
                    crate::graphic_overrides::combo(ui, m, id, value, false);
                });
                ui.horizontal(|ui| {
                    caption(ui, 144., t(msg!("Renovation")));
                    let value = self.renovation_sets.entry(id).or_insert_with(|| m.renovation_name(m.guid(id)).map(str::to_owned));
                    ui.add_enabled_ui(g.controlled_by(m, Group::Phase).is_none(), |ui| crate::renovation::combo(ui, m, id, value, false));
                });
                ui.horizontal(|ui| {
                    caption(ui, 144., t("View Scale"));
                    ui.add_enabled_ui(g.controlled_by(m, Group::Scale).is_none(), |ui| {
                        ui.add_sized([92., 22.], egui::DragValue::new(&mut entry.scale).speed(1.).range(1.0..=100000.).prefix("1:"));
                        for n in [20, 50, 100, 200] {
                            if ui.small_button(format!("1:{n}")).clicked() {
                                entry.scale = n as f64;
                            }
                        }
                    });
                });
                ui.horizontal(|ui| {
                    caption(ui, 144., t(msg!("Detail Level")));
                    ui.add_enabled_ui(g.controlled_by(m, Group::Detail).is_none(), |ui| {
                        ComboBox::from_id_salt(("detail", id)).width(250.).selected_text(t(entry.detail.name())).show_ui(ui, |ui| {
                            for v in Detail::ALL {
                                ui.selectable_value(&mut entry.detail, v, t(v.name()));
                            }
                        });
                    });
                });
            });
        } else if original.is_some() {
            ui.colored_label(crate::pal().error, t(msg!("Only the source settings are available for this view.")));
        }
        if let Some(src) = original {
            section(ui, msg!("Original settings"), document.is_none(), |ui| {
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
        section(ui, msg!("Drawing placement"), document.is_none(), |ui| {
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
        for (&id, entry) in &self.view_edits {
            if let Some(g) = graphics::graphics_of(m, id) {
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
                    if v.display.edges != entry.edges {
                        out.push(("graphic_display_options", json!({"view":id,"edges":entry.edges})));
                    }
                    if entry.style != g.resolved(m).style {
                        out.push(("visual_style", json!({"view":id,"style":entry.style.name()})));
                    }
                }
                if entry.name.trim() != m.view_name(id).unwrap_or_default() {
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
    }
}
