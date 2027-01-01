//! A transform is a single gesture. A modifier changes its result without
//! losing the reference point, current snap, typed dimensions or selection.
use super::*;

#[derive(Default)]
pub(crate) struct Gesture {
    down: bool,
    tap: Option<bool>,
    repeated: bool,
    area: Option<Pos2>,
    bounds: Option<Rect>,
}

impl Gesture {
    // Observe modifiers before shortcut dispatch consumes the key event. In
    // particular, letting go of Ctrl after Ctrl+D must never make a copy.
    fn release(&mut self, input: &egui::InputState, enabled: bool) -> Option<bool> {
        let blocked = !enabled
            || !input.focused
            || !input.keys_down.is_empty()
            || input.pointer.any_down()
            || input.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key { .. }
                        | egui::Event::Cut
                        | egui::Event::Copy
                        | egui::Event::Paste(_)
                        | egui::Event::PointerButton { .. }
                        | egui::Event::MouseWheel { .. }
                        | egui::Event::Zoom(_)
                )
            });
        if blocked {
            self.tap = None;
        }
        // Both transitions can be delivered within a single frame.
        let mut released = None;
        for m in input
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::ModifiersChanged(m) => Some(*m),
                _ => None,
            })
            .chain(std::iter::once(input.modifiers))
        {
            let down = m.ctrl || m.command;
            if blocked || m.shift {
                self.tap = None;
            } else if down && !self.down {
                self.tap = Some(m.alt);
            } else if down {
                if let Some(many) = self.tap.as_mut() {
                    *many |= m.alt;
                }
            } else if self.down {
                released = self.tap.take();
            }
            self.down = down;
        }
        released
    }
}

impl BimApp {
    pub(crate) fn pick_rotation_centre(&self) -> bool {
        self.shortcuts.profile == crate::shortcuts::Profile::Archicad
            && matches!(self.sheet, Sheet::Plan(_) | Sheet::Ceiling(_) | Sheet::View3D)
    }

    fn transforming(&self) -> bool {
        self.shortcuts.profile == crate::shortcuts::Profile::Archicad
            && matches!(self.sheet, Sheet::Plan(_) | Sheet::Ceiling(_) | Sheet::View3D)
            && !self.selection.is_empty()
            && self.sketch.is_none()
            && self.ac.multiply.is_none()
            && matches!(self.tool, Tool::Move(_) | Tool::Copy(_) | Tool::Rotate { .. } | Tool::Mirror { draw: true, .. })
    }

    pub(crate) fn transform_bounds(&self) -> Option<Rect> {
        self.transforming().then_some(self.ac.gesture.bounds).flatten()
    }

    pub(crate) fn begin_transform(&mut self) {
        self.ac.gesture.bounds = None;
        self.ac.gesture.tap = None;
        self.ac.gesture.repeated = false;
        self.ac.gesture.area = None;
        if self.shortcuts.profile == crate::shortcuts::Profile::Archicad {
            self.multiple = false;
        }
    }

    pub(crate) fn repeat_transform(&self) -> bool {
        self.ac.gesture.repeated && self.transforming()
    }

    pub(crate) fn transform_keys(&mut self, ctx: &Context) {
        let enabled = self.transforming() && !ctx.egui_wants_keyboard_input();
        if let Some(many) = ctx.input(|i| self.ac.gesture.release(i, enabled)) {
            self.toggle_copy(many);
        }
    }

    fn copying(&self) -> bool {
        match self.tool {
            Tool::Copy(_) => true,
            Tool::Rotate { .. } => self.rotate_copy,
            Tool::Mirror { .. } => self.mirror_copy,
            _ => false,
        }
    }

    fn toggle_copy(&mut self, many: bool) {
        let moving = matches!(self.tool, Tool::Move(_) | Tool::Copy(_));
        let repeating = if moving { self.multiple } else { self.ac.gesture.repeated };
        let copy = !self.copying() || many != repeating;
        match self.tool {
            Tool::Move(p) | Tool::Copy(p) => {
                self.tool = if copy { Tool::Copy(p) } else { Tool::Move(p) };
                self.multiple = many && copy;
            }
            Tool::Rotate { .. } => self.rotate_copy = copy,
            Tool::Mirror { .. } => self.mirror_copy = copy,
            _ => return,
        }
        self.ac.gesture.repeated = many && copy;
    }

    pub(crate) fn transform_palette(&mut self, ui: &Ui) {
        if !self.transforming() {
            self.ac.gesture.bounds = None;
            self.ac.gesture.area = None;
            return;
        }
        let bounds = self.palette_bounds(ui.ctx());
        if bounds.width() < 191. || bounds.height() < 55. {
            return;
        }
        let at = *self.ac.gesture.area.get_or_insert_with(|| {
            // Starting from a menu or the toolbar leaves no pointer in the
            // drawing. Keep the centre of the selection clear for picking.
            let Some(at) = ui.ctx().pointer_hover_pos().filter(|p| bounds.contains(*p)) else {
                return bounds.left_top() + vec2(20., 24.);
            };
            at + vec2(if at.x < bounds.left() + 215. { 20. } else { -203. }, if at.y < bounds.top() + 85. { 58. } else { -74. })
        });
        let mut action = None;
        let mut shift = egui::Vec2::ZERO;
        let response = egui::Area::new(egui::Id::new("transform-palette"))
            .order(egui::Order::Middle)
            .constrain_to(bounds)
            .fixed_pos(at)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).inner_margin(3).fill(pal().surface).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 1.;
                        let (grip, drag) = ui.allocate_exact_size(vec2(10., 24.), Sense::drag());
                        for x in [-2., 2.] {
                            for y in [-6., -2., 2., 6.] {
                                ui.painter().circle_filled(grip.center() + vec2(x, y), 1., pal().icon);
                            }
                        }
                        shift = drag.on_hover_cursor(egui::CursorIcon::Grab).drag_delta();
                        for (id, icon, name, on) in [
                            ("cmd.move", Icon::MoveSolid, msg!("Move"), matches!(self.tool, Tool::Move(_) | Tool::Copy(_))),
                            ("cmd.rotate", Icon::RotateSolid, msg!("Rotate"), matches!(self.tool, Tool::Rotate { .. })),
                            ("ui.edit.mirror", Icon::MirrorSolid, msg!("Mirror"), matches!(self.tool, Tool::Mirror { .. })),
                            ("ui.edit.multiply", Icon::MultiplySolid, msg!("Multiply selection"), false),
                        ] {
                            if mode_response(ui, icon, name, on).on_hover_text(self.shortcuts.hints(id, 1).join(" ")).clicked() && !on {
                                action = Some(id);
                            }
                        }
                        ui.separator();
                        if mode_response(ui, Icon::Copy, msg!("Copy"), self.copying()).on_hover_text("Ctrl  /  Ctrl+Alt").clicked() {
                            self.toggle_copy(false);
                        }
                    });
                });
            });
        self.ac.gesture.bounds = Some(response.response.rect.translate(shift).expand(9.));
        self.ac.gesture.area = Some(response.response.rect.min + shift);
        if let Some(id) = action {
            let copy = self.copying();
            if id == "ui.edit.multiply" {
                self.set_tool(Tool::Modify);
            }
            self.execute_action(ui.ctx(), id);
            if copy && id != "ui.edit.multiply" && self.transforming() && !self.copying() {
                self.toggle_copy(false);
            }
            self.ac.gesture.area = Some(response.response.rect.min);
        }
    }
}
