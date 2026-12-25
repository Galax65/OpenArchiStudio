//! Small project dialogs reached from the Archicad keyboard profile.
use super::*;

pub(crate) enum Dialog {
    Offset { ids: Vec<Id>, step: [f64; 3], copies: Option<usize> },
    Stories(Vec<(Id, String, f64)>),
    Place(Value),
    Elevation { id: Id, top: Option<bool>, original: f64, z: f64 },
}

impl Dialog {
    fn title(&self) -> &'static str {
        match self {
            Self::Offset { copies: None, .. } => msg!("Elevate selection"),
            Self::Offset { .. } => msg!("Multiply selection"),
            Self::Stories(_) => msg!("Story settings"),
            Self::Elevation { top: Some(true), .. } => msg!("Top elevation"),
            Self::Elevation { top: Some(false), .. } => msg!("Bottom elevation"),
            Self::Elevation { top: None, .. } => msg!("Z coordinate"),
            Self::Place(_) => msg!("Place current view on layout"),
        }
    }
}

impl BimApp {
    pub(crate) fn ac_trim_roof(&mut self) {
        if !self.trimming_walls() || self.selected_attachable().is_empty() {
            self.status = Status { text: t(msg!("Select walls to trim")).into(), error: true };
            return;
        }
        self.attachment = AttachmentMode::Trim;
        self.set_tool(Tool::Attach);
    }

    pub(crate) fn ac_elevation(&mut self, top: Option<bool>) {
        let m = &self.session.model;
        let elevation = |id| match m.elements.get(id)? {
            Element::Floor(f) => {
                Some(m.elevation(f.level) + f.offset - if top == Some(false) { m.types.floor.get(&f.type_name)?.thickness } else { 0. })
            }
            Element::Wall(w) if w.attach_top.is_none() && w.attach_base.is_none() => {
                Some(if top == Some(true) { m.top_z(w) } else { m.base_z(w) })
            }
            Element::Level(l) => Some(l.elevation),
            _ => None,
        };
        if let &[id] = self.selection.as_slice()
            && let Some(z) = elevation(id)
        {
            self.ac.action = Some(Dialog::Elevation { id, top, original: z, z });
        } else {
            self.status = Status { text: t(msg!("Select one slab, level or unattached wall")).into(), error: true };
        }
    }

    pub(crate) fn ac_add_guide(&mut self) {
        if let Some(key) = self.plan_key() {
            self.set_tool(Tool::Modify);
            self.ac.guides.start(key);
            self.status = Status { text: t(msg!("Pick two points on the guide line")).into(), error: false };
        }
    }

    pub(crate) fn ac_distribute(&mut self, multiply: bool) {
        if self.selection.is_empty() {
            self.status = Status { text: t(msg!("Select elements first")).into(), error: true };
            return;
        }
        self.ac.action = Some(Dialog::Offset { ids: self.selection.clone(), step: [0.; 3], copies: multiply.then_some(1) });
    }

    pub(crate) fn ac_stories(&mut self) {
        self.ac.action =
            Some(Dialog::Stories(self.session.model.levels().into_iter().map(|(id, l)| (id, l.name.clone(), l.elevation)).collect()));
    }

    pub(crate) fn ac_place_view(&mut self) {
        let view = match self.sheet {
            Sheet::View3D if self.active_3d().is_none() => json!("{3D}"),
            Sheet::Paper(_) => Value::Null,
            _ => json!(self.export_source()),
        };
        if view.is_null() {
            self.status = Status { text: t(msg!("No view to place")).into(), error: true };
        } else if self.session.model.sheets().is_empty() {
            self.status = Status { text: t(msg!("Create a layout first")).into(), error: true };
        } else {
            self.ac.action = Some(Dialog::Place(view));
        }
    }

    pub(crate) fn ac_fit_selection(&mut self) {
        if let Some((level, [lo, hi])) = openarchistudio_core::inquiry::shown(&self.session.model, &self.selection) {
            let selected = self.selection.clone();
            self.open_sheet(Sheet::Plan(level));
            self.canvas.show(level, lo, hi);
            self.selection = selected;
            self.keep_visible_selection();
        } else {
            self.status = Status { text: t(msg!("No plan for this selection")).into(), error: true };
        }
    }

    pub(super) fn ac_action_dialog(&mut self, ctx: &Context) {
        let Some(mut action) = self.ac.action.take() else { return };
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            return;
        }
        let mut open = true;
        let mut done = false;
        let title = action.title();
        let m = Arc::clone(&self.session.model);
        let shown = egui::Window::new(t(title)).collapsible(false).open(&mut open).show(ctx, |ui| {
            let mut commands = Vec::new();
            match &mut action {
                Dialog::Offset { ids, step, copies } => {
                    if let Some(count) = copies {
                        ui.horizontal(|ui| {
                            ui.label(t(msg!("Copies")));
                            ui.add(egui::DragValue::new(count).range(1..=1000));
                        });
                    }
                    ui.label(t(msg!("Step (mm)")));
                    ui.horizontal(|ui| {
                        for (axis, d) in ["X", "Y", "Z"].into_iter().zip(step.iter_mut()).skip(if copies.is_some() { 0 } else { 2 }) {
                            ui.label(axis);
                            ui.add(egui::DragValue::new(d).speed(10.).max_decimals(3));
                        }
                    });
                    if ui.add_enabled(step.iter().any(|d| d.abs() > 1e-6), egui::Button::new(t("Apply"))).clicked() {
                        for i in 1..=copies.unwrap_or(1) {
                            let by = step.map(|d| d * i as f64);
                            commands.push((if copies.is_some() { "copy" } else { "move" }, json!({"ids":ids,"by":by})));
                        }
                    }
                }
                Dialog::Stories(rows) => {
                    egui::ScrollArea::vertical().max_height(440.).show(ui, |ui| {
                        egui::Grid::new("ac-stories").striped(true).show(ui, |ui| {
                            ui.label(t("Name"));
                            ui.label(t(msg!("Elevation (mm)")));
                            ui.end_row();
                            for (_, name, z) in rows.iter_mut() {
                                ui.add(egui::TextEdit::singleline(name).desired_width(200.));
                                ui.add(egui::DragValue::new(z).speed(10.).max_decimals(3));
                                ui.end_row();
                            }
                        });
                    });
                    if ui.button(t("Apply")).clicked() {
                        for (id, name, z) in rows.iter() {
                            if let Some(Element::Level(l)) = m.elements.get(*id) {
                                if *name != l.name {
                                    commands.push(("rename", json!({"id":id,"rename":name})))
                                }
                                let dz = z - l.elevation;
                                if dz.abs() > 1e-6 {
                                    commands.push(("move", json!({"ids":[id],"by":[0,0,dz]})))
                                }
                            }
                        }
                        done = commands.is_empty();
                    }
                }
                Dialog::Elevation { id, top, original, z } => {
                    ui.horizontal(|ui| {
                        ui.label(t(msg!("Elevation (mm)")));
                        ui.add(egui::DragValue::new(z).speed(10.).max_decimals(3));
                    });
                    if ui.button(t("Apply")).clicked() {
                        let dz = *z - *original;
                        if dz.abs() <= 1e-6 {
                            done = true;
                        } else if let (Some(Element::Wall(w)), Some(is_top)) = (m.elements.get(*id), *top) {
                            let mut params = json!({"id":id});
                            if is_top {
                                if w.top_level.is_some() {
                                    params["top_offset"] = json!(w.top_offset + dz);
                                } else {
                                    params["height"] = json!(w.height + dz);
                                }
                            } else {
                                params["base_offset"] = json!(w.base_offset + dz);
                                if w.top_level.is_none() {
                                    params["height"] = json!(w.height - dz);
                                }
                            }
                            commands.push(("modify", params));
                        } else {
                            commands.push(("move", json!({"ids":[id],"by":[0,0,dz]})));
                        }
                    }
                }
                Dialog::Place(view) => {
                    ui.label(t(msg!("Choose a layout")));
                    egui::ScrollArea::vertical().max_height(440.).show(ui, |ui| {
                        for sheet in self.layout_ids() {
                            if let Some(Element::Sheet(s)) = m.elements.get(sheet)
                                && ui.button(format!("{}  {}", s.number, s.name)).clicked()
                                && self.run("place", json!({"sheet":sheet,"view":view})).is_some()
                            {
                                self.open_sheet(Sheet::Paper(sheet));
                                done = true;
                            }
                        }
                    });
                }
            }
            if !commands.is_empty() {
                match self.exec_batch(title, &commands) {
                    Ok(_) => {
                        done = true;
                        self.status = Status::default();
                    }
                    Err(text) => self.status = Status { text, error: true },
                }
            }
            if self.status.error {
                ui.label(&self.status.text);
            }
        });
        if let Some(r) = shown {
            crate::capture::dialog(ctx, t(title), r.response.rect);
        }
        if open && !done {
            self.ac.action = Some(action);
        }
    }
}
