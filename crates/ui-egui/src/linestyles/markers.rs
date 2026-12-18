//! End decorations use the same normalized geometry as printed lines.
use super::*;
use egui::{Color32, DragValue, Rect, Stroke, pos2};
use openarchistudio_core::{
    lines::{Marker, MarkerShape},
    render::{Prim, Rgb},
};

fn sample(ui: &Ui, rect: Rect, shape: MarkerShape, ink: Color32) {
    let paint = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let at = pos2(rect.right() - 9., rect.center().y);
    let from = pos2(rect.left() + 4., at.y);
    paint.line_segment([from, at], Stroke::new(1.3, ink));
    for prim in shape.geometry((at.x, at.y), (from.x, from.y), 11., 1.4, Rgb(0, 0, 0)) {
        let points = |v: Vec<(f32, f32)>| v.into_iter().map(|(x, y)| pos2(x, y)).collect();
        match prim {
            Prim::Line { pts, closed, width, .. } => {
                let stroke = Stroke::new(width, ink);
                let pts = points(pts);
                paint.add(if closed { egui::Shape::closed_line(pts, stroke) } else { egui::Shape::line(pts, stroke) });
            }
            Prim::Fill { rings, .. } => {
                for ring in rings {
                    paint.add(egui::Shape::convex_polygon(points(ring), ink, Stroke::NONE));
                }
            }
            _ => {}
        }
    }
}

fn settings(ui: &mut Ui, m: &Model, key: u32, marker: &mut Marker) {
    use MarkerShape::*;
    let forms = [
        Open45,
        Closed45,
        Filled45,
        Left45,
        Right45,
        Slash45,
        Circle,
        Disc,
        Open30,
        Closed30,
        Filled30,
        Left30,
        Right30,
        Slash60,
        CrossCircle,
        Target,
        Open15,
        Closed15,
        Filled15,
        Left15,
        Right15,
        Slash75,
        Slash90,
        Band,
        Open60,
        Closed60,
        Filled60,
        Left60,
        Right60,
        Slash15,
        Slash30,
    ];
    let entry = |n| m.pen_sets.sets.get(&key).and_then(|set| set.entry(n));
    let default_ink = ui.visuals().text_color();
    let color = |n| entry(n).map_or(default_ink, |p| Color32::from_rgb(p.rgb[0], p.rgb[1], p.rgb[2]));
    let mut set = None;
    Grid::new("line-marker-shapes").spacing(vec2(1., 1.)).show(ui, |ui| {
        for (i, shape) in forms.into_iter().enumerate() {
            let b = ui.add_sized([40., 26.], Button::new("").selected(shape == marker.shape));
            sample(ui, b.rect, shape, ui.visuals().text_color());
            b.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{shape:?}")));
            if b.clicked() {
                set = Some(shape);
            }
            if i % 8 == 7 {
                ui.end_row();
            }
        }
    });
    if let Some(s) = set {
        marker.shape = s;
    }
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(t("Size"));
        ui.add(DragValue::new(&mut marker.size).min_decimals(2).range(0.01..=1000.).speed(0.05).suffix(" mm"));
        ui.label(t(msg!("Pen")));
        ui.add(DragValue::new(&mut marker.pen).range(1..=255));
        let (r, _) = ui.allocate_exact_size(vec2(38., 17.), Sense::hover());
        ui.painter().rect_filled(r, 1., color(marker.pen));
    });
    if m.pen_sets.sets.contains_key(&key) {
        Grid::new("line-marker-pens").spacing(vec2(1., 1.)).min_col_width(0.).min_row_height(0.).show(ui, |ui| {
            for n in 1..=255u8 {
                let (r, b) = ui.allocate_exact_size(vec2(15., 14.), Sense::click());
                ui.painter().rect_filled(r, 0., color(n));
                if n == marker.pen || b.hovered() {
                    ui.painter().rect_stroke(
                        r.shrink(1.),
                        0.,
                        Stroke::new(2., ui.visuals().selection.stroke.color),
                        egui::StrokeKind::Inside,
                    );
                }
                if b.clicked() {
                    marker.pen = n;
                }
                if let Some(pen) = entry(n) {
                    b.on_hover_text(format!("{n}  ·  {:.2} mm  {}", pen.mm, pen.description));
                }
                if n % 20 == 0 {
                    ui.end_row();
                }
            }
        });
    }
}

fn option(ui: &mut Ui, m: &Model, key: u32, label: &str, head: &mut Option<Marker>) {
    let mut active = head.is_some();
    ui.horizontal(|ui| {
        if ui.checkbox(&mut active, "").changed() {
            *head = active.then(Marker::default);
        }
        if let Some(marker) = head {
            button(ui, m, key, label, marker);
        }
    });
}

pub(crate) fn property(ui: &mut Ui, m: &Model, id: u64, label: &str, val: &Value) -> Option<Value> {
    let mut marker: Option<Marker> = serde_json::from_value(val.clone()).ok().flatten();
    let before = marker;
    let key = match m.elements.get(id) {
        Some(openarchistudio_core::model::Element::DetailLine(l)) => m.pen_set(l.view),
        _ => m.pen_sets.model,
    };
    ui.push_id(label, |ui| option(ui, m, key, label, &mut marker));
    (marker != before).then(|| json!(marker))
}

impl BimApp {
    pub(super) fn marker_options(&mut self, ui: &mut Ui) {
        let key = self.layer_id().map_or(self.session.model.pen_sets.model, |v| self.session.model.pen_set(v));
        let marks = &mut self.line_markers;
        let current = usize::from(marks[0].is_some()) + 2 * usize::from(marks[1].is_some());
        let names = [msg!("No markers"), msg!("Start marker"), msg!("End marker"), msg!("Both ends")];
        for (i, name) in names.into_iter().enumerate() {
            let b = ui.add_sized([32., 22.], Button::new("").selected(i == current));
            let y = b.rect.center().y;
            let a = pos2(b.rect.left() + 6., y + 5.);
            let z = pos2(b.rect.right() - 6., y - 5.);
            let ink = ui.visuals().text_color();
            ui.painter().line_segment([a, z], Stroke::new(1.4, ink));
            for (p, flag) in [(a, 1), (z, 2)] {
                if i & flag != 0 {
                    ui.painter().circle_filled(p, 3., ink);
                }
            }
            b.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, t(name)));
            if b.on_hover_text(t(name)).clicked() {
                let default = marks[0].or(marks[1]).unwrap_or_default();
                for (j, m) in marks.iter_mut().enumerate() {
                    *m = if i & (1 << j) == 0 { None } else { Some(m.unwrap_or(default)) };
                }
            }
        }
        for (i, mark) in marks.iter_mut().enumerate() {
            if let Some(marker) = mark {
                button(ui, &self.session.model, key, t(names[1 << i]), marker);
            }
        }
    }
}

fn button(ui: &mut Ui, m: &Model, key: u32, label: &str, marker: &mut Marker) {
    let b = ui.add_sized([45., 22.], Button::new(""));
    let color = m.pen_sets.sets.get(&key).and_then(|s| s.entry(marker.pen)).map_or(ui.visuals().text_color(), |p| {
        let [r, g, b] = p.rgb;
        Color32::from_rgb(r, g, b)
    });
    let r = b.rect;
    sample(ui, Rect::from_min_max(r.min, r.max - vec2(8., 0.)), marker.shape, color);
    let at = r.right_center() - vec2(6., 0.);
    ui.painter().add(egui::Shape::convex_polygon(
        vec![at + vec2(-3., -2.), at + vec2(3., -2.), at + vec2(0., 2.)],
        ui.visuals().text_color(),
        Stroke::NONE,
    ));
    b.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{label} · {:.2} mm", marker.size)));
    let b = b.on_hover_text(format!("{} · {:.2} mm · {} {}", label, marker.size, t("Pen"), marker.pen));
    egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.label(RichText::new(label).strong());
        settings(ui, m, key, marker);
    });
}
