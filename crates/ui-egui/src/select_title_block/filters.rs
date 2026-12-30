//! Filter model categories and vertical limits without changing the saved view until OK.
use super::*;
use openarchistudio_core::graphics::{self, Graphics, Group, StoryRange};
use openarchistudio_core::ids::Guid;
use openarchistudio_core::model::{MAX_COORD, MIN_SECTION_BOX, SectionBox};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Filter {
    shown: BTreeSet<&'static str>,
    stories: Option<StoryRange>,
    clipping: bool,
    bounds: Option<SectionBox>,
}

impl Filter {
    pub(super) fn of(m: &Model, id: Id, g: &Graphics) -> Self {
        let bounds = match m.elements.get(id) {
            Some(Element::View3D(view)) => view.section_box,
            _ => None,
        };
        Self {
            shown: graphics::MODEL.into_iter().filter(|cat| g.shows_in_3d(cat)).collect(),
            stories: g.stories_3d,
            clipping: bounds.is_some_and(|b| b.on),
            bounds,
        }
    }

    pub(super) fn take_from(&mut self, from: Self, categories: bool) {
        if categories {
            self.shown = from.shown;
        }
        self.stories = from.stories;
        self.clipping = from.clipping;
        self.bounds = from.bounds.or(self.bounds);
    }

    pub(super) fn changes(&self, before: &Self, id: Id, out: &mut Vec<(&str, serde_json::Value)>) {
        let mut patch = json!({"view":id});
        if self.stories != before.stories {
            patch["stories_3d"] = json!(self.stories);
        }
        if self.shown != before.shown {
            patch["show"] = json!(self.shown.difference(&before.shown).collect::<Vec<_>>());
            patch["hide"] = json!(before.shown.difference(&self.shown).collect::<Vec<_>>());
        }
        if patch.as_object().is_some_and(|o| o.len() > 1) {
            out.push(("graphics", patch));
        }
        if self.clipping != before.clipping || self.bounds != before.bounds {
            let mut params = json!({"view":id,"on":self.clipping});
            if let Some(b) = self.bounds {
                params["min"] = json!(b.min);
                params["max"] = json!(b.max);
            }
            out.push(("section_box", params));
        }
    }
}

fn choose_level(ui: &mut egui::Ui, m: &Model, levels: &[(Id, &openarchistudio_core::model::Level)], caption: &str, key: &mut Guid) {
    ui.horizontal(|ui| {
        super::caption(ui, 95., t(caption));
        crate::dropdown::field(ui, caption).selected_text(m.level(*key).map_or("—", |l| l.name.as_str())).show_ui(ui, |ui| {
            for &(id, l) in levels.iter().rev() {
                ui.selectable_value(key, m.guid(id), &l.name);
            }
        });
    });
}

pub(super) struct Dialog {
    pub(super) id: Id,
    pub(super) filter: Filter,
    pub(super) search: String,
}

impl Dialog {
    fn body(&mut self, ui: &mut egui::Ui, m: &Model) {
        let f = &mut self.filter;
        section(ui, msg!("Stories to show in 3D"), true, |ui| {
            let levels = m.levels();
            ui.horizontal(|ui| {
                if ui.radio(f.stories.is_none(), t(msg!("Infinite"))).clicked() {
                    f.stories = None;
                }
                if let (Some((first, _)), Some((last, _))) = (levels.first(), levels.last())
                    && ui.radio(f.stories.is_some(), t(msg!("Limited"))).clicked()
                {
                    f.stories.get_or_insert(StoryRange { first: m.guid(*first), last: m.guid(*last), cut: false });
                }
            });
            if let Some(r) = &mut f.stories {
                choose_level(ui, m, &levels, "From", &mut r.first);
                choose_level(ui, m, &levels, "To", &mut r.last);
                ui.checkbox(&mut r.cut, t(msg!("Trim elements to story range")));
            }
        });
        section(ui, msg!("Section Box"), false, |ui| {
            ui.checkbox(&mut f.clipping, t(msg!("Enable section box")));
            if let Some(b) = &mut f.bounds {
                ui.add_enabled_ui(f.clipping, |ui| {
                    egui::Grid::new("clip-bounds").show(ui, |ui| {
                        ui.label("");
                        ui.label(t("Minimum"));
                        ui.label(t("Maximum"));
                        ui.end_row();
                        for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
                            ui.label(*axis);
                            ui.add(egui::DragValue::new(&mut b.min[i]).range(-MAX_COORD..=b.max[i] - MIN_SECTION_BOX).suffix(" mm"));
                            ui.add(egui::DragValue::new(&mut b.max[i]).range(b.min[i] + MIN_SECTION_BOX..=MAX_COORD).suffix(" mm"));
                            ui.end_row();
                        }
                    });
                });
            }
        });
        section(ui, msg!("Element types in 3D"), true, |ui| {
            let controlled = graphics::graphics_of(m, self.id).is_some_and(|g| g.controlled_by(m, Group::Categories).is_some());
            ui.add_enabled_ui(!controlled, |ui| {
                ui.horizontal(|ui| {
                    let mut all = f.shown.len() == graphics::MODEL.len();
                    if ui
                        .add(
                            egui::Checkbox::new(&mut all, t(msg!("All types")))
                                .indeterminate(!f.shown.is_empty() && f.shown.len() < graphics::MODEL.len()),
                        )
                        .changed()
                    {
                        f.shown.clear();
                        if all {
                            f.shown.extend(graphics::MODEL);
                        }
                    }
                    ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(t("Search")).desired_width(258.));
                });
                let needle = self.search.trim().to_lowercase();
                let mut rows: Vec<_> = graphics::MODEL
                    .into_iter()
                    .map(|cat| (cat, crate::lang::category(cat, true)))
                    .filter(|(_, name)| name.to_lowercase().contains(&needle))
                    .collect();
                rows.sort_by_cached_key(|(_, name)| crate::lang::sort_key(name));
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ScrollArea::vertical().id_salt("filter-categories").max_height(280.).auto_shrink([false, false]).show(ui, |ui| {
                        ui.columns(2, |cols| {
                            let middle = rows.len().div_ceil(2);
                            for (i, (cat, name)) in rows.into_iter().enumerate() {
                                let ui = &mut cols[usize::from(i >= middle)];
                                let mut shown = f.shown.contains(cat);
                                if ui.push_id(cat, |ui| ui.checkbox(&mut shown, name)).inner.changed() {
                                    if shown {
                                        f.shown.insert(cat);
                                    } else {
                                        f.shown.remove(cat);
                                    }
                                }
                            }
                        });
                    });
                });
            });
        });
    }
}

impl BimApp {
    pub(super) fn saved_filter_dialog(&mut self, ctx: &Context, mut d: SelectTitleBlock, mut dialog: Dialog) {
        let m = d.working_3d.as_ref().unwrap_or(&self.session.model);
        let (mut apply, mut cancel) = (false, false);
        let valid = dialog.filter.stories.is_none_or(|r| m.elevation(r.first) <= m.elevation(r.last));
        let r = Modal::new(UiId::new("source-3d-filter"), t(msg!("Filter and Cut Elements in 3D"))).width(600.).show(ctx, |ui| {
            crate::popup::body_salted(ui, dialog.id, |ui| {
                dialog.body(ui, m);
                if !valid {
                    ui.colored_label(crate::pal().error, t(msg!("The first story cannot be above the last story.")));
                }
            });
            crate::popup::footer(ui, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    apply = ui.add_enabled(valid, egui::Button::new(t("OK")).min_size(egui::vec2(88., 24.))).clicked();
                    cancel = ui.add_sized([88., 24.], egui::Button::new(t("Cancel"))).clicked();
                });
            });
        });
        if apply {
            if let Some(entry) = d.view_edits.get_mut(&dialog.id) {
                entry.filter = Some(dialog.filter);
            }
        } else if !cancel && !r.should_close() {
            d.filter_editor = Some(dialog);
        }
        self.select_title_block = Some(d);
    }
}
