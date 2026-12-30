//! Dimension handles on a placed object. The model stays unchanged during the drag.
use super::*;
use openarchistudio_core::object::grips::PlanGrips;

const REACH: f64 = 7.;

#[derive(Default)]
pub(super) struct Controls(Option<PlanGrips>);

impl Canvas {
    pub(crate) fn cancel_object_resize(&mut self) -> bool {
        self.object_grips.0.as_mut().is_some_and(PlanGrips::cancel)
    }
}

impl BimApp {
    pub(super) fn object_grip_drag(&mut self, ui: &Ui, response: &Response, rect: Rect, view: &View, plan: Id, enabled: bool) -> bool {
        let controls = &mut self.canvas.object_grips;
        let [id] = self.selection.as_slice() else {
            *controls = Controls::default();
            return false;
        };
        let id = *id;
        if !enabled {
            *controls = Controls::default();
            return false;
        }
        if !controls.0.as_ref().is_some_and(|s| s.matches(&self.session, plan, id)) {
            controls.0 = Some(PlanGrips::new(&self.session, plan, id));
        }
        let Some(selection) = &mut controls.0 else { return false };
        let world = |p: Pos2| view.mm((p.x - rect.min.x, p.y - rect.min.y));
        self.canvas.held.note(selection.points().map(|p| pos(rect.min, view.px(p))));
        if response.drag_started_by(PointerButton::Primary)
            && let Some(start) = ui.input(|i| i.pointer.press_origin()).map(world)
        {
            selection.begin(start, REACH / view.scale);
        }
        if selection.preview().is_none() {
            return false;
        }
        let released = response.drag_stopped_by(PointerButton::Primary);
        let at = ui.input(|i| {
            if released {
                i.events.iter().rev().find_map(|e| match e {
                    Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, .. } => Some(*pos),
                    _ => None,
                })
            } else {
                i.pointer.latest_pos()
            }
        });
        if let Some(at) = at {
            selection.update(world(at));
        }
        if released {
            if at.is_some() {
                if let Some(edit) = selection.finish(&self.session, plan, id) {
                    self.apply_plan_edit("object_edit", edit);
                }
            } else {
                selection.cancel();
            }
        } else if !ui.input(|i| i.pointer.primary_down()) {
            selection.cancel();
        }
        true
    }
}

impl Controls {
    pub(super) fn paint(&self, p: &Painter, view: &View, rect: Rect, local: Option<(f32, f32)>, model: &Model) {
        let Some(selection) = &self.0 else { return };
        let screen = |pt| pos(rect.min, view.px(pt));
        let hot = local.and_then(|q| selection.nearest(view.mm(q), REACH / view.scale));
        let colors = canvas_pal();
        let knob = |pt: P2, active| {
            let rect = Rect::from_center_size(screen(pt), vec2(9., 9.));
            p.rect_filled(rect, 1., if active { colors.accent } else { colors.surface });
            p.rect_stroke(rect, 1., Stroke::new(1.5, colors.accent), StrokeKind::Middle);
        };
        if let Some((value, at, opposite)) = selection.preview() {
            p.line_segment([screen(at), screen(opposite)], Stroke::new(1.5, colors.accent));
            knob(at, true);
            knob(opposite, false);
            let text = p.layout_no_wrap(model.units.with_unit(value), FontId::proportional(13.), colors.text);
            let center = screen((at + opposite) * 0.5) - vec2(0., 18.);
            let label = Rect::from_center_size(center, text.size());
            p.rect_filled(label.expand(4.), 3., colors.surface);
            p.galley(label.min, text, colors.text);
            p.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else {
            for (i, h) in selection.handles().iter().enumerate() {
                knob(h.at, hot == Some(i));
            }
            if hot.is_some() {
                p.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
        }
    }
}
