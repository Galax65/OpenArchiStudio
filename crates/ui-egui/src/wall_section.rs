//! Cross-section of a straight wall type. The draft stays in the type
//! dialog until Apply, so edits to all of its contours are a single command.
use crate::lang::t;
use crate::style::pal;
use egui::{Color32, Rect, Shape, Stroke, Ui, pos2, vec2};
use openarchistudio_core::geom::{self, P2};
use openarchistudio_core::model::Model;
use openarchistudio_core::wall_section::{Section, Skin};

#[derive(Clone, Debug)]
pub(crate) struct Draft {
    pub section: Option<Section>,
    skin: usize,
    vertex: usize,
    initial_width: f64,
    initial_material: Option<String>,
}

fn rectangle(x: f64, width: f64, height: f64, material: Option<String>) -> Skin {
    Skin { material, outline: vec![P2(x, 0.), P2(x + width, 0.), P2(x + width, height), P2(x, height)] }
}

impl Draft {
    pub fn new(model: &Model, name: &str) -> Self {
        let ty = model.types.wall.get(name);
        Self {
            section: ty.and_then(|t| t.wall_section.clone()),
            skin: 0,
            vertex: 0,
            initial_width: ty.map_or(200., |t| t.thickness),
            initial_material: ty.and_then(|t| t.layers.first()).map(|l| l.material.clone()),
        }
    }

    pub fn show(&mut self, ui: &mut Ui, model: &Model, materials: &[String]) {
        let mut on = self.section.is_some();
        if ui.checkbox(&mut on, t("Profile")).changed() {
            self.section = on.then(|| Section {
                name: t("Profile").to_string(),
                skins: vec![rectangle(0., self.initial_width, 3000., self.initial_material.clone())],
            });
            self.skin = 0;
            self.vertex = 0;
        }
        let Some(section) = &mut self.section else { return };
        ui.horizontal(|ui| {
            ui.label(t("Name"));
            ui.text_edit_singleline(&mut section.name);
            let mut k = self.skin + 1;
            if ui.add(egui::DragValue::new(&mut k).range(1..=section.skins.len())).changed() {
                self.skin = k - 1;
                self.vertex = 0;
            }
            ui.label(format!("/ {}", section.skins.len()));
            if ui.add_enabled(section.skins.len() < 128, egui::Button::new("+")).on_hover_text(t("Add")).clicked() {
                let edge = section.skins.iter().flat_map(|s| &s.outline).map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
                self.skin = section.skins.len();
                section.skins.push(rectangle(edge, 50., 3000., None));
                self.vertex = 0;
            }
            if ui.add_enabled(section.skins.len() > 1, egui::Button::new("−")).on_hover_text(t("Remove")).clicked() {
                section.skins.remove(self.skin);
                self.skin = self.skin.min(section.skins.len() - 1);
                self.vertex = 0;
            }
        });
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 184.), egui::Sense::click_and_drag());
        let (centre, scale) = paint(ui, rect, model, section, Some((self.skin, self.vertex)));
        if (response.clicked() || response.drag_started())
            && let Some(cursor) = response.interact_pointer_pos()
        {
            let mut best = f32::INFINITY;
            for (i, skin) in section.skins.iter().enumerate() {
                for (j, &p) in skin.outline.iter().enumerate() {
                    let dist = (centre + vec2(p.0 as f32, -p.1 as f32) * scale).distance_sq(cursor);
                    if dist < best {
                        self.skin = i;
                        self.vertex = j;
                        best = dist;
                    }
                }
            }
        }
        let skin = &mut section.skins[self.skin];
        ui.horizontal(|ui| {
            ui.label(t("Material"));
            egui::ComboBox::from_id_salt("section-material")
                .selected_text(skin.material.as_deref().unwrap_or("—"))
                .width((ui.available_width() - 10.).max(60.))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut skin.material, None, "—");
                    for name in materials {
                        ui.selectable_value(&mut skin.material, Some(name.clone()), name);
                    }
                });
        });
        let r = &mut skin.outline;
        ui.horizontal(|ui| {
            ui.label(t("Point"));
            let mut j = self.vertex + 1;
            if ui.add(egui::DragValue::new(&mut j).range(1..=r.len())).changed() {
                self.vertex = j - 1;
            }
            ui.label(format!("/ {}", r.len()));
            if ui.button("+").on_hover_text(t("Insert")).clicked() {
                let p = (r[self.vertex] + r[(self.vertex + 1) % r.len()]) * 0.5;
                self.vertex += 1;
                r.insert(self.vertex, p);
            }
            if ui.add_enabled(r.len() > 3, egui::Button::new("−")).on_hover_text(t("Remove")).clicked() {
                r.remove(self.vertex);
                self.vertex = self.vertex.min(r.len() - 1);
            }
            let p = &mut r[self.vertex];
            if response.dragged() {
                let delta = response.drag_delta() / scale;
                p.0 += f64::from(delta.x);
                p.1 -= f64::from(delta.y);
            }
            for (axis, v) in [("X", &mut p.0), ("Z", &mut p.1)] {
                ui.label(axis);
                ui.add(egui::DragValue::new(v).speed(1.).range(-1e6..=1e6).max_decimals(3).suffix(" mm"));
            }
        });
    }
}

pub fn paint(ui: &Ui, rect: Rect, model: &Model, section: &Section, selected: Option<(usize, usize)>) -> (egui::Pos2, f32) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0., pal().surface);
    let mut bounds = Rect::NOTHING;
    let flat = |p: P2| pos2(p.0 as f32, -p.1 as f32);
    for &p in section.skins.iter().flat_map(|s| &s.outline) {
        bounds.extend_with(flat(p));
    }
    let picture = rect.shrink(if selected.is_some() { 10. } else { 1. });
    let scale = (picture.width() / bounds.width().max(0.1)).min(picture.height() / bounds.height().max(0.1)).max(1e-6);
    let centre = picture.center() - bounds.center().to_vec2() * scale;
    for (i, s) in section.skins.iter().enumerate() {
        let points: Vec<_> = s.outline.iter().map(|&p| centre + flat(p).to_vec2() * scale).collect();
        let fill = s.material.as_ref().and_then(|n| model.materials.get(n)).map_or(pal().select_fill, |mat| {
            let [r, g, b] = mat.color;
            Color32::from_rgb(r, g, b)
        });
        // Thin skins contain very acute triangles. Antialias only the
        // final outline, never the interior edges of the triangulation.
        let mut mesh = egui::Mesh::default();
        for &p in &points {
            mesh.colored_vertex(p, fill);
        }
        for [a, b, c] in geom::triangulate(&s.outline) {
            mesh.add_triangle(a as u32, b as u32, c as u32);
        }
        painter.add(Shape::mesh(mesh));
        if let Some((k, v)) = selected
            && k == i
        {
            for (j, &p) in points.iter().enumerate() {
                painter.circle_filled(p, if v == j { 4.5 } else { 2. }, if v == j { pal().accent } else { pal().text });
            }
        }
        painter.add(Shape::closed_line(
            points,
            Stroke::new(1., if selected.is_some_and(|(k, _)| k == i) { pal().accent } else { pal().muted }),
        ));
    }
    (centre, scale)
}
