//! Direct instance dimensions on a plan or in a model window. Section
//! properties remain in the explicitly shared type editor.
use crate::lang::t;
use crate::{BimApp, Sheet, Tool, UiId, pal, popup};
use egui::{Align, Context, Layout};
use openarchistudio_core::model::{Element, Id, Model};
use serde_json::{Value, json};
use std::sync::{Arc, Weak};

pub(crate) struct Dialog {
    source: Weak<Model>,
    id: Id,
    fields: Vec<Field>,
    error: Option<String>,
}

struct Field {
    label: &'static str,
    key: &'static str,
    original: f64,
    value: f64,
}

impl Field {
    fn new(key: &'static str, label: &'static str, value: f64) -> Self {
        Self { key, label, original: value, value }
    }
}

pub(super) fn length(m: &Model, id: Id) -> Option<f64> {
    match m.elements.get(id)? {
        Element::Wall(w) if w.plan_profile.is_empty() => Some(w.axis().length()),
        // A sloping or vertically curved member has a distinct true length.
        Element::Beam(r) if r.rise == 0. && r.end_offset.is_none_or(|z| z == r.offset) && r.start != r.end => Some(r.plan_axis().length()),
        _ => None,
    }
}

fn fields(m: &Model, id: Id) -> Vec<Field> {
    let upright = |bottom: Option<f64>, top: Option<(&'static str, &'static str, f64)>| {
        let mut v = Vec::new();
        if let Some((key, label, value)) = top {
            v.push(Field::new(key, label, value));
        }
        if let Some(offset) = bottom {
            v.push(Field::new("base_offset", "Base Offset", offset));
        }
        v
    };
    let extent = |linked: bool, height, offset| if linked { ("top_offset", "Top Offset", offset) } else { ("height", "Height", height) };
    match m.elements.get(id) {
        Some(Element::Wall(w)) => upright(
            w.attach_base.is_none().then_some(w.base_offset),
            w.attach_top.is_none().then(|| extent(w.top_level.is_some(), w.height, w.top_offset)),
        ),
        Some(Element::Column(c) | Element::StructuralColumn(c)) => upright(
            c.attach_base.is_none().then_some(c.base_offset),
            c.attach_top.is_none().then(|| extent(c.top_level.is_some(), c.height, c.top_offset)),
        ),
        Some(Element::Beam(r)) => {
            let mut rows = vec![Field::new("offset", "Start Offset", r.offset)];
            if r.plan_arc == 0. {
                rows.push(Field::new("end_offset", "End Offset", r.end_offset.unwrap_or(r.offset)));
            } else {
                rows[0].label = "Offset";
            }
            rows
        }
        Some(Element::Floor(f)) => vec![Field::new("offset", "Offset", f.offset)],
        _ => Vec::new(),
    }
}

impl Dialog {
    fn command(&self, m: &Model) -> Result<Option<(&'static str, Value)>, String> {
        let mut params = json!({"id":self.id});
        let mut changed = false;
        for row in &self.fields {
            if row.value == row.original {
                continue;
            }
            if matches!(row.key, "length" | "height") && row.value <= 0. {
                return Err(t("Enter a positive length.").into());
            }
            if row.key == "length" {
                if let Some(r) = m.run_of(self.id) {
                    let by = (r.end - r.start) * (row.value / row.original - 1.);
                    return Ok(Some(("move", json!({"ids":[self.id],"end":"end","by":[by.0,by.1]}))));
                }
                return Ok(Some(("wall_length", json!({"id":self.id,"value":row.value}))));
            }
            params[row.key] = json!(row.value);
            changed = true;
        }
        // A previously level beam has no stored end offset. Editing just
        // its start must leave the displayed end where it was.
        if changed && let Some(r) = m.run_of(self.id) {
            if r.plan_arc == 0. && r.end_offset.is_none() && params.get("end_offset").is_none() {
                params["end_offset"] = json!(r.offset);
            } else if r.plan_arc != 0. && r.end_offset.is_some() {
                params["end_offset"] = params["offset"].clone();
            }
        }
        Ok(changed.then_some(("modify", params)))
    }
}

impl BimApp {
    pub(super) fn measurable(&self) -> Option<Id> {
        let &[id] = self.selection.as_slice() else { return None };
        if self.tool != Tool::Modify
            || self.sketch.is_some()
            || self.object_doc()
            || !matches!(self.sheet, Sheet::Plan(_) | Sheet::Ceiling(_) | Sheet::View3D)
            || self.measurements.is_some()
            || self.ac.objects.settings_open()
            || self.orbit.placement_drag_active()
            || !self.free_to_edit(id)
        {
            return None;
        }
        matches!(
            self.session.model.elements.get(id),
            Some(Element::Wall(_) | Element::Floor(_) | Element::Column(_) | Element::StructuralColumn(_) | Element::Beam(_))
        )
        .then_some(id)
    }

    pub(super) fn open_measurements(&mut self, horizontal: bool) {
        let Some(id) = self.measurable() else { return };
        let m = &self.session.model;
        let fields = if horizontal {
            let Some(value) = length(m, id) else { return };
            vec![Field::new("length", "Length", value)]
        } else {
            fields(m, id)
        };
        if fields.is_empty() {
            self.open_element_settings();
            return;
        }
        self.measurements = Some(Dialog { source: Arc::downgrade(m), id, fields, error: None });
    }

    pub(crate) fn retry_measurements(&mut self, mut dialog: Dialog, reason: &str) {
        if dialog.source.ptr_eq(&Arc::downgrade(&self.session.model)) && self.measurable() == Some(dialog.id) {
            dialog.error = Some(reason.into());
            self.measurements = Some(dialog);
        }
    }

    pub(crate) fn measurements_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.measurements.take() else { return };
        let m = Arc::clone(&self.session.model);
        if !d.source.ptr_eq(&Arc::downgrade(&m)) || self.measurable() != Some(d.id) {
            self.status = crate::Status { text: t("The selection changed. Open settings again.").into(), error: true };
            return;
        }
        let (mut apply, mut cancel, mut edit_type) = (false, false, false);
        let title = if d.fields[0].key == "length" { t("Length") } else { t("Size") };
        let r = popup::Modal::new(UiId::new(("element-dimensions", d.id)), title).width(340.).show(ctx, |ui| {
            popup::body(ui, |ui| {
                egui::Grid::new("dimensions").num_columns(2).show(ui, |ui| {
                    for row in &mut d.fields {
                        let label = ui.label(t(row.label));
                        ui.add_sized([138., 22.], egui::DragValue::new(&mut row.value).speed(1.).suffix(" mm").max_decimals(4))
                            .labelled_by(label.id);
                        ui.end_row();
                    }
                });
                if let Some(error) = &d.error {
                    ui.colored_label(pal().error, error);
                }
            });
            popup::footer(ui, |ui| {
                ui.horizontal(|ui| {
                    if d.fields.iter().all(|r| r.value == r.original) && self.type_subject().is_some() {
                        edit_type = ui.button(t("Edit Type")).clicked();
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
        if edit_type {
            self.edit_type();
            return;
        }
        if apply {
            match d.command(&m) {
                Ok(None) => return,
                Ok(Some((cmd, params))) => {
                    if self.start_edit(cmd, &params) {
                        if let Some(moving) = &mut self.moving {
                            moving.retry = Some(crate::RetryEdit::Measurements(d));
                        }
                        return;
                    }
                    if self.run(cmd, params).is_some() {
                        return;
                    }
                    d.error = Some(self.status.text.clone());
                }
                Err(error) => d.error = Some(error),
            }
        }
        self.measurements = Some(d);
    }
}
