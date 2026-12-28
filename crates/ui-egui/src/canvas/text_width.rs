//! A selected text's width, by the middles of its two sides, in every view it is written in: a click takes a side and the next one
//! puts it down, or it is dragged; the lines break anew at the width, and the other side stays where it is.
use super::contours::{Board, Shows};
use super::*;
use openarchistudio_core::model::Note;
use openarchistudio_core::render::{note_box, note_widened};
use openarchistudio_i18n::msg;

/// How near a side is taken, pixels.
const REACH: f32 = 8.0;

/// A side of a text in hand.
#[derive(Clone)]
pub(super) struct Widening {
    id: Id,
    key: Id,
    right: bool,
    /// The text as it would be.
    now: Note,
    moved: bool,
}

/// The middles of a text's left and right sides, in its view.
fn sides([a, b, c, d]: [P2; 4]) -> [P2; 2] {
    [(a + d) * 0.5, (b + c) * 0.5]
}

impl BimApp {
    /// The text whose sides can be taken in the view: the one selected alone, not being written.
    fn widened<'m>(&self, m: &'m Model, board: &Board) -> Option<(Id, &'m Note)> {
        let &[id] = &self.selection[..] else { return None };
        match m.elements.get(id) {
            Some(Element::Text(n)) if board.has(m, id) && self.free_to_edit(id) && self.writing().is_none() => Some((id, n)),
            _ => None,
        }
    }

    /// This frame's part in it: true while a side is in hand, and the press and the drag are its own.
    pub(crate) fn text_width_drag(&mut self, ui: &Ui, response: &Response, board: &Board, ready: bool) -> bool {
        let model = Arc::clone(&self.session.model);
        let note = self.widened(&model, board).filter(|_| ready && self.tool == Tool::Modify);
        let Some((id, note)) = note else {
            self.canvas.text_width = None;
            return false;
        };
        let at = |q: P2| board.above([q.0, q.1, 0.0]);
        let on_screen = sides(note_box(&model, note)).map(at);
        self.canvas.held.note(on_screen);
        if response.drag_started_by(PointerButton::Primary)
            && let Some(from) = ui.input(|i| i.pointer.press_origin())
            && let Some(side) = on_screen.iter().position(|q| q.distance(from) <= REACH)
        {
            self.canvas.text_width = Some(Widening { id, key: board.key, right: side == 1, now: note.clone(), moved: false });
        }
        let Some(mut hand) = self.canvas.text_width.take().filter(|w| (w.id, w.key) == (id, board.key)) else { return false };
        let released = response.drag_stopped_by(PointerButton::Primary);
        let pointer = ui.input(|i| {
            let up = i.events.iter().rev().find_map(|e| match e {
                Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, .. } => Some(*pos),
                _ => None,
            });
            up.or_else(|| i.pointer.latest_pos())
        });
        if let Some(p) = pointer
            && let Shows::Plan { view, .. } | Shows::Drawing { view, .. } = &board.shows
        {
            // Where it was taken, it is as it was.
            hand.moved = on_screen.get(usize::from(hand.right)).is_some_and(|q| q.distance(p) > STILL);
            let to = view.mm((p.x - board.rect.left(), p.y - board.rect.top()));
            hand.now = if hand.moved { note_widened(&model, note, hand.right, to) } else { note.clone() };
        }
        if released {
            if hand.moved && hand.now != *note {
                let n = &hand.now;
                self.run("modify", json!({"id": id, "wrap": true, "alignment_width": n.alignment_width, "at": [n.at.0, n.at.1]}));
            }
            return true;
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            return false;
        }
        self.canvas.text_width = Some(hand);
        true
    }

    /// The two sides of the text selected, and what it would take while one is in hand.
    pub(crate) fn paint_text_width(&self, p: &Painter, board: &Board) {
        let m = &self.session.model;
        if self.tool != Tool::Modify || self.passive {
            return;
        }
        let Some((_, note)) = self.widened(m, board) else { return };
        let ink = canvas_pal();
        let hand = self.canvas.text_width.as_ref();
        let corners = note_box(m, hand.map_or(note, |w| &w.now));
        let at = |q: P2| board.above([q.0, q.1, 0.0]);
        let mouse = p.ctx().input(|i| i.pointer.latest_pos()).filter(|q| board.rect.contains(*q));
        if let Some(hand) = hand {
            p.add(Shape::closed_line(corners.map(at).to_vec(), Stroke::new(1.5, ink.accent)));
            if let Some(width) = hand.now.alignment_width {
                let value = format!("{width:.1} mm");
                let side = sides(corners).get(usize::from(hand.right)).copied().unwrap_or(note.at);
                tracker::draw(p, at(side), &[(t(msg!("Width")), value.as_str(), false)], None, true, [None, self.canvas.badge.get()]);
            }
        }
        for (i, q) in sides(corners).into_iter().map(at).enumerate() {
            let hot = hand.map_or_else(|| mouse.is_some_and(|m| m.distance(q) <= REACH), |w| usize::from(w.right) == i);
            let knob = Rect::from_center_size(q, vec2(7., 11.));
            p.rect_filled(knob, 1., if hot { ink.accent } else { ink.surface });
            p.rect_stroke(knob, 1., Stroke::new(1.5, ink.accent), StrokeKind::Middle);
            if hot {
                p.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
        }
    }
}
