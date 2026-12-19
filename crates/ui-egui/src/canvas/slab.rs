//! Direct plan editing uses the same curves and validation as Edit Boundary.
use super::*;
use openarchistudio_core::sketch::{self, SketchLine};
use openarchistudio_i18n::msg;
use std::borrow::Cow;

pub(super) fn lines(f: &Floor) -> Cow<'_, [SketchLine]> {
    if !f.sketch.is_empty() && sketch::draws(&f.sketch, &f.boundary, &f.openings) {
        Cow::Borrowed(&f.sketch)
    } else {
        Cow::Owned(sketch::lines_of(&f.boundary, &f.openings))
    }
}

pub(super) struct DragNode {
    id: Id,
    from: P2,
    preview: Vec<SketchLine>,
}

impl DragNode {
    pub(super) fn paint(&self, painter: &Painter, view: &View, rect: Rect) {
        for line in &self.preview {
            let points = line.points().into_iter().map(|q| pos(rect.min, view.px(q))).collect();
            painter.add(Shape::line(points, Stroke::new(2., canvas_pal().accent)));
        }
    }
}

impl BimApp {
    pub(crate) fn cancel_node_drag(&mut self) -> bool {
        self.canvas.slab_drag.take().is_some()
    }

    pub(super) fn slab_controls(&mut self, ui: &Ui, response: &Response, view: &View, level: Id, nodes: &[(Id, P2)]) -> bool {
        let Some(id) = self.selected_floor().filter(|id| {
            !nodes.is_empty()
                && !self.session.model.is_pinned(*id)
                && (self.group_suspended || self.session.model.selection_group(*id).is_none())
                && openarchistudio_core::groups::held(&self.session.model, &self.selection, self.session.group_scope().as_ref()).is_none()
        }) else {
            self.canvas.slab_drag = None;
            return false;
        };
        let rect = response.rect;
        let local = |p: Pos2| (p.x - rect.left(), p.y - rect.top());
        let model = Arc::clone(&self.session.model);
        let Some(Element::Floor(f)) = model.elements.get(id) else { return false };
        if response.drag_started_by(PointerButton::Primary)
            && let Some(q) = ui.input(|i| i.pointer.press_origin()).map(local)
            && let Some((_, from)) = guides::near_node(nodes, view, q)
        {
            self.canvas.slab_drag = Some(DragNode { id, from, preview: Vec::new() });
        }
        if let Some(mut drag) = self.canvas.slab_drag.take() {
            if drag.id != id {
                return true;
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            // Commit only a real button release. Losing capture cancels the gesture.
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
            if let Some(q) = at.map(local) {
                let to = self.snap_point_without(&model, level, view, q, &[drag.from], ui.input(|i| i.modifiers.shift), &[id]);
                drag.preview = lines(f).iter().map(|l| SketchLine { curve: l.curve.moved(drag.from, to), ..l.clone() }).collect();
                if released {
                    if drag.from.dist(to) > TOL {
                        self.run("edit_boundary", json!({"id":id, "sketch":drag.preview}));
                    }
                } else if ui.input(|i| i.pointer.primary_down()) {
                    self.canvas.slab_drag = Some(drag);
                }
            }
            return true;
        }

        let popup = response.id.with(("slab-edge", id));
        let mut clicked_edge = false;
        if let Some(at) = self.clicked_at(response)
            && !click_modifiers(ui).any()
            && guides::near_node(nodes, view, local(at)).is_none()
        {
            let q = view.mm(local(at));
            if let Some((index, _)) = lines(f)
                .iter()
                .enumerate()
                .map(|(i, l)| (i, l.dist(q)))
                .filter(|(_, dist)| dist * view.scale <= f64::from(PICK))
                .min_by(|a, b| a.1.total_cmp(&b.1))
            {
                ui.data_mut(|d| d.insert_temp(popup, (index, q)));
                egui::Popup::open_id(ui.ctx(), popup);
                clicked_edge = true;
            }
        }
        if egui::Popup::is_id_open(ui.ctx(), popup)
            && let Some((index, q)) = ui.data(|d| d.get_temp::<(usize, P2)>(popup))
        {
            let at = pos(rect.min, view.px(q));
            egui::Popup::from_response(response).id(popup).open_memory(None).at_position(at).show(|ui| {
                let mut sketch = lines(f).into_owned();
                let curve = sketch.get(index).and_then(|l| l.curve.with_vertex(q));
                if ui.add_enabled(curve.is_some(), egui::Button::new(t(msg!("Insert boundary node")))).clicked()
                    && let Some(curve) = curve
                {
                    sketch[index].curve = curve;
                    self.run("edit_boundary", json!({"id":id, "sketch":sketch}));
                    ui.close();
                }
                if ui.button(t("Edit Boundary")).clicked() {
                    self.edit_boundary();
                    ui.close();
                }
            });
        }
        clicked_edge
    }
}
