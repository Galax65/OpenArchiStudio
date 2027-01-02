//! Dense controls shared by library, layer, stair and layout settings.
use super::*;
use crate::icons::{self, Icon};
pub(crate) fn well() -> egui::Frame {
    egui::Frame::new().fill(pal().surface).stroke(Stroke::new(1., pal().border.gamma_multiply(0.7))).inner_margin(2.)
}
pub(crate) fn divider(ui: &mut Ui, h: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(6., h), Sense::hover());
    ui.painter().line_segment([r.center_top(), r.center_bottom()], Stroke::new(1., pal().border.gamma_multiply(0.65)));
}
pub(crate) fn blue(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(25, 92, 155) } else { Color32::from_rgb(0, 111, 184) }
}
pub(crate) fn selected(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(54, 80, 103) } else { Color32::from_rgb(202, 230, 249) }
}
pub(crate) fn picture(ui: &Ui, icon: Icon, at: egui::Pos2, size: f32, color: Color32) {
    icons::paint(ui.painter(), icon, Rect::from_center_size(at, vec2(size, size)), color);
}
pub(crate) fn tool(ui: &mut Ui, icon: Icon, label: &str, on: bool) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(24., 23.), Sense::click());
    if on || response.hovered() {
        ui.painter().rect_filled(r, 1., if on { selected(ui) } else { pal().border.gamma_multiply(0.45) });
    }
    picture(ui, icon, r.center(), 16., pal().text);
    response.on_hover_text(t(label)).clicked()
}
pub(crate) fn search(ui: &mut Ui, query: &mut String, label: &str, width: f32) {
    let out = egui::TextEdit::singleline(query)
        .hint_text(t(label))
        .desired_width(width - 51.)
        .margin(egui::Margin { left: 23, right: 22, top: 4, bottom: 4 })
        .show(ui);
    let r = out.response.rect;
    picture(ui, Icon::Search, r.left_center() + vec2(12., 0.), 14., pal().muted);
    if !query.is_empty() {
        let clear = Rect::from_center_size(r.right_center() - vec2(10., 0.), vec2(18., 18.));
        picture(ui, Icon::Close, clear.center(), 13., pal().text);
        if ui.interact(clear, out.response.id.with("clear"), Sense::click()).on_hover_text(t("Clear")).clicked() {
            query.clear();
            out.response.request_focus();
        }
    }
}

pub(super) fn bar(ui: &mut Ui, label: &str, open: bool, body: impl FnOnce(&mut Ui)) {
    let id = ui.make_persistent_id(("settings-section", label));
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, open);
    let (r, button) = ui.allocate_exact_size(vec2(ui.available_width(), 23.), Sense::click());
    button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), t(label)));
    if button.clicked() {
        state.toggle(ui);
    }
    let p = ui.painter();
    let fill = if button.hovered() {
        selected(ui)
    } else if ui.visuals().dark_mode {
        Color32::from_rgb(59, 64, 72)
    } else {
        Color32::from_rgb(213, 214, 216)
    };
    p.rect_filled(r, 0., fill);
    let a = r.left_center() + vec2(10., 0.);
    let arrow = if state.is_open() { [(-4., -2.), (4., -2.), (0., 3.)] } else { [(-2., -4.), (3., 0.), (-2., 4.)] };
    p.add(egui::Shape::convex_polygon(arrow.map(|(x, y)| a + vec2(x, y)).to_vec(), pal().text, Stroke::NONE));
    let icon = match label {
        "Preview and Positioning" | "Geometry and Positioning" => Icon::Coordinates,
        "Object Parameters" => Icon::Component,
        "Construction element options" => Icon::Column,
        "Curtain wall options" => Icon::CurtainSegment,
        "Stair options" => Icon::Stair,
        "Railing options" => Icon::Railing,
        "Stories to show in 3D" | "3D only" => Icon::View3D,
        "2D / 3D Documents" => Icon::Plan,
        "Door and opening settings" => Icon::Door,
        "Window and opening settings" => Icon::Window,
        "Floor plan and section" | "Floor Plan Display" => Icon::Plan,
        "Model · 3D" => Icon::View3D,
        "Classification and properties" => Icon::Classify,
        "Flight and landing" | "Tread" | "Riser" => Icon::Stair,
        "Rules and Standards" => Icon::DetailList,
        "Drawings on layout" | "Placement on layout" => Icon::PlaceView,
        "Size and appearance" => Icon::Dimension,
        "Drawing frame" => Icon::Sheet,
        "Title" => Icon::Text,
        "Identification" | "Identification and format" => Icon::ProjectInfo,
        "Title Block" => Icon::Sheet,
        _ => Icon::Parameters,
    };
    picture(ui, icon, r.left_center() + vec2(29., 0.), 16., pal().text);
    let title = r.with_min_x(r.left() + 43.).with_max_x(r.right() - 3.);
    crate::archicad::clipped_label(ui, title, &t(label).to_uppercase(), egui::FontId::proportional(12.), pal().text);
    button.on_hover_text(t(label));
    state.show_body_unindented(ui, |ui| {
        egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 3, top: 2, bottom: 3 }).show(ui, |ui| {
            ui.spacing_mut().interact_size.y = 22.;
            body(ui);
        });
    });
}

/// Dimension line with extension ticks. A third variant measures from the sill to floor level.
pub(crate) fn dimension(ui: &mut Ui, vertical: bool, baseline: bool, label: &str) {
    let (r, response) = ui.allocate_exact_size(vec2(24., 23.), Sense::hover());
    let c = r.center();
    let ink = ui.visuals().text_color();
    let pen = Stroke::new(1.05, ink);
    let at = |x: f32, y: f32| c + if vertical { vec2(y, x) } else { vec2(x, y) };
    let p = ui.painter();
    let edge = if baseline { 2. } else { 7. };
    let depth = if baseline { 6. } else { -1. };
    let box_rect = Rect::from_two_pos(at(-7., -9.), at(edge, depth));
    p.rect_stroke(box_rect, 0., pen, StrokeKind::Inside);
    p.rect_stroke(box_rect.shrink(2.4), 0., Stroke::new(0.7, pal().muted), StrokeKind::Inside);
    let (a, b) = if baseline { (2., 9.) } else { (-7., 7.) };
    let y = if baseline { -1. } else { 5. };
    let line = Stroke::new(1.25, if ui.visuals().dark_mode { ink } else { blue(ui) });
    p.line_segment([at(a - 2., y), at(b + 2., y)], line);
    for x in [a, b] {
        p.line_segment([at(x, if baseline { -9. } else { 0. }), at(x, 9.)], pen);
        p.line_segment([at(x - 2., y + 2.), at(x + 2., y - 2.)], line);
    }
    response.on_hover_text(t(label));
}
