//! Four actions and four ways of setting the spacing. The pictograms are
//! constructed in screen points so they also work on scaled, dark desktops.
use super::*;

enum Diagram {
    Action(Mode),
    Method(Input),
}

fn pictogram(ui: &Ui, rect: Rect, icon: Diagram) {
    let c = rect.center();
    let p = ui.painter();
    let ink = ui.visuals().text_color();
    let line = Stroke::new(1.3, ink);
    let dot = |at, w| p.rect_stroke(Rect::from_center_size(at, vec2(w, w)), 0., line, StrokeKind::Inside);
    let arrow = |a: Pos2, b: Pos2| {
        let v: egui::Vec2 = b - a;
        let z = v.normalized();
        p.line_segment([a, b], line);
        for f in [-1., 1.] {
            p.line_segment([b, b - z * 4. + z.rot90() * (2.5 * f)], line);
        }
    };
    match icon {
        Diagram::Action(Mode::Drag) => {
            dot(c, 10.);
            for d in [vec2(0., 13.), vec2(13., 0.)] {
                arrow(c - d, c + d);
                arrow(c + d, c - d);
            }
        }
        Diagram::Action(Mode::Rotate) => {
            let at = |a: f32| c + vec2(a.cos(), a.sin()) * 11.;
            let arc: Vec<_> = (0..=19).map(|i| at(0.65 + i as f32 * 0.255)).collect();
            arrow(arc[18], arc[19]);
            p.add(egui::Shape::line(arc, line));
            let square = [vec2(-4., -4.), vec2(4., -4.), vec2(4., 4.), vec2(-4., 4.)];
            p.add(egui::Shape::closed_line(square.map(|d| c + egui::emath::Rot2::from_angle(0.5) * d).to_vec(), line));
        }
        Diagram::Action(Mode::Elevate) => {
            for y in [-9., 9.] {
                p.add(egui::Shape::closed_line(
                    [(-10., 3.), (2., 3.), (10., -3.), (-2., -3.)].map(|(x, h)| c + vec2(x, y + h)).to_vec(),
                    line,
                ));
            }
            arrow(c + vec2(0., 7.), c - vec2(0., 7.));
        }
        Diagram::Action(Mode::Matrix) => {
            for i in -1..=1 {
                for j in -1..=1 {
                    dot(c + vec2(i as f32 * 9., j as f32 * 9.), 6.);
                }
            }
        }
        Diagram::Method(method) => {
            let u = vec2((rect.width() * 0.16).min(23.), -8.);
            let v = -u.rot90().normalized() * 10.;
            let a = c - u * 1.5;
            let b = a + u * 3.;
            p.line_segment([a, b], Stroke::new(1., pal().border));
            for i in 0..=3 {
                let at = a + u * (i as f32);
                if i == 0 {
                    p.rect_filled(Rect::from_center_size(at, vec2(8., 8.)), 0., ink);
                } else {
                    dot(at, 8.);
                }
            }
            let dimension = |from: Pos2, to: Pos2, v: egui::Vec2| {
                for x in [from, to] {
                    p.line_segment([x + v * 0.5, x + v * 1.35], line);
                }
                arrow(from + v, to + v);
                arrow(to + v, from + v);
            };
            if matches!(method, Input::Both | Input::Increment | Input::Spread) {
                dimension(a, a + u, -v);
            }
            if method == Input::Distribute {
                for i in 0..3 {
                    let x = a + u * i as f32;
                    dimension(x, x + u, v);
                }
            } else if method != Input::Increment {
                dimension(a, b, v);
            }
            for at in [a, if method == Input::Increment { a + u } else { b }] {
                p.circle_filled(at, 2.1, pal().accent);
            }
            if method == Input::Both {
                p.circle_filled(a + u, 2.1, pal().accent);
            }
        }
    }
}

fn choice(ui: &mut Ui, icon: Diagram, title: &str, selected: bool) -> bool {
    let height = if matches!(icon, Diagram::Action(_)) { 36. } else { 60. };
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    r.widget_info(|| WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), selected, t(title)));
    let fill = if selected {
        crate::objects::controls::selected(ui)
    } else if r.hovered() {
        pal().hover_fill
    } else {
        ui.visuals().widgets.inactive.bg_fill
    };
    let stroke = Stroke::new(1., if selected || r.has_focus() { pal().accent } else { pal().border });
    ui.painter().rect(rect, 2., fill, stroke, StrokeKind::Inside);
    pictogram(ui, rect, icon);
    let text = RichText::new(t(title));
    let caption =
        ui.vertical_centered(|ui| ui.add(egui::Label::new(if selected { text.strong() } else { text }).wrap().sense(Sense::click()))).inner;
    r.clicked() || caption.clicked()
}

fn distance(ui: &mut Ui, value: &mut f64) {
    ui.add(egui::DragValue::new(value).speed(10.).max_decimals(3).suffix(" mm"));
}

fn count(ui: &mut Ui, n: &mut usize) {
    ui.add(egui::DragValue::new(n).range(1..=LIMIT));
}

fn fields(ui: &mut Ui, s: &mut Settings) {
    let o = &mut s.options;
    let in_3d = s.sheet == Sheet::View3D;
    let actions =
        [(Mode::Drag, msg!("Drag")), (Mode::Rotate, msg!("Rotate")), (Mode::Elevate, msg!("Elevate")), (Mode::Matrix, msg!("Matrix"))];
    ui.columns(4, |cols| {
        for (ui, (mode, title)) in cols.iter_mut().zip(actions) {
            if choice(ui, Diagram::Action(mode), title, o.mode == mode) && o.mode != mode {
                o.mode = mode;
                o.turn = if mode == Mode::Rotate { Turn::Along } else { Turn::None };
            }
        }
    });
    let manual_z = o.mode == Mode::Elevate && !(in_3d && o.pick_height);
    if manual_z && o.input == Input::Both {
        o.input = Input::Increment;
    }
    ui.separator();
    ui.label(t(msg!("Graphical input method")));
    let methods = [
        (Input::Both, msg!("Increment and Spread")),
        (Input::Increment, msg!("Increment")),
        (Input::Spread, msg!("Spread")),
        (Input::Distribute, msg!("Distribute")),
    ];
    ui.columns(4, |cols| {
        for (ui, (method, title)) in cols.iter_mut().zip(methods) {
            ui.add_enabled_ui(!manual_z || method != Input::Both, |ui| {
                if choice(ui, Diagram::Method(method), title, o.input == method) {
                    o.input = method;
                }
            });
            if method == Input::Distribute {
                ui.vertical_centered(|ui| {
                    ui.add_enabled(o.input == Input::Distribute, egui::Checkbox::new(&mut o.omit_end, "−1"))
                        .on_hover_text(t(msg!("Leave the last position empty.")));
                });
            }
        }
    });
    ui.horizontal_wrapped(|ui| match o.input {
        Input::Both => {
            ui.label(t(msg!("Pick the increment and number of copies graphically.")));
        }
        Input::Increment | Input::Distribute => {
            ui.label(t(msg!("Copies")));
            if o.mode == Mode::Matrix {
                ui.label("X");
            }
            count(ui, &mut o.counts[0]);
            if o.mode == Mode::Matrix {
                ui.label("Y");
                count(ui, &mut o.counts[1]);
            }
        }
        Input::Spread if o.mode == Mode::Rotate => {
            ui.label(t(msg!("Angular spacing")));
            ui.add(egui::DragValue::new(&mut o.angle).range(0.001..=360.).suffix("°"));
        }
        Input::Spread if !manual_z => {
            ui.label(t(msg!("Step (mm)")));
            if o.mode == Mode::Matrix {
                ui.label("X");
            }
            distance(ui, &mut o.spacing[0]);
            if o.mode == Mode::Matrix {
                ui.label("Y");
                distance(ui, &mut o.spacing[1]);
            }
        }
        Input::Spread => {}
    });
    if manual_z {
        ui.horizontal_wrapped(|ui| {
            if o.input != Input::Distribute {
                ui.label(t(msg!("Vertical increment")));
                distance(ui, &mut o.z_step);
            }
            if o.input != Input::Increment {
                ui.label(t(msg!("Total height")));
                distance(ui, &mut o.z_extent);
            }
        });
    }
    if o.mode != Mode::Matrix {
        if in_3d {
            ui.checkbox(&mut o.pick_height, t(msg!("Pick vertical displacement in 3D")));
        }
        if o.mode != Mode::Elevate && !(in_3d && o.pick_height) {
            ui.horizontal_wrapped(|ui| {
                ui.label(t(msg!("Vertical displacement")));
                distance(ui, &mut o.vertical);
            });
        }
        let rehome = s.base_z.is_some() && (o.mode == Mode::Elevate || (in_3d && o.pick_height) || o.vertical.abs() > EPS);
        ui.add_enabled(rehome, egui::Checkbox::new(&mut o.auto_level, t(msg!("Assign home story by elevation"))))
            .on_disabled_hover_text(t(msg!("Available for vertically displaced elements with a common base elevation.")));
    }
    if matches!(o.mode, Mode::Drag | Mode::Rotate) {
        ui.separator();
        ui.columns(2, |cols| {
            if o.mode == Mode::Rotate {
                cols[0].checkbox(&mut o.long_arc, t(msg!("Use the longer arc")));
            }
            let ui = &mut cols[1];
            ui.label(t(msg!("Rotation of copies")));
            ui.radio_value(&mut o.turn, Turn::None, t("None"));
            if o.mode == Mode::Rotate {
                ui.radio_value(&mut o.turn, Turn::Along, t(msg!("Rotate along path")));
            }
            ui.radio_value(&mut o.turn, Turn::Random, t(msg!("Random")));
        });
    }
}

fn validate(s: &Settings) -> Result<(), &'static str> {
    let o = &s.options;
    let axes = if o.mode == Mode::Matrix { 2 } else { 1 };
    if o.mode == Mode::Elevate && !s.vertical_pick() {
        o.manual_z()?;
    } else if !matches!(s.sheet, Sheet::Plan(_) | Sheet::Ceiling(_) | Sheet::View3D) {
        return Err(msg!("For graphical placement, open a plan or 3D view."));
    } else if o.input == Input::Spread {
        if o.mode == Mode::Rotate {
            nonzero(o.angle)?;
        } else {
            for d in &o.spacing[..axes] {
                nonzero(*d)?;
            }
        }
    } else if o.input != Input::Both {
        let mut total = 1;
        for &n in &o.counts[..axes] {
            let copies = n.saturating_sub(usize::from(o.input == Input::Distribute && o.omit_end));
            check_count(copies)?;
            total *= copies + 1;
        }
        check_count(total - 1)?;
    }
    Ok(())
}

impl BimApp {
    pub(in crate::archicad) fn multiply_dialog(&mut self, ctx: &Context, s: &mut Settings) -> bool {
        let mut exact = false;
        let mut accept = false;
        let mut cancel = false;
        let result = crate::popup::Modal::new(egui::Id::new("ac-multiply"), t(msg!("Multiply selection"))).width(600.).show(ctx, |ui| {
            let mut valid = true;
            crate::popup::body(ui, |ui| {
                fields(ui, s);
                ui.separator();
                ui.collapsing(t(msg!("Exact translation vector")), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t(msg!("Copies")));
                        count(ui, &mut s.options.counts[0]);
                        for (axis, d) in ["X", "Y", "Z"].into_iter().zip(&mut s.options.vector) {
                            ui.label(axis);
                            distance(ui, d);
                        }
                        exact = ui.add_enabled(s.options.vector.iter().any(|d| d.abs() > EPS), egui::Button::new(t("Apply"))).clicked();
                    });
                });
                if let Err(message) = validate(s) {
                    valid = false;
                    ui.colored_label(pal().error, t(message));
                } else if self.status.error {
                    ui.colored_label(pal().error, &self.status.text);
                }
            });
            crate::popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let size = vec2(100., 27.);
                    accept = ui.add_enabled(valid, egui::Button::new(t("OK")).min_size(size)).clicked()
                        || (valid && !ui.ctx().text_edit_focused() && ui.input(|i| i.key_pressed(Key::Enter)));
                    cancel = ui.add_sized(size, egui::Button::new(t("Cancel"))).clicked();
                });
            });
        });
        if cancel || result.should_close() {
            return true;
        }
        if !(accept || exact) {
            return false;
        }
        if !s.current(self) {
            self.status = Status { text: t(msg!("The view, selection or project changed. Start Multiply again.")).into(), error: true };
            return true;
        }
        self.status = Status::default();
        self.ac.multiply_options = s.options;
        if exact {
            let mut trial = s.clone();
            trial.options.auto_level = false;
            return self.multiply_commit(&trial, &repeat(s.options.counts[0], s.options.vector), None);
        }
        if s.options.mode == Mode::Elevate && !s.vertical_pick() {
            return s.options.manual_z().is_ok_and(|copies| self.multiply_commit(s, &copies, None));
        }
        self.set_tool(Tool::Copy(None));
        if self.tool == Tool::Copy(None) {
            self.ac.multiply = Some(Placement::new(Box::new(s.clone())));
            return true;
        }
        false
    }
}
