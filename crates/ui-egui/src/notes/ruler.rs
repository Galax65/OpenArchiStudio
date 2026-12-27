//! The ruler over a note being written, in mm on paper: the first line's indent on its upper side, the other lines' on its lower, the
//! right one and the block's width at its right end, and the tab stops between, all of the paragraph the caret is in. Each goes where
//! it is dragged; a press beside them puts a tab stop there, and one dragged off the ruler is gone.
use super::NoteEdit;
use crate::style::canvas_pal;
use egui::{Align2, Color32, CursorIcon, FontId, Painter, Pos2, Shape, Stroke, Ui, vec2};
use openarchistudio_core::text::{Layout, MAX_TABS};

/// How high it is and how far over the note's box, pixels.
const HEIGHT: f32 = 16.0;
const GAP: f32 = 5.0;
/// What it takes over the box.
pub(super) const ROOM: f32 = HEIGHT + GAP;
/// How near a marker a press takes it, and how far off the ruler a tab stop is let go, pixels.
const REACH: f32 = 6.0;
const OFF: f32 = 22.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Grab {
    First,
    Left,
    Right,
    Width,
    Tab(usize),
}

/// The ruler as it stands on the screen: its zero over the block's left side, the way along it, and pixels a mm.
pub(super) struct Ruler {
    zero: Pos2,
    along: egui::Vec2,
    down: egui::Vec2,
    k: f32,
    width: f64,
}

impl Ruler {
    /// Over a block laid out as `layout`, whose top is at `top` mm; `screen` puts its mm on the screen.
    pub(super) fn new(layout: &Layout, top: f64, screen: impl Fn((f64, f64)) -> Pos2) -> Option<Ruler> {
        let (o, x, y) = (screen((0.0, 0.0)), screen((1.0, 0.0)), screen((0.0, 1.0)));
        let k = (x - o).length();
        if !k.is_finite() || k < 0.5 {
            return None;
        }
        let (along, down) = ((x - o) / k, (y - o) / (y - o).length());
        Some(Ruler { zero: screen((0.0, top)) - down * ROOM, along, down, k, width: layout.width })
    }

    #[cfg(test)]
    pub(super) fn top(&self) -> f32 {
        self.zero.y
    }

    fn at(&self, mm: f64, down: f32) -> Pos2 {
        self.zero + self.along * (mm as f32 * self.k) + self.down * down
    }

    /// Where `p` is: mm along it, and pixels down from its top.
    fn of(&self, p: Pos2) -> (f64, f32) {
        let d = p - self.zero;
        (f64::from(d.dot(self.along) / self.k), d.dot(self.down))
    }

    fn end(&self) -> f64 {
        self.width.max(20.0)
    }

    fn over(&self, p: Pos2) -> bool {
        let (x, y) = self.of(p);
        (-2.0..=HEIGHT + 2.0).contains(&y) && x * f64::from(self.k) >= -10.0 && (x - self.end()) * f64::from(self.k) <= 10.0
    }

    /// The marker by `p`: the ones that come on one place are told apart by their side of the ruler.
    fn marker(&self, e: &NoteEdit, p: Pos2) -> Option<Grab> {
        let par = e.paragraph();
        let (x, y) = self.of(p);
        let near = |mm: f64| ((x - mm) * f64::from(self.k)).abs() as f32 <= REACH;
        let upper = y < HEIGHT / 2.0;
        let marks = [
            (Grab::First, par.first, upper),
            (Grab::Left, par.left, !upper),
            (Grab::Right, self.width - par.right, !upper),
            (Grab::Width, self.width, upper),
        ];
        let tab = par.tabs.iter().position(|t| near(*t)).map(Grab::Tab);
        marks.into_iter().find(|(_, at, side)| *side && near(*at)).map(|m| m.0).or(tab)
    }

    /// The pointer over it: presses, drags and lets go of its markers. True while it has the pointer, which the text then hasn't.
    pub(super) fn drive(&self, ui: &Ui, e: &mut NoteEdit, hovered: bool) -> bool {
        let (pressed, down, pos) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.latest_pos()));
        let Some(p) = pos else { return e.grab.is_some() };
        let (x, y) = self.of(p);
        // Half a millimetre a step.
        let x = (x * 2.0).round() / 2.0;
        if let Some(grab) = e.grab {
            if !down {
                e.grab = None;
                if let Grab::Tab(i) = grab
                    && !(-OFF..=HEIGHT + OFF).contains(&y)
                {
                    e.paragraphs(|own| {
                        if i < own.tabs.len() {
                            own.tabs.remove(i);
                        }
                    });
                }
                return true;
            }
            let width = self.width;
            match grab {
                Grab::First => e.paragraphs(|own| own.first = x.clamp(0.0, 1000.0)),
                Grab::Left => e.paragraphs(|own| own.left = x.clamp(0.0, 1000.0)),
                Grab::Right => e.paragraphs(|own| own.right = (width - x).clamp(0.0, 1000.0)),
                Grab::Width => (e.note.alignment_width, e.note.wrap) = (Some(x.clamp(2.0, 20000.0)), true),
                Grab::Tab(i) => e.paragraphs(|own| {
                    if let Some(tab) = own.tabs.get_mut(i) {
                        *tab = x.clamp(0.5, 1000.0);
                    }
                }),
            }
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            return true;
        }
        if !hovered || !self.over(p) {
            return false;
        }
        let near = self.marker(e, p);
        ui.ctx().set_cursor_icon(if near.is_some() { CursorIcon::ResizeHorizontal } else { CursorIcon::Default });
        if pressed {
            e.grab = near.or_else(|| {
                let place = e.paragraph().tabs.partition_point(|t| *t < x);
                let room = e.paragraph().tabs.len() < MAX_TABS && x >= 0.5;
                room.then(|| {
                    e.paragraphs(|own| own.tabs.insert(place.min(own.tabs.len()), x));
                    Grab::Tab(place)
                })
            });
        }
        true
    }

    pub(super) fn paint(&self, p: &Painter, e: &NoteEdit) {
        let pal = canvas_pal();
        let ink = pal.text;
        let quad = |a: f64, b: f64| vec![self.at(a, 0.0), self.at(b, 0.0), self.at(b, HEIGHT), self.at(a, HEIGHT)];
        let end = self.end();
        p.add(Shape::convex_polygon(quad(0.0, end), pal.surface, Stroke::new(1.0, ink.gamma_multiply(0.5))));
        // A tick a millimetre, or five where they are close.
        let step = if self.k >= 4.0 { 1 } else { 5 };
        let faint = Stroke::new(1.0, ink.gamma_multiply(0.45));
        for mm in (step..(end.min(2000.0) as usize)).step_by(step) {
            let high = if mm % 10 == 0 {
                6.0
            } else if mm % 5 == 0 {
                4.5
            } else {
                2.5
            };
            let at = mm as f64;
            p.line_segment([self.at(at, HEIGHT), self.at(at, HEIGHT - high)], faint);
            // Figures only on a ruler that lies level, where they can be read.
            if mm % 10 == 0 && self.k * 10.0 >= 24.0 && self.along.x > 0.99 {
                p.text(
                    self.at(at, 0.0) + vec2(0.0, 1.0),
                    Align2::CENTER_TOP,
                    mm.to_string(),
                    FontId::proportional(8.5),
                    ink.gamma_multiply(0.7),
                );
            }
        }
        let par = e.paragraph();
        let on = |grab: Grab| if e.grab == Some(grab) { pal.accent } else { ink };
        let wedge = |mm: f64, from: f32, to: f32, color: Color32| {
            let side = self.along * 4.5;
            Shape::convex_polygon(vec![self.at(mm, from) - side, self.at(mm, from) + side, self.at(mm, to)], color, Stroke::NONE)
        };
        p.add(wedge(par.first, 0.0, 6.5, on(Grab::First)));
        p.add(wedge(par.left, HEIGHT, HEIGHT - 6.5, on(Grab::Left)));
        p.add(wedge(self.width - par.right, HEIGHT, HEIGHT - 6.5, on(Grab::Right)));
        p.line_segment([self.at(self.width, 0.0), self.at(self.width, HEIGHT / 2.0)], Stroke::new(3.0, on(Grab::Width)));
        for (i, tab) in par.tabs.iter().enumerate() {
            let stroke = Stroke::new(1.8, on(Grab::Tab(i)));
            p.line_segment([self.at(*tab, 4.0), self.at(*tab, HEIGHT - 3.0)], stroke);
            p.line_segment([self.at(*tab, HEIGHT - 3.0), self.at(*tab, HEIGHT - 3.0) + self.along * 5.0], stroke);
        }
    }
}
