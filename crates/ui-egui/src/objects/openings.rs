//! Elevations and controls for the hosted parts provided with a new project.
//! Use the parameter names in the document (which can differ from the UI language).
use super::*;
use egui::FontId;
use openarchistudio_core::model::Operation;

pub(super) fn group(f: &ObjectDefinition) -> &'static str {
    match (f.category, f.operation.as_ref()) {
        (Category::Door, Some(Operation::Swing)) => msg!("Single-leaf doors"),
        (Category::Door, Some(Operation::DoubleSwing)) => msg!("Double-leaf doors"),
        (Category::Door, Some(Operation::Sliding | Operation::DoubleSliding)) => msg!("Sliding doors"),
        (Category::Window, Some(Operation::Swing | Operation::DoubleSwing)) => msg!("Casement windows"),
        (Category::Window, Some(Operation::Sliding | Operation::DoubleSliding)) => msg!("Sliding windows"),
        (Category::Window, _) => msg!("Fixed glazing"),
        _ => folder(f.category),
    }
}
pub(crate) fn folder_row(ui: &mut Ui, label: &str, active: bool, width: f32) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(width, 21.), Sense::click());
    let p = ui.painter();
    if active || response.hovered() {
        p.rect_filled(
            r,
            0.,
            if active {
                if ui.visuals().dark_mode { controls::selected(ui) } else { Color32::from_rgb(222, 224, 227) }
            } else {
                pal().border.gamma_multiply(0.35)
            },
        );
    }
    controls::picture(ui, Icon::LibraryFolder, r.left_center() + vec2(13., 0.), 16., pal().text);
    ui.painter_at(r).text(r.left_center() + vec2(27., 0.), Align2::LEFT_CENTER, label, FontId::proportional(13.), pal().text);
    response.on_hover_text(label).clicked()
}

fn key<'a>(m: &Model, f: &'a ObjectDefinition, name: &str) -> Option<&'a str> {
    f.parameters
        .iter()
        .find(|p| !p.instance && !p.reporting && p.formula.is_none() && (p.name == name || p.name == m.language.word(name)))
        .map(|p| p.name.as_str())
}
fn value<'a>(m: &Model, f: &'a ObjectDefinition, d: &'a Dialog, name: &str) -> Option<&'a Value> {
    let key = key(m, f, name)?;
    d.edits.get(key).or_else(|| f.types.get(&d.variant)?.get(key)).or_else(|| f.parameters.iter().find(|p| p.name == key).map(|p| &p.value))
}
fn number(m: &Model, f: &ObjectDefinition, d: &Dialog, name: &str) -> f64 {
    value(m, f, d, name).and_then(Value::as_f64).unwrap_or_default()
}
fn flag(m: &Model, f: &ObjectDefinition, d: &Dialog, name: &str) -> bool {
    value(m, f, d, name).and_then(Value::as_bool).unwrap_or(false)
}
fn set(m: &Model, f: &ObjectDefinition, d: &mut Dialog, name: &str, v: Value) {
    if let Some(key) = key(m, f, name) {
        d.edits.insert(key.to_string(), v);
        d.error = None;
    }
}
pub(super) fn swings(f: &ObjectDefinition) -> bool {
    matches!(f.operation, Some(Operation::Swing | Operation::DoubleSwing))
}

/// Put the hinge marks in the leaf plane, before applying the preview camera and handedness.
pub(super) fn swing_lines(m: &Model, f: &ObjectDefinition, d: &Dialog) -> Vec<[[f64; 3]; 3]> {
    if !d.opening_lines || !matches!(d.mode, 1 | 2) || !swings(f) || d.object.is_empty() {
        return Vec::new();
    }
    let n = |s: &str| number(m, f, d, s);
    let frame = n("Frame Width");
    let run = n("Width") - 2. * frame;
    let lo = if d.category == "door" { 0. } else { frame + n("Bottom Transom Height") };
    let hi = n("Height") - n("Top Transom Height") - frame;
    if run <= 0. || hi <= lo {
        return Vec::new();
    }
    let count = if n("Sash Count") > 0. {
        n("Sash Count").clamp(1., 4.) as usize
    } else if matches!(f.operation, Some(Operation::DoubleSwing)) {
        2
    } else {
        1
    };
    let width = run / count as f64;
    (0..count)
        .map(|i| {
            let left = i % 2 == 0;
            let sign = if left { 1. } else { -1. };
            let x = -run / 2. + (if left { i } else { i + 1 }) as f64 * width;
            let angle = n(if d.category == "door" {
                "Model Opening Angle"
            } else if left {
                "Left Sash Angle"
            } else {
                "Right Sash Angle"
            })
            .to_radians();
            let (s, c) = angle.sin_cos();
            let pt = |dx: f64, z: f64| [x + sign * dx * c, dx * s, z];
            let edge = width.min(hi - lo) * 0.065;
            [pt(edge, lo + edge), pt(width - edge, (lo + hi) / 2.), pt(edge, hi - edge)]
        })
        .collect()
}
pub(super) fn shape(ui: &mut Ui, m: &Model, f: &ObjectDefinition, d: &mut Dialog) {
    if key(m, f, "Sash Count").is_some() {
        let mut count = number(m, f, d, "Sash Count") as usize;
        ui.horizontal(|ui| {
            ui.add_sized([141., 21.], egui::Label::new(t("Sash Count")));
            for n in 1..=4 {
                if ui.selectable_value(&mut count, n, n.to_string()).changed() {
                    set(m, f, d, "Sash Count", json!(count));
                }
            }
        });
    }
    for (name, label) in [("Top Transom Height", msg!("Upper transom")), ("Bottom Transom Height", msg!("Lower transom"))] {
        let Some(k) = key(m, f, name) else { continue };
        let mut h = number(m, f, d, name);
        let mut on = h > 0.;
        ui.horizontal(|ui| {
            if ui.add_sized([144., 22.], egui::Checkbox::new(&mut on, t(label))).changed() {
                if on {
                    let default = (number(m, f, d, "Height") * 0.2).round().clamp(100., 300.);
                    h = d.transoms.get(k).copied().unwrap_or(default);
                } else {
                    d.transoms.insert(k.into(), h);
                    h = 0.;
                }
                set(m, f, d, name, json!(h));
            }
            controls::dimension(ui, true, false, label);
            if ui
                .add_enabled_ui(on, |ui| {
                    ui.add_sized(
                        [96., 22.],
                        egui::DragValue::new(&mut h).speed(1.).range(1.0..=50000.).clamp_existing_to_range(false).suffix(" mm"),
                    )
                })
                .inner
                .changed()
            {
                set(m, f, d, name, json!(h));
            }
        });
    }
}

pub(super) fn diagram(ui: &mut Ui, m: &Model, f: &ObjectDefinition, d: &Dialog) {
    let n = |s: &str| number(m, f, d, s);
    let (w, h) = (n("Width"), n("Height"));
    if !(w > 0. && h > 0.) {
        return;
    }
    let (r, _) = ui.allocate_exact_size(vec2(174., 151.), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 1., pal().surface);
    let mid = r.center() - vec2(5., 4.);
    let k = (103. / w).min(111. / h) as f32;
    let a = Rect::from_center_size(mid, vec2(w as f32 * k, h as f32 * k));
    let line = Stroke::new(1., pal().text);
    let pen = Stroke::new(1.3, pal().accent);
    let frame = (n("Frame Width") as f32 * k).clamp(1.5, 6.);
    let trim = match d.page {
        TRIM_OUT => Some("Outer"),
        TRIM_IN => Some("Inner"),
        _ => None,
    };
    let text = |pos: Pos2, s: String| p.text(pos, Align2::CENTER_CENTER, s, FontId::proportional(11.), pal().text);
    let door = d.category == "door";
    let mut glass = a.shrink(frame);
    if door {
        glass.max.y = a.max.y;
    }
    let top = n("Top Transom Height");
    let bottom = n("Bottom Transom Height");
    p.rect_filled(glass, 0., pal().accent.gamma_multiply(0.12));
    p.rect_stroke(a, 0., line, StrokeKind::Inside);
    p.rect_stroke(glass, 0., line, StrokeKind::Inside);
    for (z, upper) in [(top, true), (bottom, false)] {
        if z <= 0. || z >= h {
            continue;
        }
        let y = if upper { a.min.y + z as f32 * k } else { a.max.y - z as f32 * k };
        let bar = Rect::from_center_size(pos2(mid.x, y), vec2(glass.width(), frame));
        p.rect_filled(bar, 0., pal().accent);
        if trim.is_none() {
            p.line_segment([bar.right_center(), pos2(r.right() - 26., y)], pen);
            text(pos2(r.right() - 14., y), format!("{z:.0}"));
        }
        if upper {
            glass.min.y = bar.bottom();
        } else {
            glass.max.y = bar.top();
        }
    }
    let count = if n("Sash Count") > 0. {
        n("Sash Count").clamp(1., 4.) as i32
    } else if matches!(f.operation, Some(Operation::DoubleSwing)) {
        2
    } else {
        1
    };
    if glass.is_positive() {
        for i in 0..count {
            let x = glass.left() + glass.width() * i as f32 / count as f32;
            let b = Rect::from_min_size(pos2(x, glass.top()), vec2(glass.width() / count as f32, glass.height()));
            p.rect_stroke(b, 0., line, StrokeKind::Inside);
            if d.opening_lines && swings(f) {
                let (l, r) = if i % 2 == 0 { (b.left(), b.right()) } else { (b.right(), b.left()) };
                p.line(
                    vec![pos2(l, b.top()), pos2(r, b.center().y), pos2(l, b.bottom())],
                    Stroke::new(0.85, Color32::from_rgb(204, 126, 60)),
                );
            }
        }
    }
    if let Some(face) = trim {
        let get = |s: &str| n(&format!("{face} {s}"));
        let left = get("Side Width");
        let right = if flag(m, f, d, &format!("{face} Equal Sides")) || key(m, f, &format!("{face} Right Width")).is_none() {
            left
        } else {
            get("Right Width")
        };
        let head = get("Head Width");
        if flag(m, f, d, &format!("{face} Casing")) {
            let dx = |v: f64| (v as f32 * k).clamp(1., 12.);
            let outside = Rect::from_min_max(
                a.min - vec2(dx(left), dx(head)),
                a.max + vec2(dx(right), if flag(m, f, d, &format!("{face} Bottom Casing")) { dx(head) } else { 0. }),
            );
            p.rect_stroke(outside, 0., pen, StrokeKind::Inside);
            text(pos2(r.left() + 14., mid.y), format!("{left:.0}"));
            text(pos2(r.right() - 14., mid.y), format!("{right:.0}"));
            text(pos2(mid.x, r.top() + 7.), format!("{head:.0}"));
        }
    }
    text(pos2(mid.x, r.bottom() - 8.), format!("{w:.0} × {h:.0}"));
}

pub(super) fn preview_modes(ui: &mut Ui, mode: &mut u8) {
    ui.spacing_mut().item_spacing.y = 1.;
    for (id, icon, label) in [
        (0, Icon::Plan, msg!("Plan view")),
        (1, Icon::Elevation, msg!("Front view")),
        (2, Icon::View3D, msg!("Model view")),
        (3, Icon::Section, msg!("Side view")),
    ] {
        if controls::tool(ui, icon, label, *mode == id) {
            *mode = id;
        }
    }
}
