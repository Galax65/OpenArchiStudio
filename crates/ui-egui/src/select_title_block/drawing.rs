//! A placed drawing has a layer and paper coordinates of its own. Its contents belong to the source view.
use super::*;
use bimcraft_core::model::Viewport;
use bimcraft_core::{graphics, sheet};
use egui::{Color32, DragValue, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Placement {
    pub(super) scale: f64,
    pub(super) angle: f64,
    at: P2,
    anchor: usize,
    follow: bool,
    layer: Option<u32>,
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
            egui::Grid::new("drawing-source").min_col_width(166.).show(ui, |ui| {
                ui.label(t(msg!("Source view")));
                ui.strong(m.view_name(v.view).unwrap_or("—"));
                ui.end_row();
                ui.label(t(msg!("Drawing ID")));
                ui.label(v.detail_number.map_or_else(|| format!("#{id}"), |n| n.to_string()));
                ui.end_row();
                ui.label(t(msg!("Update")));
                ui.label(t("Automatic"));
                ui.end_row();
                if let Some(src) = src
                    && graphical
                {
                    ui.label(t(msg!("Layer Combination")));
                    let combo = d.source_combos.entry(src).or_insert_with(|| m.layer_combination(src));
                    layout_combo(ui, m, src, combo);
                    ui.end_row();
                }
            });
        });
        section(ui, msg!("Size and appearance"), true, |ui| {
            let size = item.dimensions(m, v);
            let delta = item.delta(size);
            let mut anchor = P2(item.at.0 + delta.0, item.at.1 + delta.1);
            let old_anchor = anchor;
            let old = (item.scale, item.angle);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(310.);
                    if graphical {
                        if ui.checkbox(&mut item.follow, t(msg!("Use source view scale"))).changed() && item.follow {
                            item.scale = source_scale;
                        }
                        ui.weak(format!("{} 1:{source_scale:.0}", t(msg!("Source scale"))));
                        ui.horizontal(|ui| {
                            ui.label(t("Scale"));
                            ui.add_enabled(!item.follow, DragValue::new(&mut item.scale).range(1.0..=10000.).speed(1.).prefix("1:"));
                            for n in [20, 50, 100] {
                                if ui.add_enabled(!item.follow, egui::Button::selectable(item.scale == n as f64, n.to_string())).clicked() {
                                    item.scale = n as f64;
                                }
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.label(t(msg!("Rotation")));
                        ui.add(DragValue::new(&mut item.angle).speed(1.).suffix("°"));
                        for n in [0, 90, 180, 270] {
                            if ui.small_button(format!("{n}°")).clicked() {
                                item.angle = n as f64;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("X");
                        ui.add(DragValue::new(&mut anchor.0).speed(0.5).suffix(" mm"));
                        ui.label("Y");
                        ui.add(DragValue::new(&mut anchor.1).speed(0.5).suffix(" mm"));
                    });
                    if old != (item.scale, item.angle) || anchor != old_anchor {
                        let size = item.dimensions(m, v);
                        let offset = item.delta(size);
                        item.at = P2(anchor.0 - offset.0, anchor.1 - offset.1);
                    }
                    if let Some((_, P2(w, h))) = item.size {
                        ui.label(format!("{w:.1} × {h:.1} mm"));
                    }
                });
                ui.vertical(|ui| {
                    ui.label(t(msg!("Anchor point")));
                    let (r, response) = ui.allocate_exact_size(vec2(102., 94.), Sense::click());
                    let p = ui.painter();
                    let rect = r.shrink(12.);
                    p.rect_stroke(rect, 0., Stroke::new(1., crate::pal().text), StrokeKind::Inside);
                    for i in 0..9 {
                        let at = rect.min + vec2((i % 3) as f32 * rect.width() / 2., (i / 3) as f32 * rect.height() / 2.);
                        if response.clicked() && response.interact_pointer_pos().is_some_and(|x| x.distance(at) < 15.) {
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
        section(ui, msg!("Placement on layout"), true, |ui| {
            ui.horizontal(|ui| {
                ui.label(t("Layer"));
                self.layer_field(ui, &mut item.layer, false);
                if let Some((_, size)) = item.size
                    && let Some(P2(w, h)) = m.sheet_paper(v.sheet)
                {
                    let (r, _) = ui.allocate_exact_size(vec2(206., 116.), Sense::hover());
                    let p = ui.painter_at(r);
                    let k = (185. / w).min(105. / h) as f32;
                    let paper = Rect::from_center_size(r.center(), vec2(w as f32 * k, h as f32 * k));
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
                        ui.colored_label(color, t(msg!("Outside paper")));
                    }
                }
            });
        });
    }
}
