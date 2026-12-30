//! A placed drawing has a layer and paper coordinates of its own. Its contents belong to the source view.
use super::*;
use egui::{Color32, DragValue, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use openarchistudio_core::model::{Viewport, ViewportTitle};
use openarchistudio_core::object::Align;
use openarchistudio_core::{graphics, sheet};

mod frame;

pub(super) struct Placement {
    pub(super) scale: f64,
    pub(super) angle: f64,
    at: P2,
    anchor: u8,
    crop: Option<[P2; 2]>,
    polygon: Vec<P2>,
    transparent: bool,
    border: bool,
    title: bool,
    title_layout: Option<Box<ViewportTitle>>,
    follow: bool,
    pub(super) layer: Option<u32>,
    size: Option<P2>,
    bounds: Option<[P2; 2]>,
    pending: Option<frame::Pending>,
    failed: Option<String>,
    frozen: bool,
}
fn title_settings(ui: &mut Ui, style: &mut ViewportTitle, name: &str, scale: &str, width: f64) {
    ui.horizontal(|ui| {
        ui.label(t(msg!("Name")));
        ui.add(egui::TextEdit::singleline(&mut style.text).hint_text(name).desired_width(ui.available_width()));
    });
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut style.show_scale, scale);
        let mut line = style.line_pen.is_some();
        if ui.checkbox(&mut line, t(msg!("Line"))).changed() {
            style.line_pen = line.then_some(style.pen);
        }
        if let Some(pen) = &mut style.line_pen {
            ui.label(t(msg!("Pen")));
            ui.add(DragValue::new(pen).range(1..=255));
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(t(msg!("Alignment")));
        ui.selectable_value(&mut style.align, Align::Left, t(msg!("Left")));
        ui.selectable_value(&mut style.align, Align::Center, t(msg!("Centre")));
        ui.selectable_value(&mut style.align, Align::Right, t(msg!("Right")));
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(t(msg!("Text Font")));
        ui.add(egui::TextEdit::singleline(&mut style.font).desired_width(160.));
        ui.label(t(msg!("Text Size")));
        ui.add(DragValue::new(&mut style.size).speed(0.1).range(0.1..=100.).suffix(" mm"));
        ui.label(t(msg!("Pen")));
        ui.add(DragValue::new(&mut style.pen).range(1..=255));
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(t(msg!("Width")));
        let mut automatic = style.width.is_none();
        if ui.checkbox(&mut automatic, t(msg!("Automatic"))).changed() {
            style.width = (!automatic).then_some(width);
        }
        if let Some(w) = &mut style.width {
            ui.add(DragValue::new(w).speed(0.5).range(0.1..=1e6).suffix(" mm"));
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(t(msg!("Offset")));
        for (axis, v) in [("X", &mut style.offset.0), ("Y", &mut style.offset.1)] {
            ui.label(axis);
            ui.add(DragValue::new(v).speed(0.1).suffix(" mm"));
        }
        if ui.button(t(msg!("Reset"))).clicked() {
            style.width = None;
            style.offset = ViewportTitle::default().offset;
            style.align = Align::Center;
        }
    });
}

impl Placement {
    fn delta(&self, size: P2) -> P2 {
        sheet::anchor_offset(self.anchor, self.angle, size)
    }
    pub(super) fn commands(&self, id: Id, app: &BimApp, out: &mut Vec<(&str, serde_json::Value)>) {
        let Some(Element::Viewport(v)) = app.session.model.elements.get(id) else { return };
        // A position or pen edit must not resend a frozen scale or crop. In
        // particular the core may be restoring a source scale in this same OK.
        let mut p = json!({"id":id});
        if self.at != v.at {
            p["at"] = json!(self.at);
        }
        if self.scale != v.scale || self.follow != v.follow_scale {
            p["scale"] = json!(self.scale);
            p["follow_scale"] = json!(self.follow);
        }
        if self.angle != v.angle {
            p["angle"] = json!(self.angle);
        }
        if self.anchor != v.anchor {
            p["anchor"] = json!(self.anchor);
        }
        if self.crop != v.crop {
            p["crop"] = json!(self.crop);
        }
        if self.polygon != v.polygon {
            p["polygon"] = json!(self.polygon);
        }
        if self.transparent != v.transparent {
            p["transparent"] = json!(self.transparent);
        }
        if self.border != v.border {
            p["border"] = json!(self.border);
        }
        if self.title == v.hide_title {
            p["hide_title"] = json!(!self.title);
        }
        if self.title_layout != v.title_layout {
            p["title_layout"] = json!(self.title_layout);
        }
        if p.as_object().is_some_and(|fields| fields.len() > 1) {
            out.push(("modify", p));
        }
        app.push_layer_change(id, self.layer, out);
    }
}
impl BimApp {
    pub(crate) fn edit_drawing(&mut self) -> bool {
        let (Sheet::Paper(sheet), [id]) = (self.sheet, self.selection.as_slice()) else { return false };
        self.edit_drawing_on(sheet, *id)
    }

    // The manager owns a separate selection. Opening settings must not
    // navigate to another layout or replace the selection on the canvas.
    pub(crate) fn edit_drawing_on(&mut self, sheet: Id, id: Id) -> bool {
        let m = &self.session.model;
        if m.sheet(sheet).is_none() {
            return false;
        }
        if !matches!(m.elements.get(id),Some(Element::Viewport(v)) if v.sheet==m.guid(sheet))
            && !matches!(m.elements.get(id),Some(Element::Image(v)) if v.level==m.guid(sheet))
        {
            return false;
        }
        self.open_select_title_block(Some(sheet));
        let status = crate::drawing_manager::Readout::for_placement(self);
        if let Some(d) = &mut self.select_title_block {
            d.drawing = Some(id);
            d.only_drawing = true;
            d.drawing_status = status;
        }
        true
    }
    pub(super) fn drawing_panel(&self, ui: &mut Ui, d: &mut SelectTitleBlock, id: Id) {
        let m = &self.session.model;
        if let Some(Element::Image(im)) = m.elements.get(id) {
            self.picture_panel(ui, d, id, im);
            return;
        }
        let Some(Element::Viewport(v)) = m.elements.get(id) else { return };
        let src = m.elements.id(v.view);
        let source_scale = graphics::scale_of(m, v.view);
        let graphical = graphics::graphics_of(m, v.view).is_some();
        let item = d.placements.entry(id).or_insert_with(|| Placement {
            scale: v.scale,
            angle: v.angle,
            at: v.at,
            anchor: v.anchor,
            crop: v.crop,
            polygon: v.polygon.clone(),
            transparent: v.transparent,
            border: v.border,
            title: !v.hide_title,
            title_layout: v.title_layout.clone(),
            follow: v.follow_scale,
            layer: Some(m.project_layer(id)),
            size: None,
            bounds: None,
            pending: None,
            failed: None,
            frozen: v.manual_update,
        });
        let mut manual = v.manual_update;
        section(ui, msg!("Identification"), true, |ui| {
            field(ui, msg!("Drawing ID"), &v.detail_number.map_or_else(|| format!("#{id}"), |n| n.to_string()));
            field(ui, msg!("Source path"), t(msg!("Internal")));
            ui.horizontal(|ui| {
                caption(ui, 144., t(msg!("Source view")));
                let name = m.view_name(v.view).unwrap_or("—");
                caption(ui, (ui.available_width() - 154.).max(60.), name);
                if graphical && ui.button(t(msg!("View Settings"))).clicked() {
                    d.source = Some(v.view);
                }
            });
            if let Some(layout) = m.elements.id(v.sheet).and_then(|id| m.sheet(id)) {
                field(ui, msg!("Layout ID"), &format!("{} · {}", layout.number, layout.name));
            }
            ui.separator();
            manual = self.drawing_update_fields(
                ui,
                &mut d.updates,
                &mut d.drawing_status,
                id,
                Update { manual: v.manual_update, stored: !v.external_only },
                true,
            );
            if manual {
                ui.weak(t(msg!("Switch to Automatic to edit the drawing scale or frame.")));
            }
        });
        item.ensure_frame(ui.ctx(), m, id, v, manual, source_scale);
        section(ui, msg!("Size and appearance"), false, |ui| {
            if let Some(src) = src
                && graphical
            {
                ui.horizontal(|ui| {
                    caption(ui, 144., t(msg!("Layer Combination")));
                    let combo = d.source_combos.entry(src).or_insert_with(|| m.layer_combination(src));
                    layout_combo(ui, m, src, combo);
                });
            }
            if let Some(error) = &item.failed {
                ui.colored_label(crate::pal().error, error);
            }
            let Some(size) = item.size else {
                if item.pending.is_some() {
                    ui.weak(t(msg!("Measuring drawing…")));
                }
                return;
            };
            let delta = item.delta(size);
            let anchor = P2(item.at.0 + delta.0, item.at.1 + delta.1);
            let old = (item.scale, item.angle, item.follow);
            let mut target = None;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    if manual {
                        ui.disable();
                    }
                    ui.set_width(228.);
                    for (vertical, label, mut length) in [(false, "Width", size.0), (true, "Height", size.1)] {
                        ui.horizontal(|ui| {
                            controls::dimension(ui, vertical, false, label);
                            ui.add_sized([63., 22.], egui::Label::new(t(label)).truncate());
                            let before = length;
                            if ui
                                .add_enabled_ui(graphical && before > 0., |ui| {
                                    ui.add_sized(
                                        [100., 22.],
                                        DragValue::new(&mut length)
                                            .speed(0.5)
                                            .max_decimals(2)
                                            .range(0.01..=100000.)
                                            .clamp_existing_to_range(false)
                                            .suffix(" mm"),
                                    )
                                })
                                .inner
                                .changed()
                            {
                                target = Some(frame::Resize { vertical, before, length });
                            }
                        });
                    }
                    if graphical {
                        ui.horizontal(|ui| {
                            ui.add_sized([93., 22.], egui::Label::new(t(msg!("Magnification"))));
                            let mut percent = 100. * source_scale / item.scale;
                            if ui
                                .add_sized(
                                    [100., 22.],
                                    DragValue::new(&mut percent)
                                        .speed(0.5)
                                        .max_decimals(2)
                                        .range(0.01..=1000000.)
                                        .clamp_existing_to_range(false)
                                        .suffix(" %"),
                                )
                                .changed()
                            {
                                item.scale = (source_scale * 100. / percent).clamp(1., 10000.);
                                item.follow = false;
                            }
                        });
                    }
                });
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(t(msg!("Anchor point")));
                        let (r, response) = ui.allocate_exact_size(vec2(76., 74.), Sense::click());
                        let p = ui.painter();
                        let rect = r.shrink(10.);
                        p.rect_stroke(rect, 0., Stroke::new(1., crate::pal().text), StrokeKind::Inside);
                        for i in 0..9 {
                            let at = rect.min + vec2((i % 3) as f32 * rect.width() / 2., (i / 3) as f32 * rect.height() / 2.);
                            if response.clicked() && response.interact_pointer_pos().is_some_and(|x| x.distance(at) < 12.) {
                                item.anchor = i;
                            }
                            p.circle_filled(
                                at,
                                if item.anchor == i { 5. } else { 2.8 },
                                if item.anchor == i { crate::pal().accent } else { crate::pal().text },
                            );
                        }
                    });
                });
            });
            if graphical {
                ui.add_enabled_ui(!manual, |ui| {
                    ui.separator();
                    field(ui, msg!("Source scale"), &format!("1:{source_scale:.0}"));
                    ui.horizontal(|ui| {
                        caption(ui, 144., t(msg!("Drawing scale")));
                        if ui
                            .add_sized(
                                [81., 22.],
                                DragValue::new(&mut item.scale).range(1.0..=10000.).clamp_existing_to_range(false).speed(1.).prefix("1:"),
                            )
                            .changed()
                        {
                            item.follow = false;
                        }
                        for n in [20, 50, 100] {
                            if ui.small_button(format!("1:{n}")).clicked() {
                                item.scale = n as f64;
                                item.follow = false;
                            }
                        }
                    });
                    if ui.checkbox(&mut item.follow, t(msg!("Use source view scale"))).changed() && item.follow {
                        item.scale = source_scale;
                    }
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                caption(ui, 144., t(msg!("Rotation")));
                ui.add_sized([81., 22.], DragValue::new(&mut item.angle).speed(1.).suffix("°"));
                for n in [0, 90, 180, 270] {
                    if ui.small_button(format!("{n}°")).clicked() {
                        item.angle = n as f64;
                    }
                }
            });
            if graphical {
                ui.horizontal(|ui| {
                    caption(ui, 144., t(msg!("Pen set")));
                    let value = d.pen_sets.entry(id).or_insert_with(|| m.pen_sets.assigned.get(&m.guid(id)).copied().unwrap_or_default());
                    crate::pen_sets::combo(ui, m, id, value, true);
                });
                ui.horizontal(|ui| {
                    caption(ui, 144., t(msg!("Graphic Overrides")));
                    let value = d.graphic_sets.entry(id).or_insert_with(|| m.project_layers.overrides.assigned.get(&m.guid(id)).copied());
                    crate::graphic_overrides::combo(ui, m, id, value, true);
                });
                ui.horizontal(|ui| {
                    caption(ui, 144., t(msg!("Renovation")));
                    let value =
                        d.renovation_sets.entry(id).or_insert_with(|| m.project_layers.overrides.drawing_filters.get(&m.guid(id)).cloned());
                    crate::renovation::combo(ui, m, id, value, true);
                });
            }
            ui.checkbox(&mut item.transparent, t(msg!("Transparent background")));
            if target.is_some() || old.0 != item.scale {
                if target.is_some() {
                    item.follow = false;
                }
                item.resize(ui.ctx(), m, id, target, anchor, (old.0, old.2));
            } else if old.1 != item.angle {
                item.at = anchor - item.delta(size);
            }
        });
        section(ui, msg!("Drawing frame"), false, |ui| {
            ui.add_enabled_ui(!manual && item.size.is_some(), |ui| {
                if matches!(
                    m.elements.get(v.view),
                    Some(Element::Level(_) | Element::PlanView(_) | Element::Section(_) | Element::Elevation(_))
                ) || matches!(m.elements.get(v.view),Some(Element::View3D(d)) if d.document.is_some())
                {
                    if matches!(m.elements.get(v.view), Some(Element::View3D(_))) {
                        ui.horizontal(|ui| {
                            let ellipse = sheet::ellipse_frame();
                            ui.radio_value(&mut item.polygon, Vec::new(), t("Rectangle"));
                            ui.radio_value(&mut item.polygon, ellipse, t("Ellipse"));
                        });
                    }
                    let old = item.crop;
                    let mut manual = old.is_some();
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut manual, false, t(msg!("Fit frame to drawing")));
                        ui.radio_value(&mut manual, true, t(msg!("Manual frame")));
                    });
                    if manual != old.is_some() {
                        item.crop = if manual { item.bounds } else { None };
                    }
                    if let Some([a, b]) = &mut item.crop {
                        for ((x, y), labels) in [((&mut a.0, &mut b.0), ["Left", "Right"]), ((&mut a.1, &mut b.1), ["Bottom", "Top"])] {
                            ui.horizontal(|ui| {
                                for (v, key) in [x, y].into_iter().zip(labels) {
                                    caption(ui, 72., t(key));
                                    ui.add_sized([128., 22.], DragValue::new(v).speed(item.scale * 0.1).max_decimals(3).suffix(" mm"));
                                }
                            });
                        }
                        ui.weak(t(msg!("Frame coordinates in the source view")));
                    }
                    if item.crop != old {
                        if let (Some([a, b]), Some([c, d])) = (old, item.crop) {
                            // Moving an edge clips in place. Keep the model origin stationary.
                            let P2(x, y) = (c + d - a - b) * (0.5 / item.scale);
                            let (s, k) = item.angle.to_radians().sin_cos();
                            item.at = item.at + P2(x * k - y * s, x * s + y * k);
                        }
                        item.size = None;
                        item.ensure_frame(ui.ctx(), m, id, v, false, source_scale);
                    }
                }
            });
            ui.checkbox(&mut item.border, t(msg!("Print border")));
        });
        if graphical {
            section(ui, msg!("Title"), true, |ui| {
                ui.checkbox(&mut item.title, t(msg!("Show drawing title")));
                ui.add_enabled_ui(item.title, |ui| {
                    controls::well().show(ui, |ui| {
                        let scale = if item.follow { source_scale } else { item.scale };
                        let mut custom = item.title_layout.is_some();
                        if ui.checkbox(&mut custom, t(msg!("Custom"))).changed() {
                            item.title_layout = custom.then(Box::default);
                        }
                        if let Some(style) = item.title_layout.as_deref_mut() {
                            let (sin, cos) = item.angle.to_radians().sin_cos();
                            let width = item.size.map_or(100., |p| p.0 * cos.abs() + p.1 * sin.abs());
                            title_settings(ui, style, m.view_name(v.view).unwrap_or("—"), &m.units.scale(scale), width);
                            return;
                        }
                        let width = ui.available_width();
                        ui.horizontal(|ui| {
                            ui.add_sized([width - 100., 22.], egui::Label::new(m.view_name(v.view).unwrap_or("—")).truncate());
                            ui.label(format!("1:{scale:.0}"));
                        });
                        ui.separator();
                    });
                });
            });
        }
        section(ui, msg!("Placement on layout"), false, |ui| {
            let Some(size) = item.size else { return };
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(213.);
                    let offset = item.delta(size);
                    let mut anchor = P2(item.at.0 + offset.0, item.at.1 + offset.1);
                    let old_anchor = anchor;
                    for (label, x) in [("X", &mut anchor.0), ("Y", &mut anchor.1)] {
                        ui.horizontal(|ui| {
                            ui.label(label);
                            ui.add_sized([143., 22.], DragValue::new(x).speed(0.5).suffix(" mm"));
                        });
                    }
                    if anchor != old_anchor {
                        item.at = P2(anchor.0 - offset.0, anchor.1 - offset.1);
                    }
                    ui.label(format!("{:.1} × {:.1} mm", size.0, size.1));
                });
                if let Some(P2(w, h)) = m.sheet_paper(v.sheet) {
                    let (r, _) = ui.allocate_exact_size(vec2(206., 120.), Sense::hover());
                    let p = ui.painter_at(r);
                    let k = (170. / w).min(95. / h) as f32;
                    let paper = Rect::from_center_size(r.center() - vec2(0., 8.), vec2(w as f32 * k, h as f32 * k));
                    p.rect_filled(paper, 0., Color32::WHITE);
                    p.rect_stroke(paper, 0., Stroke::new(1., Color32::GRAY), StrokeKind::Inside);
                    let (sin, cos) = item.angle.to_radians().sin_cos();
                    let corners = [(-1., 1.), (1., 1.), (1., -1.), (-1., -1.)].map(|(x, y)| {
                        let dx = (x * size.0 * cos - y * size.1 * sin) / 2.;
                        let dy = (x * size.0 * sin + y * size.1 * cos) / 2.;
                        pos2(paper.left() + (item.at.0 + dx) as f32 * k, paper.bottom() - (item.at.1 + dy) as f32 * k)
                    });
                    let outside = corners.iter().any(|pt| !paper.contains(*pt));
                    let color = if outside { crate::pal().error } else { crate::pal().accent };
                    p.add(egui::Shape::convex_polygon(corners.to_vec(), color.gamma_multiply(0.28), Stroke::new(1.2, color)));
                    if outside {
                        p.text(
                            r.center_bottom(),
                            egui::Align2::CENTER_BOTTOM,
                            t(msg!("Outside paper")),
                            egui::FontId::proportional(12.),
                            color,
                        );
                    }
                }
            });
        });
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(19., 22.), Sense::hover());
            controls::picture(ui, crate::icons::Icon::LayerStack, r.center(), 16., crate::pal().text);
            ui.label(t("Layer"));
            self.layer_field(ui, &mut item.layer, false);
        });
    }
}
