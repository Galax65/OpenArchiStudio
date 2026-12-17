//! Dimension handles on a placed object. The model stays unchanged during the drag.
use super::*;
use openarchistudio_core::object::grips::PlanHandle;

struct Selection {
    id: Id,
    plan: Id,
    model: Weak<Model>,
    handles: Vec<PlanHandle>,
}

#[derive(Default)]
pub(super) struct Controls {
    selection: Option<Selection>,
    held: Option<(usize, P2)>,
    preview: Option<(f64, P2, P2)>,
}

impl Canvas {
    pub(crate) fn cancel_object_resize(&mut self) -> bool {
        self.object_grips.preview = None;
        self.object_grips.held.take().is_some()
    }
}

fn nearest(handles: &[PlanHandle], view: &View, point: P2) -> Option<usize> {
    handles
        .iter()
        .enumerate()
        .map(|(i, h)| (i, (h.at - point).length() * view.scale))
        .filter(|(_, d)| *d <= 7.)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

impl BimApp {
    pub(super) fn object_grip_drag(&mut self, ui: &Ui, response: &Response, rect: Rect, view: &View, plan: Id, enabled: bool) -> bool {
        let controls = &mut self.canvas.object_grips;
        let [id] = self.selection.as_slice() else {
            *controls = Controls::default();
            return false;
        };
        let id = *id;
        let model = &self.session.model;
        if !enabled {
            *controls = Controls::default();
            return false;
        }
        // Switching plan, selection, or model cancels a stale drag. Cache only the small
        // evaluated set of handles. The weak reference never retains a project for undo.
        if !controls.selection.as_ref().is_some_and(|s| s.id == id && s.plan == plan && s.model.as_ptr() == Arc::as_ptr(model)) {
            let scope = self.session.group_scope();
            let handles = if openarchistudio_core::groups::held(model, &[id], scope.as_ref()).is_none() {
                model.object_plan_grips(id)
            } else {
                Vec::new()
            };
            controls.selection = Some(Selection { id, plan, model: Arc::downgrade(model), handles });
            controls.held = None;
            controls.preview = None;
        }
        let Some(selection) = &controls.selection else { return false };
        let world = |p: Pos2| view.mm((p.x - rect.min.x, p.y - rect.min.y));
        if response.drag_started_by(PointerButton::Primary)
            && let Some(start) = ui.input(|i| i.pointer.press_origin()).map(world)
            && let Some(index) = nearest(&selection.handles, view, start)
        {
            controls.held = Some((index, start));
        }
        let Some((index, start)) = controls.held else { return false };
        let handle = &selection.handles[index];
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
        controls.preview = at.map(|p| handle.preview(world(p) - start));
        if released {
            controls.held = None;
            if let Some((size, _, _)) = controls.preview.take()
                && (size - handle.value).abs() > 1e-6
            {
                let edit = json!({"id":id,"values":{(handle.input.clone()):size}});
                self.run("object_edit", edit);
            }
        } else if !ui.input(|i| i.pointer.primary_down()) {
            self.canvas.cancel_object_resize();
        }
        true
    }
}

impl Controls {
    pub(super) fn paint(&self, p: &Painter, view: &View, rect: Rect, local: Option<(f32, f32)>, model: &Model) {
        let Some(selection) = &self.selection else { return };
        let screen = |pt| pos(rect.min, view.px(pt));
        let hot = local.and_then(|q| nearest(&selection.handles, view, view.mm(q)));
        let colors = canvas_pal();
        let knob = |pt: P2, active| {
            let rect = Rect::from_center_size(screen(pt), vec2(9., 9.));
            p.rect_filled(rect, 1., if active { colors.accent } else { colors.surface });
            p.rect_stroke(rect, 1., Stroke::new(1.5, colors.accent), StrokeKind::Middle);
        };
        if let Some((value, at, opposite)) = self.preview {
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
            for (i, h) in selection.handles.iter().enumerate() {
                knob(h.at, hot == Some(i));
            }
            if hot.is_some() {
                p.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
        }
    }
}
