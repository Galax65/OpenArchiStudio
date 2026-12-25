//! Find (Ctrl+F, and the Find button of the toolbar and the title bar): every tool and command the window runs by name
//! (`shortcuts::ACTIONS`, the ones a shortcut can be given) and every view the Project Browser opens, found by the words typed.
//! Enter takes the first, a click the one clicked; Escape or a click elsewhere closes it. On an object tab it lists what the
//! object document does and its own views, and runs them on the document (`object_find_actions`): never the project's tools,
//! which would change the project out of sight.

use egui::{Align2, Area, Context, Frame, Id as UiId, Key, Order, RichText, Sense, TextEdit, WidgetInfo, WidgetType, vec2};

use openarchistudio_core::model::Id;

use crate::lang::t;
use crate::style::pal;
use crate::{BimApp, Sheet};

/// The most rows Find lists.
const MOST: usize = 12;

/// What a row of Find does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Found {
    /// A tool or command, by its stable action id.
    Action(crate::shortcuts::ActionId),
    /// An object document's own command, by its English name.
    ObjectAction(&'static str),
    View(Sheet),
    Select(String),
    /// A 3D view: the default `{3D}` when none.
    View3D(Option<Id>),
    /// A view of the active object document: none, its {3D}.
    ObjectView(Option<openarchistudio_core::object::views::Which>),
    /// A function a plugin registered, by its command id (`plugin:<plugin>:<function>`), run as its ribbon button runs it.
    Plugin(String),
}

/// Whether `label` has every word of `query` in it, whatever their case. Nothing typed matches nothing.
pub(crate) fn matches(label: &str, query: &str) -> bool {
    let label = crate::lang::fold_case(label);
    let mut words = query.split_whitespace().peekable();
    words.peek().is_some() && words.all(|w| label.contains(&crate::lang::fold_case(w)))
}

/// Where a row named `label` stands among what `query` finds: the one of that very name, those that start with it, the rest.
fn rank(label: &str, query: &str) -> u8 {
    let (label, query) = (crate::lang::fold_case(label), crate::lang::fold_case(query.trim()));
    if label == query {
        0
    } else if label.starts_with(&query) {
        1
    } else {
        2
    }
}

/// The Find button on OpenArchiStudio's title bar: a search icon, its name, and Ctrl F.
pub(crate) fn button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(96.0, 24.0), Sense::click());
    let name = t("Find");
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    let p = ui.painter();
    let (ink, ground) = crate::style::icon_inks();
    p.rect_filled(rect, 6.0, if r.hovered() { ground } else { pal().app_bar_hover.gamma_multiply(0.6) });
    if r.has_focus() {
        p.rect_stroke(rect, 6.0, crate::style::focus_ring(), egui::StrokeKind::Inside);
    }
    let icon = egui::Rect::from_center_size(rect.left_center() + vec2(14.0, 0.0), vec2(15.0, 15.0));
    crate::icons::paint(p, crate::icons::Icon::Search, icon, ink);
    let font = egui::FontId::proportional(12.5);
    let said = p.text(rect.left_center() + vec2(28.0, 0.0), Align2::LEFT_CENTER, name, font.clone(), ink);
    // Its shortcut where a language's word leaves it room.
    let hint = p.layout_no_wrap("Ctrl F".to_string(), font, pal().app_bar_muted);
    if said.right() + 4.0 + hint.size().x <= rect.right() - 6.0 {
        p.galley(egui::pos2(rect.right() - 6.0 - hint.size().x, rect.center().y - hint.size().y / 2.0), hint, pal().app_bar_muted);
    }
    r.on_hover_text(t("Find a tool, a view or a setting (Ctrl+F)"))
}

impl BimApp {
    /// What Find lists for `query`: the tools and commands, then the views, the ones named as typed first, `MOST` at most; each with the bindings it has.
    pub(crate) fn find_matches(&self, query: &str) -> Vec<(String, Option<String>, Found)> {
        if self.active_object().is_some() {
            return self.object_find_matches(query);
        }
        let actions = crate::shortcuts::registry().actions().iter().filter(|a| a.kind.bindable()).map(|a| {
            let label = t(a.label).to_string();
            let keys = self.shortcuts.hints(&a.id, 2).join(", ");
            (label, if keys.is_empty() { None } else { Some(keys) }, Found::Action(a.id.clone()))
        });
        let views = self.openable().into_iter().map(|(label, f)| (label, None, f));
        // The plugins' functions, as their ribbon tabs and the Tools palette list them.
        let owners = self.plugins.owners();
        let plugin_commands = self.plugins.plugins.iter().filter(|p| p.status.is_loaded()).flat_map(|p| {
            p.manifest
                .functions
                .iter()
                .filter_map(|f| {
                    let id = format!("plugin:{}:{}", p.manifest.id, f.id);
                    let owner = owners.get(&id)?;
                    Some((format!("{} · {}", f.label, owner), None, Found::Plugin(id)))
                })
                .collect::<Vec<_>>()
        });
        // A pasted element ID, GUID or list of IDs is also a direct selection.
        let select = (!query.trim().is_empty() && query.len() <= 4096)
            .then(|| {
                let found = openarchistudio_core::inquiry::find(&self.session.model, query);
                if found.ids.is_empty() || !found.missing.is_empty() || !found.library.is_empty() {
                    return None;
                }
                let n = found.ids.len();
                Some((format!("{} · {n}", t("Select by ID")), None, Found::Select(query.into())))
            })
            .flatten();
        let mut found: Vec<(String, Option<String>, Found)> = select
            .into_iter()
            .chain(actions)
            .chain(plugin_commands)
            .chain(views)
            .filter(|(label, keys, found)| {
                let all_bindings = match found {
                    Found::Action(id) => {
                        self.shortcuts.bindings(id).iter().map(|b| crate::shortcuts::display_binding(*b)).collect::<Vec<_>>().join(" ")
                    }
                    _ => String::new(),
                };
                matches!(found, Found::Select(_))
                    || matches(label, query)
                    || matches(keys.as_deref().unwrap_or(""), query)
                    || matches(&all_bindings, query)
                    || matches(
                        match found {
                            Found::Action(id) => id,
                            _ => "",
                        },
                        query,
                    )
            })
            .collect();
        // Enter takes the first: "wall" is the Wall tool before the tools with a wall in their names.
        found.sort_by_key(|(label, _, what)| if matches!(what, Found::Select(_)) { 0 } else { rank(label, query) });
        found.truncate(MOST);
        found
    }

    /// What Find lists on an object tab: the object document's commands, then its views.
    fn object_find_matches(&self, query: &str) -> Vec<(String, Option<String>, Found)> {
        use openarchistudio_core::object::views::{Side, Which};
        let actions = self.object_find_actions().into_iter().map(|a| (t(a).to_string(), None, Found::ObjectAction(a)));
        let views = [None, Some(Which::Plan), Some(Which::Ceiling)]
            .into_iter()
            .chain(Side::ALL.iter().map(|s| Some(Which::Elevation(*s))))
            .map(|w| (crate::editor::views::view_title(w), None, Found::ObjectView(w)));
        let mut found: Vec<_> = actions.chain(views).filter(|(label, ..)| matches(label, query)).collect();
        found.sort_by_key(|(label, ..)| rank(label, query));
        found.truncate(MOST);
        found
    }

    /// Find, while it's open: a field across the top of the window, and under it what matches.
    pub(crate) fn find_window(&mut self, ctx: &Context) {
        // Whether it was open last frame: the click that opened it (its button's) is no click beside it.
        let was_open = UiId::new("find-was-open");
        let Some(mut query) = self.find.take() else {
            ctx.data_mut(|d| d.insert_temp(was_open, false));
            return;
        };
        let found = self.find_matches(&query);
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut run = None;
        let shown = Area::new(UiId::new("find")).order(Order::Foreground).anchor(Align2::CENTER_TOP, vec2(0.0, 52.0)).show(ctx, |ui| {
            Frame::popup(ui.style()).fill(pal().surface).show(ui, |ui| {
                ui.set_width(460.0);
                let field = ui.add(
                    TextEdit::singleline(&mut query)
                        .hint_text(t(openarchistudio_i18n::msg!("Find a command, view or element by ID")))
                        .desired_width(f32::INFINITY)
                        .font(egui::TextStyle::Heading),
                );
                if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    run = found.first().map(|(.., f)| f.clone());
                }
                field.request_focus();
                if !found.is_empty() {
                    ui.add_space(4.0);
                }
                for (label, key, f) in &found {
                    let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
                    row.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
                    if row.hovered() {
                        ui.painter().rect_filled(rect, 4.0, pal().hover_fill);
                    }
                    let font = egui::FontId::proportional(13.0);
                    ui.painter().text(rect.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, label, font.clone(), pal().text);
                    if let Some(key) = key {
                        ui.painter().text(rect.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, key.as_str(), font, pal().muted);
                    }
                    if row.clicked() {
                        run = Some(f.clone());
                    }
                }
                if found.is_empty() && !query.trim().is_empty() {
                    ui.label(RichText::new(t("Nothing by that name")).color(pal().muted));
                }
            });
        });
        // A click beside it closes it, as a menu's does.
        let (clicked, at) = ctx.input(|i| (i.pointer.primary_clicked(), i.pointer.interact_pos()));
        if clicked && at.is_some_and(|p| !shown.response.rect.contains(p)) && ctx.data(|d| d.get_temp::<bool>(was_open)) == Some(true) {
            close = true;
        }
        ctx.data_mut(|d| d.insert_temp(was_open, run.is_none() && !close));
        match run {
            // On an object tab, the object document's own (Find lists nothing else there).
            Some(Found::Action(a)) if self.active_object().is_some() => {
                if let Some(def) = crate::shortcuts::registry().get(&a) {
                    self.object_find_action(def.label);
                }
            }
            Some(Found::ObjectAction(a)) => {
                self.object_find_action(a);
            }
            Some(Found::Action(a)) => {
                self.execute_action(ctx, &a);
            }
            Some(Found::ObjectView(which)) => {
                if let Some(ed) = self.active_object_mut() {
                    ed.views.show(which);
                }
            }
            Some(Found::Select(text)) => self.select_named(&text, false, true),
            Some(Found::View(sheet)) => self.open_sheet(sheet),
            Some(Found::View3D(id)) => self.open_3d(id),
            Some(Found::Plugin(id)) => {
                let label = self.plugins.owners().get(id.as_str()).cloned().unwrap_or_else(|| id.clone());
                self.run_plugin_function(&id, label, ctx);
            }
            None if !close => self.find = Some(query),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn every_word_typed_is_in_the_label_whatever_its_case_and_order() {
        assert!(matches("Floor Plan: Level 2", "level 2 plan"));
        assert!(matches("Wall", "WA"));
        assert!(!matches("Ceiling", "wall"));
        assert!(!matches("Wall", ""), "nothing typed lists nothing");
    }
}
