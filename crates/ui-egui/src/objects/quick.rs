//! Placement operations from the plan and 3D context menus. Reuse the
//! settings draft and the same atomic commit, without evaluating a preview.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QuickAction {
    Move,
    Size,
    Resize,
    Mirror,
    Reverse,
    Turn(u16),
}

impl QuickAction {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Move => msg!("Move"),
            Self::Size => msg!("Size"),
            Self::Resize => msg!("Resize with handles"),
            Self::Mirror => msg!("Mirror"),
            Self::Reverse => msg!("Flip Facing"),
            Self::Turn(_) => msg!("Rotate"),
        }
    }
}

impl BimApp {
    pub(crate) fn placement_actions(&self) -> Vec<QuickAction> {
        use QuickAction::*;
        let [id] = self.selection.as_slice() else { return Vec::new() };
        if self.tool != Tool::Modify
            || self.sketch.is_some()
            || self.object_doc()
            || !matches!(self.sheet, Sheet::Plan(_) | Sheet::Ceiling(_) | Sheet::View3D)
            || self.ac.objects.settings_open()
            || self.orbit.placement_drag_active()
        {
            return Vec::new();
        }
        let model = &self.session.model;
        let hosted = match model.elements.get(*id) {
            Some(Element::Door(_) | Element::Window(_)) => true,
            Some(Element::Component(c))
                if c.adaptive.is_none()
                    && c.host.is_none()
                    && model.objects.get(&c.object).is_some_and(|f| f.adaptive.is_none() && !f.is_annotation() && !f.is_paper()) =>
            {
                false
            }
            _ => return Vec::new(),
        };
        if self.sheet != Sheet::View3D || model.is_pinned(*id) {
            return vec![Size];
        }
        if !hosted {
            return vec![Move, Size, Mirror, Turn(90)];
        }
        let mut actions = vec![Move, Size];
        if let Some(Element::Door(o) | Element::Window(o)) = model.elements.get(*id)
            && model.wall(o.host).is_some_and(|w| w.arc == 0.)
            && let Some(f) = o.object.as_ref().and_then(|key| model.objects.get(key))
            && f.allows_overrides()
            && ["Width", "Height"].iter().any(|name| {
                dimension_parameter(f, model, name)
                    .is_some_and(|p| editable_input(p) && p.input.as_ref().is_none_or(|i| i.choices.is_empty()))
            })
        {
            actions.push(Resize);
        }
        actions.extend([Mirror, Reverse, Turn(180)]);
        actions
    }

    pub(crate) fn placement_action(&mut self, action: QuickAction) {
        if !self.placement_actions().contains(&action) {
            return;
        }
        let id = self.selection[0];
        match action {
            QuickAction::Size => {
                self.open_element_settings();
                if let Some(d) = &mut self.ac.objects.dialog {
                    d.quick_size = true;
                }
            }
            QuickAction::Move => {
                let model = self.view_model();
                self.orbit.move_placement(&model, id);
            }
            QuickAction::Resize => {
                let model = self.view_model();
                // Evaluate conditional controls only on request. The numeric
                // dialog still explains a size that has no active handle.
                if openarchistudio_core::groups::held(&model, &[id], self.session.group_scope().as_ref()).is_some()
                    || !self.orbit.resize_opening(&model, id)
                {
                    self.placement_action(QuickAction::Size);
                }
            }
            _ => {
                let m = &self.session.model;
                let change = match (m.elements.get(id), action) {
                    (Some(Element::Window(o) | Element::Door(o)), QuickAction::Mirror) => json!({"id":id,"flip_hand":!o.flip_hand}),
                    (Some(Element::Window(o) | Element::Door(o)), QuickAction::Reverse) => json!({"id":id,"flip_facing":!o.flip_facing}),
                    // A half turn about the opening's vertical axis reverses
                    // both local directions without replacing or moving its host.
                    (Some(Element::Window(o) | Element::Door(o)), QuickAction::Turn(180)) => {
                        json!({"id":id,"flip_facing":!o.flip_facing,"flip_hand":!o.flip_hand})
                    }
                    (Some(Element::Component(c)), QuickAction::Turn(degrees)) => {
                        json!({"id":id,"angle":(c.angle + f64::from(degrees)).rem_euclid(360.)})
                    }
                    (Some(Element::Component(c)), QuickAction::Mirror) => json!({"id":id,"mirrored":!c.mirrored}),
                    _ => return,
                };
                self.run("modify", change);
            }
        }
    }

    pub(super) fn quick_size_window(&mut self, ctx: &Context, mut d: Dialog) {
        let model = Arc::clone(&self.session.model);
        let system = d.system_definition();
        let Some(f) = system.as_deref().or_else(|| model.objects.get(&d.object)) else { return };
        let (mut apply, mut cancel) = (false, false);
        let title = format!("{} · {}", t("Size"), t("This object"));
        let r = popup::Modal::new(UiId::new(("placement-size", &d.ids)), title).width(340.).show(ctx, |ui| {
            popup::body(ui, |ui| {
                ui.add(egui::Label::new(&d.variant).truncate()).on_hover_text(&d.variant);
                let states = f.input_states_in(&d.variant, &d.edits, d.wall_depth(&model));
                parameter_rows(ui, &model, f, &mut d, &states, true);
                if let Some(z) = &mut d.sill {
                    ui.horizontal(|ui| {
                        let label = if d.category == "window" { t("Sill of selected window") } else { t("From wall base") };
                        let name = ui.add_sized([108., 21.], egui::Label::new(label).wrap());
                        ui.add_sized([100., 21.], egui::DragValue::new(z).speed(1.).suffix(" mm")).labelled_by(name.id);
                    });
                }
                if let Some(err) = &d.error {
                    ui.colored_label(pal().error, err);
                }
            });
            popup::footer(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button(t("Object Settings")).clicked() {
                        d.quick_size = false;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        apply = ui.button(t("OK")).clicked();
                        cancel = ui.button(t("Cancel")).clicked();
                    });
                });
            });
        });
        if cancel || r.should_close() {
            return;
        }
        if apply {
            match self.accept_object(&d) {
                Ok(()) => return,
                Err(e) => d.error = Some(e),
            }
        }
        self.ac.objects.dialog = Some(d);
    }
}
