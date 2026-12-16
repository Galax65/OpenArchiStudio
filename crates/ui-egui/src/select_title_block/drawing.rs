//! A placed drawing has a layer and paper coordinates of its own. Its contents belong to the source view.
use super::*;
use egui::{Color32, DragValue, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use openarchistudio_core::model::Viewport;
use openarchistudio_core::{graphics, sheet};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Placement {
    pub(super) scale: f64,
    pub(super) angle: f64,
    at: P2,
    anchor: usize,
    follow: bool,
    pub(super) layer: Option<u32>,
    // Sheet framing can be expensive on a large plan. Recompute only when its denominator changes.
    size: Option<(f64, P2)>,
}
impl Placement {
    fn dimensions(&mut self, m: &Model, v: &Viewport) -> P2 {
        if let Some((scale, p)) = self.size
            && scale == self.scale
        {
            return p;
        }
        let p = sheet::size(m, v.view, self.scale).unwrap_or(P2(0., 0.));
        self.size = Some((self.scale, p));
        p
    }
    fn delta(&self, size: P2) -> P2 {
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let dx = (self.anchor % 3) as f64 - 1.;
        let dy = 1. - (self.anchor / 3) as f64;
        P2((dx * size.0 * cos - dy * size.1 * sin) / 2., (dx * size.0 * sin + dy * size.1 * cos) / 2.)
    }
    pub(super) fn commands(&self, id: Id, app: &BimApp, out: &mut Vec<(&str, serde_json::Value)>) {
        let Some(Element::Viewport(v)) = app.session.model.elements.get(id) else { return };
        if self.at != v.at || self.scale != v.scale || self.follow != v.follow_scale || self.angle != v.angle {
            out.push((
                "modify",
                json!({"id":id,"scale":self.scale,"follow_scale":self.follow,"angle":self.angle,"at":[self.at.0,self.at.1]}),
            ));
        }
        app.push_layer_change(id, self.layer, out);
    }
}
impl BimApp {
    pub(crate) fn edit_drawing(&mut self) -> bool {
        let (Sheet::Paper(sheet), [id]) = (self.sheet, self.selection.as_slice()) else { return false };
        let id = *id;
        if !matches!(self.session.model.elements.get(id),Some(Element::Viewport(v)) if v.sheet==self.session.model.guid(sheet)) {
            return false;
        }
        self.open_select_title_block(Some(sheet));
        if let Some(d) = &mut self.select_title_block {
            d.drawing = Some(id);
            d.only_drawing = true;
        }
        true
    }
    pub(super) fn drawing_panel(&self, ui: &mut Ui, d: &mut SelectTitleBlock, id: Id) {
        let m = &self.session.model;
        let Some(Element::Viewport(v)) = m.elements.get(id) else { return };
        let src = m.elements.id(v.view);
        let source_scale = graphics::scale_of(m, v.view);
        let graphical = graphics::graphics_of(m, v.view).is_some();
        let item = d.placements.entry(id).or_insert_with(|| Placement {
            scale: v.scale,
            angle: v.angle,
            at: v.at,
            anchor: 4,
            follow: v.follow_scale,
            layer: Some(m.project_layer(id)),
            size: None,
        });
        section(ui, msg!("Identification"), true, |ui| {
            field(ui, msg!("Drawing ID"), &v.detail_number.map_or_else(|| format!("#{id}"), |n| n.to_string()));
            field(ui, msg!("Source view"), m.view_name(v.view).unwrap_or("—"));
            if let Some(layout) = m.elements.id(v.sheet).and_then(|id| m.sheet(id)) {
                field(ui, msg!("Layout ID"), &format!("{} · {}", layout.number, layout.name));
            }
            field(ui, msg!("Update"), t("Automatic"));
            if let Some(src) = src
                && graphical
            {
                ui.horizontal(|ui| {
                    caption(ui, 144., t(msg!("Layer Combination")));
                    let combo = d.source_combos.entry(src).or_insert_with(|| m.layer_combination(src));
                    layout_combo(ui, m, src, combo);
                });
            }
        });
        section(ui, msg!("Size and appearance"), true, |ui| {
            let size = item.dimensions(m, v);
            let delta = item.delta(size);
            let anchor = P2(item.at.0 + delta.0, item.at.1 + delta.1);
            let old = (item.scale, item.angle);
            let mut resize = None;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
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
                                // Printed margins remain fixed. Measure the scalable span at twice the magnification.
                                if let Some(double) = sheet::size(m, v.view, item.scale / 2.) {
                                    let span = (if vertical { double.1 } else { double.0 }) - before;
                                    if span > 0. {
                                        let factor = 1. + (length - before) / span;
                                        resize = Some(if factor > 0. { item.scale / factor } else { 10000. });
                                    }
                                }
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
                                    DragValue::new(&mut percent).speed(0.5).max_decimals(2).range(0.01..=1000000.).suffix(" %"),
                                )
                                .changed()
                            {
                                resize = Some(source_scale * 100. / percent);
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
            if let Some(scale) = resize {
                item.follow = false;
                item.scale = scale.clamp(1., 10000.);
            }
            if graphical {
                ui.separator();
                field(ui, msg!("Source scale"), &format!("1:{source_scale:.0}"));
                ui.horizontal(|ui| {
                    caption(ui, 144., t(msg!("Drawing scale")));
                    if ui.add_sized([81., 22.], DragValue::new(&mut item.scale).range(1.0..=10000.).speed(1.).prefix("1:")).changed() {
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
            if old != (item.scale, item.angle) {
                let size = item.dimensions(m, v);
                let offset = item.delta(size);
                item.at = P2(anchor.0 - offset.0, anchor.1 - offset.1);
            }
        });
        section(ui, msg!("Placement on layout"), true, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(213.);
                    let size = item.dimensions(m, v);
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
                if let Some((_, size)) = item.size
                    && let Some(P2(w, h)) = m.sheet_paper(v.sheet)
                {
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
