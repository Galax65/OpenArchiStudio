//! Project layers, shared by the Info Box, Quick Options and view settings.
use super::*;
use crate::{icons::Icon, objects::controls};
use openarchistudio_core::project_layers::{Catalogue, Combination, Layer, assignable};

#[derive(Default)]
pub(crate) struct Palette {
    pub dialog: Option<Dialog>,
    pub defaults: Vec<(Tool, u32)>,
}
pub(crate) struct Dialog {
    catalogue: Catalogue,
    view: Value,
    current: u32,
    /// The view's as it opened.
    own: u32,
    layer: u32,
    search: String,
    tree: bool,
    sort: i8,
    folder: String,
    edit: Option<(Field, bool)>,
    error: Option<String>,
}
pub(crate) fn label(m: &Model, key: u32) -> String {
    m.project_layers.catalogue.combinations.get(&key).map(|c| title(c).to_string()).unwrap_or_default()
}
/// What a combination is called: a view's own switches have no name.
pub(crate) fn title(c: &Combination) -> &str {
    if c.custom { t(msg!("Custom (this view)")) } else { t(&c.name) }
}

impl BimApp {
    pub(crate) fn layer_view(&self) -> Option<Value> {
        match self.sheet {
            Sheet::Paper(id) | Sheet::Table(id) => Some(json!(id)),
            Sheet::Schedule(_) => self.layer_id().map(|id| json!(id)),
            Sheet::Plan(id) | Sheet::Ceiling(id) => Some(json!(id)),
            _ => self.graphic_view(),
        }
    }
    pub(crate) fn layer_id(&self) -> Option<Id> {
        match self.sheet {
            Sheet::Paper(id) | Sheet::Table(id) | Sheet::Plan(id) | Sheet::Ceiling(id) | Sheet::Section(id) => Some(id),
            Sheet::Schedule(category) => openarchistudio_core::schedule::standard(&self.session.model, category).0,
            Sheet::View3D => self.active_3d().or_else(|| self.session.model.default_3d()),
            _ => None,
        }
    }
    pub(crate) fn tool_layer(&self) -> Option<u32> {
        if matches!(self.tool, Tool::Modify | Tool::Window | Tool::Door) {
            return None;
        }
        self.ac
            .layers
            .defaults
            .iter()
            .find(|(k, _)| *k == self.tool)
            .map(|(_, v)| *v)
            .filter(|key| self.session.model.project_layers.catalogue.layers.contains_key(key))
    }
    pub(crate) fn open_layers(&mut self, view: Value) {
        let m = &self.session.model;
        let id = view.as_u64().or_else(|| m.default_3d());
        let current = id.map_or(0, |i| m.layer_combination(i));
        let layer = self
            .selection
            .first()
            .map(|id| m.project_layer(*id))
            .or_else(|| self.tool_layer())
            .unwrap_or_else(|| m.project_layers.catalogue.standard(1));
        self.ac.layers.dialog = Some(Dialog {
            catalogue: m.project_layers.catalogue.clone(),
            view,
            current,
            own: current,
            layer,
            folder: String::new(),
            edit: None,
            search: String::new(),
            tree: true,
            sort: 0,
            error: None,
        });
    }
    pub(crate) fn layer_settings(&mut self) {
        if let Some(view) = self.layer_view() {
            self.open_layers(view);
        }
    }
    pub(crate) fn story_selector(&mut self, ui: &mut Ui) {
        use openarchistudio_core::project_layers::Stories;
        let m = Arc::clone(&self.session.model);
        let Some(&first) = self.selection.first() else { return };
        let view = self.layer_id();
        if self.selection.iter().any(|&id| m.plan_home(id, view).is_none()) {
            return;
        }
        let current = m.plan_stories(first);
        let shared = self.selection.iter().all(|&id| m.plan_stories(id) == current);
        let choices = crate::objects::story_options();
        let detailed = self.selection.iter().all(|&id| {
            matches!(
                m.elements.get(id),
                Some(
                    Element::Component(_)
                        | Element::Door(_)
                        | Element::Window(_)
                        | Element::Floor(_)
                        | Element::Grid(_)
                        | Element::RefPlane(_)
                )
            )
        });
        let label = if shared {
            choices.iter().find(|(k, _)| *k == current).map(|(_, n)| t(n)).unwrap_or_default().to_string()
        } else {
            "—".to_string()
        };
        let mut next = None;
        ui.separator();
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.;
            ui.spacing_mut().interact_size.y = 22.;
            ui.small(t(msg!("Show on stories")));
            crate::dropdown::sized(ui, "show-on-stories", 187.)
                .selected_text(&label)
                .show_ui(ui, |ui| {
                    for (story, name) in choices {
                        if (detailed || matches!(story, Stories::Home | Stories::Relevant))
                            && ui.selectable_label(shared && current == story, t(name)).clicked()
                        {
                            next = Some(story);
                        }
                    }
                })
                .response
                .on_hover_text(label);
        });
        if let Some(stories) = next.filter(|s| !shared || *s != current) {
            let mut args = json!({"ids":self.selection,"symbol":{"stories":stories}});
            if let Some(v) = self.layer_view() {
                args["view"] = v;
            }
            self.run("layers", args);
            self.keep_visible_selection();
        }
        if self.selection.iter().all(|&id| m.elements.get(id).is_some_and(Element::has_projection_limit)) {
            let projects = |id| m.plan_symbol(id).is_some_and(|s| s.absolute_limit);
            let mut set = self.selection.iter().copied().all(projects);
            let mixed = !set && self.selection.iter().copied().any(projects);
            if ui.add(egui::Checkbox::new(&mut set, t(msg!("Absolute display limit"))).indeterminate(mixed)).changed() {
                let mut args = json!({"ids":self.selection,"symbol":{"absolute_limit":set}});
                if let Some(view) = self.layer_view() {
                    args["view"] = view;
                }
                self.run("layers", args);
                self.keep_visible_selection();
            }
        }
        use openarchistudio_core::project_layers::Representation as R;
        if self.selection.iter().all(|&id| matches!(m.elements.get(id), Some(Element::Shell(_)))) {
            let choices = [(R::Projected, "projected", msg!("Projected")), (R::Outlines, "outlines", msg!("Outlines only"))];
            self.plan_display(ui, &m, &choices);
        }
        if self.selection.iter().all(|&id| m.morph(id).is_some()) {
            let choices = [
                (R::ProjectedOverhead, "projected_overhead", msg!("Projected with overhead")),
                (R::Projected, "projected", msg!("Projected")),
                (R::Cut, "cut", msg!("Cut only")),
                (R::Outlines, "outlines", msg!("Outlines only")),
                (R::Overhead, "overhead", msg!("Overhead all")),
            ];
            self.plan_display(ui, &m, &choices);
        }
    }

    /// How a plan shows the elements picked, one of `choices`: what it is, its word in `layers` and its label. Another a shell or a
    /// morph may have shows as the first.
    fn plan_display(
        &mut self,
        ui: &mut Ui,
        m: &Model,
        choices: &[(openarchistudio_core::project_layers::Representation, &'static str, &'static str)],
    ) {
        let of = |id: &Id| {
            let shown = m.plan_symbol(*id).map(|s| s.display);
            choices.iter().position(|(kind, ..)| Some(*kind) == shown).unwrap_or(0)
        };
        let first = self.selection.first().map(of);
        let now = first.filter(|_| self.selection.iter().all(|id| Some(of(id)) == first));
        let label = now.and_then(|i| choices.get(i)).map_or("—", |(.., name)| t(name));
        let mut next = None;
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.;
            ui.spacing_mut().interact_size.y = 22.;
            let name = ui.small(t(msg!("Floor plan display"))).id;
            let shown = crate::dropdown::sized(ui, "plan-display", 187.).selected_text(label).show_ui(ui, |ui| {
                for (i, (_, key, name)) in choices.iter().enumerate() {
                    if ui.selectable_label(now == Some(i), t(name)).clicked() && now != Some(i) {
                        next = Some(*key);
                    }
                }
            });
            shown.response.labelled_by(name);
        });
        if let Some(display) = next {
            self.run("layers", json!({"ids": self.selection, "symbol": {"display": display}}));
        }
    }

    pub(crate) fn layer_selector(&mut self, ui: &mut Ui) {
        let Some(view) = self.layer_view() else { return };
        let m = Arc::clone(&self.session.model);
        let empty = self.selection.is_empty();
        let inherited = !empty && self.selection.iter().any(|id| m.layer_owner(*id) != *id);
        if empty && matches!(self.tool, Tool::Modify | Tool::Window | Tool::Door) {
            if matches!(self.sheet, Sheet::Paper(_)) {
                self.combination_picker(ui, view, 148.);
            } else if self.tool != Tool::Modify {
                ui.weak(t(msg!("Layer of host wall")));
            }
            return;
        }
        if !self.selection.iter().all(|id| m.elements.get(*id).is_some_and(assignable)) {
            return;
        }
        let mut current = self
            .selection
            .first()
            .map(|id| m.project_layer(*id))
            .filter(|&l| self.selection.iter().all(|&id| m.project_layer(id) == l))
            .or_else(|| empty.then(|| self.tool_layer()).flatten());
        let before = current;
        ui.add_enabled_ui(!inherited, |ui| self.layer_field_width(ui, &mut current, empty, if empty { 221. } else { 270. }))
            .response
            .on_hover_text(t(if inherited { msg!("Layer of host wall") } else { msg!("Layer") }));
        if before == current {
            return;
        }
        if empty {
            self.set_tool_layer(current);
        } else if let Some(k) = current {
            self.run("layers", json!({"view":view,"ids":self.selection,"layer":k}));
            self.keep_visible_selection();
        }
    }
    pub(crate) fn set_tool_layer(&mut self, current: Option<u32>) {
        self.ac.layers.defaults.retain(|(k, _)| *k != self.tool);
        if let Some(k) = current {
            self.ac.layers.defaults.push((self.tool.clone(), k));
        }
    }
    pub(crate) fn push_layer_change(&self, id: Id, layer: Option<u32>, commands: &mut Vec<(&str, Value)>) {
        if let Some(layer) = layer
            && layer != self.session.model.project_layer(id)
            && let Some(view) = self.layer_view()
        {
            commands.push(("layers", json!({"view":view,"ids":[id],"layer":layer})));
        }
    }
    pub(crate) fn keep_visible_selection(&mut self) {
        if let Some(view) = self.layer_id() {
            let m = &self.session.model;
            let look = openarchistudio_core::graphics::Look::of(m, view);
            self.selection.retain(|id| m.layer_visible(view, *id) && look.shows(*id));
        }
    }
    pub(crate) fn combination_picker(&mut self, ui: &mut Ui, view: Value, width: f32) {
        let m = Arc::clone(&self.session.model);
        let id = view.as_u64().or_else(|| m.default_3d());
        let mut key = id.map_or(0, |v| m.layer_combination(v));
        let old = key;
        let (r, response) = ui.allocate_exact_size(vec2(21., 21.), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t(msg!("Layers"))));
        let p = ui.painter();
        for n in (0..3).rev() {
            let c = r.center() + vec2(0., n as f32 * 3.5 - 3.);
            let pts = [vec2(-8., 0.), vec2(0., -4.), vec2(8., 0.), vec2(0., 4.)].map(|d| c + d);
            p.add(egui::Shape::convex_polygon(pts.to_vec(), ui.visuals().panel_fill, Stroke::new(1.1, ui.visuals().text_color())));
        }
        if response.on_hover_text(format!("{}  Ctrl+L", t(msg!("Layers")))).clicked() {
            self.open_layers(view.clone());
        }
        let current = label(&m, key);
        let button = ui.add_sized(vec2(width, 22.), egui::Button::new("")).on_hover_text(&current);
        button.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, t(msg!("Layer Combination"))));
        let r = button.rect;
        let ink = ui.visuals().text_color();
        crate::archicad::clipped_label(
            ui,
            r.with_min_x(r.left() + 6.).with_max_x(r.right() - 20.),
            &current,
            FontId::proportional(13.),
            ink,
        );
        let a = r.right_center() - vec2(10., 0.);
        ui.painter().add(egui::Shape::convex_polygon(vec![a + vec2(-4., -2.), a + vec2(4., -2.), a + vec2(0., 3.)], ink, Stroke::NONE));
        let screen = ui.ctx().content_rect();
        let height = (button.rect.top() - screen.top()).max(screen.bottom() - button.rect.bottom());
        let room = (height - 56.).clamp(72., 760.);
        let width = (screen.width() - 36.).clamp(120., 420.);
        let first = button.clicked();
        egui::Popup::menu(&button).width(width).show(|ui| {
            ui.set_width(width);
            ui.style_mut().spacing.scroll = egui::style::ScrollStyle::solid();
            let mut list = m.project_layers.catalogue.choices(old).collect::<Vec<_>>();
            list.sort_by(|(a, x), (b, y)| {
                (*a != 0).cmp(&(*b != 0)).then_with(|| openarchistudio_core::browser::numbered_name_cmp(&x.name, &y.name))
            });
            ScrollArea::vertical()
                .id_salt("layer-combinations")
                .max_height(room)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (k, c) in list {
                        let selected = k == old;
                        let name = title(c);
                        let row = ui.add_sized(vec2(ui.available_width(), 26.), egui::Button::selectable(selected, ""));
                        row.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, selected, name));
                        let r = row.rect;
                        if ui.is_rect_visible(r) {
                            if selected {
                                let pt = r.left_center() + vec2(13., 0.);
                                ui.painter().add(egui::Shape::line(
                                    vec![pt + vec2(-5., 0.), pt + vec2(-1., 4.), pt + vec2(5., -5.)],
                                    Stroke::new(2., ink),
                                ));
                            }
                            crate::archicad::clipped_label(
                                ui,
                                r.with_min_x(r.left() + 28.).with_max_x(r.right() - 6.),
                                name,
                                FontId::proportional(14.),
                                ink,
                            );
                        }
                        if selected && first {
                            row.scroll_to_me(Some(egui::Align::Center));
                        }
                        if row.on_hover_text(name).clicked() {
                            key = k;
                            ui.close();
                        }
                    }
                });
            ui.separator();
            if ui.button(t(msg!("Layer Settings…"))).clicked() {
                self.open_layers(view.clone());
                ui.close();
            }
        });
        if key != old {
            self.run("layers", json!({"view":view,"combination":key}));
            self.keep_visible_selection();
        }
    }
    pub(crate) fn layers_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.ac.layers.dialog.take() else { return };
        let m = Arc::clone(&self.session.model);
        let layout = d.view.as_u64().is_some_and(|id| m.sheet(id).is_some());
        let title = if layout { msg!("Layers (Layout Book)") } else { msg!("Layers (Model Views)") };
        let (mut ok, mut cancel) = (false, false);
        let response = popup::Modal::new(UiId::new("layer-settings"), t(title)).width(936.).show(ctx, |ui| {
            popup::body(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(351.);
                        ui.strong(t(msg!("Layer Combinations")));
                        ui.label(format!("{} · {}", t(msg!("Layer")), t(&d.catalogue.layers[&d.layer].name)));
                        controls::well().show(ui, |ui| {
                            ui.set_width(345.);
                            ui.spacing_mut().item_spacing = vec2(2., 0.);
                            ui.horizontal(|ui| {
                                header(ui, t("Name"), 213.);
                                header(ui, t(msg!("State")), 68.);
                                header(ui, t(msg!("Group")), 49.);
                            });
                            ui.separator();
                            ScrollArea::vertical().id_salt("combinations").auto_shrink([false, false]).max_height(421.).show(ui, |ui| {
                                let own = d.own;
                                for (&key, c) in d.catalogue.combinations.iter_mut().filter(|(k, c)| !c.custom || **k == own) {
                                    layer_row(ui, 341., key == d.current, |ui| {
                                        if cell(ui, self::title(c), 213.) {
                                            d.current = key;
                                            d.edit = None;
                                            d.error = None;
                                        }
                                        switches(ui, c, d.layer, key != 0);
                                    });
                                }
                            });
                        });
                        ui.horizontal(|ui| {
                            if action(ui, Icon::LayerStack, msg!("New combination"), true, true) {
                                let mut c = d.catalogue.combinations[&d.current].clone();
                                let key = next(d.catalogue.combinations.keys());
                                (c.name, c.custom) = (format!("{} {key}", t(msg!("Combination"))), false);
                                d.catalogue.combinations.insert(key, c);
                                d.current = key;
                                d.edit = Some((Field::Combination, true));
                                d.error = None;
                            }
                            if action(ui, Icon::Edit, "Rename", d.current != 0 && !d.catalogue.combinations[&d.current].custom, false) {
                                d.edit = Some((Field::Combination, true));
                            }
                            if action(ui, Icon::Close, "Delete", d.current != 0, false) {
                                d.catalogue.combinations.remove(&d.current);
                                d.current = 0;
                                d.edit = None;
                            }
                        });
                        edit_name(ui, &mut d, Field::Combination);
                    });
                    controls::divider(ui, 496.);
                    ui.vertical(|ui| {
                        ui.set_width(533.);
                        ui.strong(t(msg!("Layers")));
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.;
                            controls::search(ui, &mut d.search, msg!("Search layers"), 451.);
                            if controls::tool(ui, Icon::LibraryFolder, "Folder", d.tree) {
                                d.tree = true;
                            }
                            if controls::tool(ui, Icon::DetailList, msg!("List"), !d.tree) {
                                d.tree = false;
                                d.folder.clear();
                            }
                        });
                        if d.tree {
                            controls::well().show(ui, |ui| {
                                ui.set_width(527.);
                                ui.spacing_mut().item_spacing.y = 0.;
                                ScrollArea::vertical().id_salt("layer-folders").auto_shrink([false, false]).max_height(102.).show(
                                    ui,
                                    |ui| {
                                        if crate::objects::folder_row(ui, t(msg!("All folders")), d.folder.is_empty(), 470.) {
                                            d.folder.clear();
                                        }
                                        let mut folders = BTreeMap::new();
                                        for l in d.catalogue.layers.values().filter(|l| !l.folder.is_empty()) {
                                            *folders.entry(l.folder.as_str()).or_insert(0usize) += 1;
                                        }
                                        ui.indent("layer-subfolders", |ui| {
                                            for (name, count) in folders {
                                                if crate::objects::folder_row(
                                                    ui,
                                                    &format!("{}  ({count})", t(name)),
                                                    d.folder == name,
                                                    438.,
                                                ) {
                                                    d.folder = name.into();
                                                }
                                            }
                                        });
                                    },
                                );
                            });
                        }
                        controls::well().show(ui, |ui| {
                            ui.set_width(527.);
                            ui.spacing_mut().item_spacing = vec2(2., 0.);
                            ui.horizontal(|ui| {
                                header(ui, "", 24.);
                                if cell(ui, t("Name"), 225.) {
                                    d.sort = if d.sort == 1 { -1 } else { 1 };
                                }
                                if cell(ui, t("Folder"), 131.) {
                                    d.sort = if d.sort == 2 { -2 } else { 2 };
                                }
                                let a = pos2(ui.min_rect().left() + if d.sort.abs() == 2 { 360. } else { 228. }, ui.min_rect().center().y);
                                if d.sort != 0 {
                                    let sign = if d.sort > 0 { 1. } else { -1. };
                                    ui.painter().line(
                                        vec![a + vec2(-4., 2. * sign), a - vec2(0., 2. * sign), a + vec2(4., 2. * sign)],
                                        Stroke::new(1.2, pal().text),
                                    );
                                }
                                header(ui, t(msg!("State")), 68.);
                                header(ui, t(msg!("Group")), 49.);
                            });
                            ui.separator();
                            let mut draft = d.catalogue.combinations[&d.current].clone();
                            let c = &mut draft;
                            let q = d.search.to_lowercase();
                            ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .max_height(if d.tree { 282. } else { 394. })
                                .id_salt(("project-layers", &d.folder, &q))
                                .show(ui, |ui| {
                                    let mut rows = d
                                        .catalogue
                                        .layers
                                        .iter()
                                        .filter(|(_, l)| {
                                            (!d.tree || d.folder.is_empty() || d.folder == l.folder)
                                                && (q.is_empty()
                                                    || [t(&l.name), t(&l.folder), &l.name].iter().any(|s| s.to_lowercase().contains(&q)))
                                        })
                                        .collect::<Vec<_>>();
                                    if d.sort != 0 {
                                        rows.sort_by_cached_key(|(_, l)| {
                                            if d.sort.abs() == 2 {
                                                (t(&l.folder).to_lowercase(), t(&l.name).to_lowercase())
                                            } else {
                                                (String::new(), t(&l.name).to_lowercase())
                                            }
                                        });
                                        if d.sort < 0 {
                                            rows.reverse();
                                        }
                                    }
                                    if rows.is_empty() {
                                        ui.weak(t(msg!("No matching layers")));
                                    }
                                    for (&key, l) in rows {
                                        layer_row(ui, 521., key == d.layer, |ui| {
                                            let (r, icon) = ui.allocate_exact_size(vec2(24., 22.), Sense::click());
                                            controls::picture(ui, Icon::LayerStack, r.center(), 15., ui.visuals().text_color());
                                            let name = cell(ui, t(&l.name), 225.);
                                            let folder = cell(ui, t(&l.folder), 131.);
                                            if icon.clicked() || name || folder {
                                                d.layer = key;
                                                d.edit = None;
                                                d.error = None;
                                            }
                                            switches(ui, c, key, true);
                                        });
                                    }
                                });

                            if draft != d.catalogue.combinations[&d.current] {
                                if d.current == 0 && !(draft.hidden.is_empty() && draft.locked.is_empty() && draft.wireframe.is_empty()) {
                                    d.current = next(d.catalogue.combinations.keys());
                                    draft.name = format!("{} {}", t(msg!("Combination")), d.current);
                                }
                                d.catalogue.combinations.insert(d.current, draft);
                            }
                        });
                        ui.horizontal(|ui| {
                            if action(ui, Icon::LayerStack, msg!("New layer"), true, true) {
                                let id = next(d.catalogue.layers.keys());
                                d.catalogue
                                    .layers
                                    .insert(id, Layer { name: format!("{} {id}", t(msg!("Layer"))), folder: d.folder.clone() });
                                d.layer = id;
                                d.search.clear();
                                d.error = None;
                                d.edit = Some((Field::Layer, true));
                            }
                            if action(ui, Icon::Copy, msg!("Create from selected layer"), true, false) {
                                let key = next(d.catalogue.layers.keys());
                                let mut copy = d.catalogue.layers[&d.layer].clone();
                                let base = copy.name.clone();
                                let names: std::collections::BTreeSet<_> =
                                    d.catalogue.layers.values().map(|l| l.name.trim().to_lowercase()).collect();
                                for i in 1..=names.len() + 1 {
                                    copy.name = format!("{base} ({i})");
                                    if !names.contains(&copy.name.to_lowercase()) {
                                        break;
                                    }
                                }
                                d.folder = copy.folder.clone();
                                d.catalogue.layers.insert(key, copy);
                                for combo in d.catalogue.combinations.values_mut() {
                                    combo.set_intersection_group(key, combo.intersection_group(d.layer));
                                    for states in [&mut combo.hidden, &mut combo.locked, &mut combo.wireframe] {
                                        if states.contains(&d.layer) {
                                            states.insert(key);
                                        }
                                    }
                                }
                                d.layer = key;
                                d.search.clear();
                                d.error = None;
                                d.edit = Some((Field::Layer, true));
                            }
                            if action(ui, Icon::LibraryFolder, msg!("Move to folder"), d.layer != 0, false) {
                                d.tree = true;
                                d.folder.clear();
                                d.search.clear();
                                d.edit = Some((Field::Folder, true));
                            }
                            if action(ui, Icon::Edit, "Rename", d.layer != 0, false) {
                                d.edit = Some((Field::Layer, true));
                            }
                            if action(ui, Icon::Close, "Delete", d.layer > 11, false) {
                                d.edit = None;
                                if m.project_layers.members.values().any(|k| *k == d.layer) {
                                    d.error = Some(t(msg!("Layer is in use")).to_string());
                                } else {
                                    d.catalogue.layers.remove(&d.layer);
                                    for c in d.catalogue.combinations.values_mut() {
                                        c.hidden.remove(&d.layer);
                                        c.locked.remove(&d.layer);
                                        c.wireframe.remove(&d.layer);
                                        c.intersection_groups.remove(&d.layer);
                                    }
                                    d.layer = 0;
                                    d.folder.clear();
                                }
                            }
                            ui.separator();
                            for (action_label, hide) in [(msg!("Show all"), false), (msg!("Hide all"), true)] {
                                if action(ui, if hide { Icon::EyeClosed } else { Icon::EyeOpen }, action_label, d.current != 0, false) {
                                    let Some(c) = d.catalogue.combinations.get_mut(&d.current) else { continue };
                                    c.hidden.clear();
                                    if hide {
                                        c.hidden.extend(d.catalogue.layers.keys().copied().filter(|k| *k != 0));
                                    }
                                }
                            }
                        });
                        edit_name(ui, &mut d, Field::Layer);
                        edit_name(ui, &mut d, Field::Folder);
                    });
                });
                if let Some(err) = d.error.as_ref() {
                    ui.colored_label(pal().error, err);
                }
                ui.weak(t(if layout {
                    msg!("Layout layers affect all sheets. Each drawing uses its source view.")
                } else {
                    msg!("Changing a combination updates all views and drawings that use it.")
                }));
            });
            popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ok = ui.add_sized([90., 24.], egui::Button::new(t("OK"))).clicked();
                    cancel = ui.add_sized([90., 24.], egui::Button::new(t("Cancel"))).clicked();
                });
            });
        });
        if cancel || response.should_close() {
            return;
        }
        if ok {
            let p = json!({"view":d.view,"combination":d.current,"catalogue":d.catalogue});
            match self.exec("layers", &p) {
                Ok(_) => {
                    self.keep_visible_selection();
                    return;
                }
                Err(e) => d.error = Some(e),
            }
        }
        self.ac.layers.dialog = Some(d);
    }
}
#[derive(Copy, Clone, PartialEq)]
enum Field {
    Layer,
    Combination,
    Folder,
}

fn action(ui: &mut Ui, icon: Icon, label: &str, enabled: bool, create: bool) -> bool {
    let width = if create { 107. } else { 41. };
    let (r, response) = ui.allocate_exact_size(vec2(width, 24.), if enabled { Sense::click() } else { Sense::hover() });
    let shade = if enabled && response.hovered() { controls::selected(ui) } else { pal().surface };
    ui.painter().rect(r, 2., shade, Stroke::new(1., pal().border.gamma_multiply(0.7)), StrokeKind::Inside);
    let ink = if !enabled {
        pal().muted.gamma_multiply(0.48)
    } else if icon == Icon::Close {
        pal().error
    } else {
        pal().text
    };
    if create {
        let c = r.left_center() + vec2(16., 0.);
        let pen = Stroke::new(1.35, controls::blue(ui));
        ui.painter().circle_stroke(c, 6.4, pen);
        for d in [vec2(3.8, 0.), vec2(0., 3.8)] {
            ui.painter().line_segment([c - d, c + d], pen);
        }
        ui.painter().text(c + vec2(13., 0.), Align2::LEFT_CENTER, t(msg!("Create…")), egui::FontId::proportional(12.), ink);
    } else {
        controls::picture(ui, icon, r.center(), 16., ink);
    }
    enabled && response.on_hover_text(t(label)).clicked()
}

fn edit_name(ui: &mut Ui, d: &mut Dialog, field: Field) {
    if !d.edit.is_some_and(|(f, _)| f == field) {
        return;
    }
    let fresh = d.edit == Some((field, true));
    d.edit = Some((field, false));
    let mut done = false;
    ui.horizontal(|ui| {
        let name = match field {
            Field::Combination => d.catalogue.combinations.get_mut(&d.current).map(|c| &mut c.name),
            Field::Layer => d.catalogue.layers.get_mut(&d.layer).map(|l| &mut l.name),
            Field::Folder => d.catalogue.layers.get_mut(&d.layer).map(|l| &mut l.folder),
        };
        let Some(name) = name else {
            done = true;
            return;
        };
        ui.label(t(if field == Field::Folder { "Folder" } else { "Name" }));
        let mut text = t(name).to_owned();
        let mut output = TextEdit::singleline(&mut text).desired_width(if field == Field::Combination { 164. } else { 283. }).show(ui);
        if fresh {
            output.response.request_focus();
            output.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(text.chars().count()),
            )));
            output.state.store(ui.ctx(), output.response.id);
        }
        if output.response.changed() {
            *name = text;
        }
        done = output.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if field == Field::Folder {
            let folders = d
                .catalogue
                .layers
                .values()
                .filter(|l| !l.folder.is_empty())
                .map(|l| l.folder.clone())
                .collect::<std::collections::BTreeSet<_>>();
            ui.menu_button(t(msg!("Folders")), |ui| {
                for value in std::iter::once(String::new()).chain(folders) {
                    if ui.button(if value.is_empty() { t(msg!("No folder")) } else { t(&value) }).clicked() {
                        if let Some(layer) = d.catalogue.layers.get_mut(&d.layer) {
                            layer.folder = value;
                        }
                        done = true;
                        ui.close();
                    }
                }
            });
        }
        done |= controls::tool(ui, Icon::Check, "OK", false);
    });
    if done {
        d.edit = None;
    }
}
fn next<'a>(ids: impl Iterator<Item = &'a u32>) -> u32 {
    ids.copied().max().unwrap_or_default().saturating_add(1)
}
fn switches(ui: &mut Ui, c: &mut openarchistudio_core::project_layers::Combination, key: u32, enabled: bool) {
    ui.add_enabled_ui(enabled && key != 0, |ui| {
        for (set, lock) in [(&mut c.hidden, false), (&mut c.locked, true)] {
            let on = set.contains(&key);
            let (r, response) = ui.allocate_exact_size(vec2(22., 20.), Sense::click());
            let icon = match (lock, on) {
                (true, true) => Icon::LayerLocked,
                (true, false) => Icon::LayerUnlocked,
                (false, true) => Icon::EyeClosed,
                (false, false) => Icon::EyeOpen,
            };
            let ink = ui.visuals().text_color();
            if response.hovered() {
                ui.painter().rect_filled(r, 1., ink.gamma_multiply(0.18));
            }
            controls::picture(ui, icon, r.center(), 17., ink);
            if response
                .on_hover_text(t(match (lock, on) {
                    (true, true) => "Unlock",
                    (true, false) => "Lock",
                    (false, true) => "Show",
                    _ => "Hide",
                }))
                .clicked()
                && !set.remove(&key)
            {
                set.insert(key);
            }
        }
        let wire = c.wireframe.contains(&key);
        let (r, response) = ui.allocate_exact_size(vec2(22., 20.), Sense::click());
        let ink = ui.visuals().text_color();
        if response.hovered() {
            ui.painter().rect_filled(r, 1., ink.gamma_multiply(0.18));
        }
        if wire {
            let at = r.center();
            let corners = [vec2(-7., -4.), vec2(3., -4.), vec2(3., 6.), vec2(-7., 6.)];
            for i in 0..4 {
                let (a, b) = (at + corners[i], at + corners[(i + 1) % 4]);
                let d = vec2(4., -3.);
                for segment in [[a, b], [a + d, b + d], [a, a + d]] {
                    ui.painter().line_segment(segment, Stroke::new(1., ink));
                }
            }
        } else {
            controls::picture(ui, Icon::View3D, r.center(), 17., ink);
        }
        if response.on_hover_text(t(if wire { "Shaded" } else { "Wireframe" })).clicked() && !c.wireframe.remove(&key) {
            c.wireframe.insert(key);
        }
        // The row tint is for the transparent cells. The number field
        // has its own background in both themes.
        ui.visuals_mut().override_text_color = None;
        let mut group = c.intersection_group(key);
        ui.spacing_mut().interact_size.x = 39.;
        if ui
            .add(egui::DragValue::new(&mut group).speed(0.1))
            .on_hover_text(t(msg!("Intersection group (0 disables wall joins)")))
            .changed()
        {
            c.set_intersection_group(key, group);
        }
    });
}

// Paint a single row background behind the entire selection, including its
// status columns. The icon buttons keep their own hit targets.
fn layer_row(ui: &mut Ui, width: f32, active: bool, body: impl FnOnce(&mut Ui)) {
    let r = Rect::from_min_size(ui.cursor().min, vec2(width, 22.));
    let selected = active.then(|| crate::objects::controls::blue(ui));
    if let Some(fill) = selected.or_else(|| ui.rect_contains_pointer(r).then(|| crate::objects::controls::selected(ui))) {
        ui.painter().rect_filled(r, 0., fill);
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.;
        if active {
            ui.visuals_mut().override_text_color = Some(Color32::WHITE);
        }
        body(ui);
    });
}
fn cell(ui: &mut Ui, label: &str, w: f32) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(w, 22.), Sense::click());
    ui.painter_at(r).text(
        r.left_center() + vec2(4., 0.),
        Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.),
        ui.visuals().text_color(),
    );
    response.on_hover_text(label).clicked()
}
fn header(ui: &mut Ui, label: &str, w: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(w, 20.), Sense::hover());
    let p = ui.painter_at(r);
    p.text(r.left_center() + vec2(4., 0.), Align2::LEFT_CENTER, label, egui::FontId::proportional(12.), pal().text);
    p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1., pal().border.gamma_multiply(0.6)));
}
