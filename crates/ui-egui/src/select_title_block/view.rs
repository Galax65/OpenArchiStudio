//! Source properties are edited once for all placements. The imported metadata
//! remains available even when a projection has no live counterpart.
use super::*;
use openarchistudio_core::{
    graphics::{self, Detail, Group},
    ids::Guid,
};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Edit {
    name: String,
    scale: f64,
    detail: Detail,
}

impl BimApp {
    pub(crate) fn edit_source_view(&mut self, source: Guid) {
        self.open_select_title_block(None);
        if let Some(d) = &mut self.select_title_block {
            d.source = Some(source);
        }
    }
}

impl SelectTitleBlock {
    pub(super) fn view_panel(&mut self, ui: &mut egui::Ui, m: &Model, key: Guid) {
        let original = m.browser.sources.iter().find(|v| v.id == key);
        let id = m.elements.id(key);
        let live = id.and_then(|id| graphics::graphics_of(m, id).map(|g| (id, g)));
        let name = m.view_name(key).or_else(|| original.map(|v| v.name.as_str())).unwrap_or("—");
        let draft = live.map(|(id, g)| {
            self.view_edits.entry(id).or_insert_with(|| Edit { name: name.to_string(), scale: graphics::scale_of(m, id), detail: g.detail })
        });
        let mut draft = draft;
        section(ui, msg!("Identification"), true, |ui| {
            if let Some(source) = original {
                field(ui, "ID", if source.code.is_empty() { "—" } else { &source.code });
                field(ui, "Folder", &source.folder);
            }
            if let Some(entry) = draft.as_deref_mut() {
                ui.horizontal(|ui| {
                    caption(ui, 144., t("Name"));
                    ui.add_sized([ui.available_width() - 2., 22.], egui::TextEdit::singleline(&mut entry.name));
                });
            } else {
                field(ui, "Name", name);
            }
            let source = m.plan_view(key).and_then(|v| m.view_name(v.level)).or_else(|| original.map(|v| v.kind.as_str())).unwrap_or(name);
            field(ui, "Source", source);
            field(ui, "GUID", &key.to_string());
        });
        if let (Some((id, g)), Some(entry)) = (live, draft) {
            section(ui, msg!("General"), true, |ui| {
                ui.horizontal(|ui| {
                    caption(ui, 144., t(msg!("Layer Combination")));
                    let combo = self.source_combos.entry(id).or_insert_with(|| m.layer_combination(id));
                    layout_combo(ui, m, id, combo);
                });
                ui.horizontal(|ui| {
                    caption(ui, 144., t(msg!("Pen set")));
                    let value =
                        self.pen_sets.entry(id).or_insert_with(|| m.pen_sets.assigned.get(&m.guid(id)).copied().unwrap_or_default());
                    crate::pen_sets::combo(ui, m, id, value, false);
                });
                ui.horizontal(|ui| {
                    caption(ui, 144., t("View Scale"));
                    ui.add_enabled_ui(g.controlled_by(m, Group::Scale).is_none(), |ui| {
                        ui.add_sized([92., 22.], egui::DragValue::new(&mut entry.scale).speed(1.).range(1.0..=100000.).prefix("1:"));
                        for n in [20, 50, 100, 200] {
                            if ui.small_button(format!("1:{n}")).clicked() {
                                entry.scale = n as f64;
                            }
                        }
                    });
                });
                ui.horizontal(|ui| {
                    caption(ui, 144., t(msg!("Detail Level")));
                    ui.add_enabled_ui(g.controlled_by(m, Group::Detail).is_none(), |ui| {
                        ComboBox::from_id_salt(("detail", id)).width(250.).selected_text(t(entry.detail.name())).show_ui(ui, |ui| {
                            for v in Detail::ALL {
                                ui.selectable_value(&mut entry.detail, v, t(v.name()));
                            }
                        });
                    });
                });
            });
        } else if original.is_some() {
            ui.colored_label(crate::pal().error, t(msg!("Only the source settings are available for this view.")));
        }
        if let Some(src) = original {
            section(ui, msg!("Original settings"), true, |ui| {
                field(ui, "Scale", &format!("1:{}", src.scale));
                for (title, value) in [
                    (msg!("Layer Combination"), &src.layers),
                    (msg!("Pen set"), &src.pens),
                    (msg!("Model view"), &src.model_options),
                    (msg!("Graphic Overrides"), &src.overrides),
                    (msg!("Renovation"), &src.renovation),
                    (msg!("Dimensions"), &src.dimensions),
                ] {
                    field(ui, title, if value.is_empty() { "—" } else { value });
                }
                if let Some([a, b]) = src.zoom {
                    field(ui, "Zoom", &format!("{:.1}, {:.1}  –  {:.1}, {:.1} mm", a.0, a.1, b.0, b.1));
                }
            });
        }
        section(ui, msg!("Drawing placement"), true, |ui| {
            for (_, e) in m.elements.iter() {
                if let Element::Viewport(v) = e
                    && v.view == key
                    && let Some(s) = m.sheet(v.sheet)
                {
                    field(ui, &s.number, &format!("{} · 1:{:.2} · {:.1}°", s.name, v.scale, v.angle));
                }
            }
            if live.is_none()
                && let Some(src) = original
            {
                for p in &src.placements {
                    if let Some(s) = m.sheet(p.sheet) {
                        field(ui, &s.number, &format!("{} · 1:{:.2} · {:.1}°", s.name, p.scale, p.angle));
                    }
                }
            }
        });
    }

    pub(super) fn view_commands(&self, m: &Model, out: &mut Vec<(&str, serde_json::Value)>) {
        for (&id, entry) in &self.view_edits {
            if let Some(g) = graphics::graphics_of(m, id) {
                if entry.name.trim() != m.view_name(id).unwrap_or_default() {
                    let args = if m.level(id).is_some() {
                        json!({"level":id,"plan":"floor","rename":entry.name.trim()})
                    } else {
                        json!({"id":id,"rename":entry.name.trim()})
                    };
                    out.push(("rename", args));
                }
                if entry.scale != graphics::scale_of(m, id) {
                    out.push(("scale", json!({"view":id,"scale":entry.scale})));
                }
                if g.detail != entry.detail {
                    out.push(("detail", json!({"view":id,"detail":entry.detail.name()})));
                }
            }
        }
        for (&view, &key) in &self.source_combos {
            if key != m.layer_combination(view) {
                out.push(("layers", json!({"view":view,"combination":key})));
            }
        }
        for (&id, &key) in &self.pen_sets {
            if key != m.pen_sets.assigned.get(&m.guid(id)).copied().unwrap_or_default() {
                let target = if matches!(m.elements.get(id), Some(Element::Viewport(_) | Element::Image(_))) { "drawing" } else { "view" };
                out.push(("pen_sets", json!({(target):id,"set":key})));
            }
        }
    }
}
