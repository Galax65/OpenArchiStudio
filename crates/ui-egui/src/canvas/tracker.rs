//! Coordinate feedback stays by the pointer while a typed constraint can
//! move the actual endpoint a long way off screen.
use super::*;

impl BimApp {
    /// Only a complete, valid vector can supply a second locked component
    /// when the first digit replaces a value in the other coordinate pair.
    pub(crate) fn tracker_companion(&self, xy: bool, field: usize) -> Option<String> {
        let origin = self.base()?;
        let (first, second) = self.typed_texts();
        let units = self.session.model.units;
        let first = units.parse(first)?;
        if xy {
            if first <= 0. || first > MAX_COORD {
                return None;
            }
            parse_angle(second)?;
        } else if first.abs() > MAX_COORD || units.parse(second)?.abs() > MAX_COORD {
            return None;
        }
        let cursor = self.canvas.found.get().map(|p| p.at).or(self.canvas.cursor).unwrap_or(origin);
        let d = snap::ruler(origin, self.typed_end(&[], cursor));
        if d.length <= TOL {
            return None;
        }
        if !xy && field == 0 {
            return Some(d.angle.to_string());
        }
        let length = if !xy {
            d.length
        } else if field == 0 {
            d.dy
        } else {
            d.dx
        };
        (length.abs() <= MAX_COORD).then(|| format!("{length} mm"))
    }

    fn tracker_values(&self, m: &Model, from: P2, next: P2) -> [(String, bool); 4] {
        let d = snap::ruler(from, next);
        let mut values =
            [(m.with_unit(d.length), false), (degrees(d.angle), false), (m.with_unit(d.dx), false), (m.with_unit(d.dy), false)];
        let (one, two) = self.typed_texts();
        let start = usize::from(self.ac.xy) * 2;
        for (i, text) in [(start, one), (start + 1, two)] {
            if text.is_empty() {
                continue;
            }
            let shown = if self.tracker_field() == i && !self.drawing.selected {
                text.to_owned()
            } else if i == 1 {
                parse_angle(text).map_or_else(|| text.to_owned(), degrees)
            } else {
                m.units.parse(text).map_or_else(|| text.to_owned(), |v| m.with_unit(v))
            };
            values[i] = (shown, true);
        }
        values
    }

    pub(super) fn draw_tracker(&self, p: &Painter, cursor: Pos2, m: &Model, from: P2, next: P2) {
        use openarchistudio_i18n::msg;
        let names = [t(msg!("Distance")), t(msg!("Angle")), t(msg!("X coordinate")), t(msg!("Y coordinate"))];
        let values = self.tracker_values(m, from, next);
        let fields = [0, 1, 2, 3].map(|i| (names[i], values[i].0.as_str(), values[i].1));
        let focus = self.drawing.armed.then(|| self.tracker_field());
        draw(
            p,
            cursor,
            &fields,
            focus,
            !self.drawing.selected,
            [self.transform_bounds().or(self.contour_bounds()), self.canvas.badge.get()],
        );
    }
}

/// Keep the accent as the focus ring. The number and caret always sit on
/// an opaque, neutral background, independently of the user's accent.
fn active_colors(panel: Color32) -> (Color32, Color32) {
    if crate::style::contrast(panel, Color32::BLACK) >= crate::style::contrast(panel, Color32::WHITE) {
        (Color32::WHITE, Color32::BLACK)
    } else {
        (Color32::BLACK, Color32::WHITE)
    }
}

pub(super) fn draw(p: &Painter, cursor: Pos2, fields: &[(&str, &str, bool)], focus: Option<usize>, caret: bool, avoid: [Option<Rect>; 2]) {
    let c = pal();
    let (active, selected) = active_colors(c.panel);
    let accent = if crate::style::contrast(c.accent_ink, c.panel) >= 4.5 { c.accent_ink } else { c.text };
    let font = FontId::proportional(12.5);
    let measure = |s: &str| p.layout_no_wrap(s.to_owned(), font.clone(), c.text).size().x;
    let label = fields.iter().map(|(name, _, _)| measure(name)).fold(0., f32::max);
    let value = fields.iter().map(|(_, value, _)| measure(value)).fold(63., f32::max);
    let clip = p.clip_rect().shrink(4.);
    let size = vec2((label + value + 53.).min(clip.width()), 23. * fields.len() as f32 + 6.);
    if size.x < 70. || size.y > clip.height() {
        return;
    }
    let mut best = None;
    for offset in [vec2(20., 25.), vec2(20., -size.y - 24.), vec2(-size.x - 20., 25.), vec2(-size.x - 20., -size.y - 24.)] {
        let q = cursor + offset;
        let r = Rect::from_min_size(
            pos2(
                q.x.clamp(clip.left(), (clip.right() - size.x).max(clip.left())),
                q.y.clamp(clip.top(), (clip.bottom() - size.y).max(clip.top())),
            ),
            size,
        );
        let penalty = u8::from(r.expand(10.).contains(cursor)) * 4
            + u8::from(avoid[0].is_some_and(|a| a.intersects(r))) * 2
            + u8::from(avoid[1].is_some_and(|a| a.intersects(r)));
        if best.is_none_or(|(old, _)| penalty < old) {
            best = Some((penalty, r));
        }
        if penalty == 0 {
            break;
        }
    }
    let Some((_, r)) = best else { return };
    p.rect_filled(r.translate(vec2(1., 2.)), 3., Color32::from_black_alpha(30));
    p.rect(r, 2., c.panel, Stroke::new(1., c.border), StrokeKind::Inside);
    let p = p.with_clip_rect(r.shrink(1.));
    for (i, &(name, number, locked)) in fields.iter().enumerate() {
        let y = r.top() + 14.5 + 23. * i as f32;
        let x = r.left() + 14.;
        let on = focus == Some(i);
        let color = if on || locked { accent } else { c.text };
        let row = Rect::from_min_max(pos2((x + label + 19.).min(r.right() - 50.), y - 10.5), pos2(r.right() - 3., y + 10.5));
        if on {
            p.rect_filled(row, 2., canvas_pal().accent);
            p.rect_filled(row.shrink(1.5), 1., active);
        }
        let pen = Stroke::new(if on { 1.8 } else { 1.35 }, accent);
        let stroke = |a, b| p.line_segment([pos2(x, y) + a, pos2(x, y) + b], pen);
        if i >= 2 {
            let d = if i == 2 { vec2(6., 0.) } else { vec2(0., -6.) };
            stroke(-d, d);
            for s in [-1., 1.] {
                stroke(d, d * 0.4 + d.rot90() * (s * 0.55));
            }
        } else if i == 1 {
            stroke(vec2(-6., 5.), vec2(6., 5.));
            stroke(vec2(-6., 5.), vec2(3., -6.));
            stroke(vec2(1., 5.), vec2(0., 1.5));
            stroke(vec2(0., 1.5), vec2(-1.5, 0.));
        } else {
            stroke(vec2(-6., 0.), vec2(6., 0.));
            for s in [-1., 1.] {
                stroke(vec2(s * 5. - 1., 3.), vec2(s * 5. + 1., -3.));
            }
        }
        let label_clip = Rect::from_min_max(r.min, pos2(row.left() - 1., r.bottom()));
        p.with_clip_rect(label_clip).text(pos2(x + 13., y), Align2::LEFT_CENTER, name, font.clone(), color);
        let end = pos2(row.right() - 8., y);
        let ink = if on { selected } else { color };
        if row.is_positive() {
            p.with_clip_rect(row.shrink(2.)).text(end, Align2::RIGHT_CENTER, number, font.clone(), ink);
            if caret && on {
                p.line_segment([end + vec2(2., -7.), end + vec2(2., 7.)], Stroke::new(1., ink));
            }
        }
        if locked && !on {
            p.circle_filled(pos2(row.left() + 4., y), 2., c.accent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openarchistudio_core::engine::Session;

    fn moving() -> (BimApp, Id) {
        let mut session = Session::new();
        session.script(r#"wall {"points":[[0,0],[3000,0]]}"#).unwrap();
        let mut app = BimApp::new(session);
        let id = app.session.model.elements.iter().find(|(_, e)| matches!(e, Element::Wall(_))).map(|(id, _)| *id).unwrap();
        app.selection = vec![id];
        app.tool = Tool::Move(Some(P2(200., 300.)));
        app.canvas.cursor = Some(P2(3200., 4300.));
        (app, id)
    }

    fn input(app: &mut BimApp, key: Option<Key>, text: &str) {
        let mut raw = egui::RawInput::default();
        if let Some(key) = key {
            raw.events.push(Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE });
        }
        if !text.is_empty() {
            raw.events.push(Event::Text(text.into()));
        }
        let mut output = egui::Context::default().run_ui(raw, |ui| app.keys(ui.ctx()));
        // There is no GPU to accept the font atlas in a keyboard test.
        output.textures_delta.clear();
    }

    #[test]
    fn ac_tracker_polar_and_xy_keep_the_same_vector_until_edited() {
        let (mut app, id) = moving();
        input(&mut app, Some(Key::R), "r");
        input(&mut app, None, "1800");
        app.step_tracker(false);
        input(&mut app, None, "30");
        let from = app.base().unwrap();
        let next = app.typed_end(&[], app.canvas.cursor.unwrap());
        let fields = app.tracker_values(&app.session.model, from, next);
        assert_eq!(fields[0], (app.session.model.with_unit(1800.), true));
        assert_eq!(fields[1], ("30".into(), true));
        assert_eq!(fields[2], (app.session.model.with_unit(1558.845727), false));
        assert_eq!(fields[3], (app.session.model.with_unit(900.), false));
        for expected in [2, 3, 0, 1, 2] {
            input(&mut app, Some(Key::F), "f");
            assert_eq!(app.tracker_field(), expected);
            assert_eq!(app.typed_end(&[], app.canvas.cursor.unwrap()), next);
        }
        input(&mut app, Some(Key::Enter), "");
        assert_eq!(app.session.model.wall(id).unwrap().start, P2(1558.846, 900.));
        assert!(!app.drawing.armed && app.ac.tracker_pending.is_none());
        app.run("undo", json!({})).unwrap();
        assert_eq!(app.session.model.wall(id).unwrap().start, P2(0., 0.));
        app.run("redo", json!({})).unwrap();
        assert_eq!(app.session.model.wall(id).unwrap().start, P2(1558.846, 900.));
    }

    #[test]
    fn ac_tracker_xy_readings_and_negative_replacement_follow_the_active_axis() {
        let (mut app, id) = moving();
        input(&mut app, Some(Key::X), "x");
        input(&mut app, None, "1500");
        app.step_tracker(false);
        input(&mut app, None, "800");
        let next = app.typed_end(&[], app.canvas.cursor.unwrap());
        assert_eq!(next, P2(1700., 1100.));
        let fields = app.tracker_values(&app.session.model, app.base().unwrap(), next);
        assert_eq!(fields[0], (app.session.model.with_unit(1700.), false));
        assert_eq!(fields[1], ("28.07°".into(), false));
        assert_eq!(fields[2], (app.session.model.with_unit(1500.), true));
        assert_eq!(fields[3], ("800".into(), true));
        app.step_tracker(true);
        assert_eq!(app.tracker_field(), 2);
        input(&mut app, None, "-1500");
        input(&mut app, Some(Key::Enter), "");
        assert_eq!(app.session.model.wall(id).unwrap().start, P2(-1500., 800.));
    }

    #[test]
    fn ac_tracker_editing_the_other_pair_keeps_its_unedited_component() {
        let (mut app, id) = moving();
        input(&mut app, Some(Key::X), "x");
        input(&mut app, None, "1500");
        input(&mut app, Some(Key::Y), "y");
        input(&mut app, None, "800");
        input(&mut app, Some(Key::A), "a");
        input(&mut app, None, "90");
        assert_eq!(app.typed_end(&[], app.canvas.cursor.unwrap()).1, 2000.);
        input(&mut app, Some(Key::X), "x");
        input(&mut app, None, "-120");
        input(&mut app, Some(Key::Enter), "");
        assert_eq!(app.session.model.wall(id).unwrap().start, P2(-120., 1700.));
    }

    #[test]
    fn ac_tracker_active_number_and_caret_have_high_contrast_in_every_theme() {
        use crate::style::{AMOLED, DARK, DRACULA, LIGHT, MIDNIGHT, contrast};
        for theme in [LIGHT, DARK, DRACULA, MIDNIGHT, AMOLED] {
            let (paper, ink) = active_colors(theme.panel);
            assert!(contrast(paper, ink) >= 7.);
        }
    }
}
