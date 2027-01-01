//! Archicad-style workspace. Menus and toolbox share the desktop's actions, options and palettes.

use super::*;

/// A tool's icon, its label and what it starts.
type ToolButton = (Icon, &'static str, Tool);
mod actions;
mod multiply;
mod transform;

/// Whether `tool` makes something new and no point of it is down yet.
pub(crate) fn waits_for_its_first_point(tool: &Tool) -> bool {
    match tool {
        Tool::Wall(p)
        | Tool::Stair(p)
        | Tool::Ramp(p)
        | Tool::Railing(p)
        | Tool::ExtrusionRoof(p)
        | Tool::Shell(p)
        | Tool::Morph(p)
        | Tool::Mass(p)
        | Tool::DetailLine(p)
        | Tool::SketchLine(p) => p.is_empty(),
        Tool::Dimension(_, p) | Tool::Angular(p) | Tool::Round(_, p) => p.is_empty(),
        Tool::Grid(p)
        | Tool::RoomSeparator(p)
        | Tool::ReferencePlane(p)
        | Tool::Section(p)
        | Tool::DetailView(p)
        | Tool::Camera(p)
        | Tool::Shaft(p)
        | Tool::ScopeBox(p)
        | Tool::RepeatingDetail(p)
        | Tool::SpotCoordinate(p)
        | Tool::Measure(p)
        | Tool::Run(_, p) => p.is_none(),
        Tool::Door
        | Tool::Window
        | Tool::Room
        | Tool::Column
        | Tool::Stand(_)
        | Tool::Component
        | Tool::Fixture(_)
        | Tool::Text
        | Tool::Tag
        | Tool::Spot
        | Tool::SpotSlope
        | Tool::NorthArrow
        | Tool::Elevation
        | Tool::DetailGroup
        | Tool::ModelGroup
        | Tool::Dormer
        | Tool::Roof
        | Tool::Floor
        | Tool::Ceiling => true,
        _ => false,
    }
}

#[derive(Default)]
pub(crate) struct Workspace {
    pub info_expanded: bool,
    pub opening_anchor: crate::info_box::Anchor,
    pub slab_bottom: bool,
    pub draft: crate::project_templates::Draft,
    pub entered: bool,
    pub map_visible: bool,
    pub marquee: bool,
    pub nodes_only: bool,
    pub xy: bool,
    /// The other coordinate pair can take focus without changing a locked
    /// vector. Convert only on the first edit, never on a round trip by Tab.
    pub tracker_pending: Option<usize>,
    pub no_snaps: bool,
    pub orbit: bool,
    pub story_dialog: bool,
    pub action: Option<actions::Dialog>,
    pub multiply: Option<multiply::Placement>,
    pub multiply_options: multiply::Options,
    pub projection_dialog: bool,
    pub last_tool: Option<Tool>,
    pub selection_corner: Option<(f32, f32)>,
    pub leave_boundary: Option<crate::sketch::AfterBoundary>,
    pub multiple_loops: bool,
    pub wand: crate::wand::Wand,
    pub transfer: crate::transfer::Held,
    pub book: Option<crate::layouts::Dialog>,
    pub guides: crate::canvas::Guides,
    pub gesture: transform::Gesture,
    pub objects: crate::objects::Library,
    pub layers: crate::project_layers::Palette,
    pub stair: Option<crate::stairsettings::Dialog>,
    pub recent: [Option<Sheet>; 3],
}

impl Workspace {
    pub(crate) fn magnet_cursor(ui: &Ui, at: Pos2) {
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("magnet-cursor")));
        let r = Rect::from_center_size(at + vec2(19., 18.), vec2(18., 18.));
        painter.rect_filled(r, 4., pal().surface);
        icons::paint(&painter, Icon::Snaps, r, pal().accent_ink);
    }
}

impl BimApp {
    /// Whether the keys held while selecting are Archicad's: with every set of shortcuts but the empty one, so that changing one
    /// shortcut, which makes the set Custom, does not change what Shift does.
    pub(crate) fn archicad_selection(&self) -> bool {
        self.shortcuts.profile != crate::shortcuts::Profile::Empty
    }

    /// Reserve Space in Modify for picking by surface when Quick Selection is off.
    pub(crate) fn space_selects(&self) -> bool {
        self.archicad_selection() && self.ac.nodes_only && self.tool == Tool::Modify && self.sketch.is_none()
    }

    /// Whether a click with `mods` is the eyedropper's or the syringe's though a tool is in hand, one with no point down yet.
    pub(crate) fn transfers_over_tool(&self, mods: Modifiers) -> bool {
        self.tool != Tool::Modify && self.transfer_keys(mods).is_some()
    }

    pub(crate) fn temporary_magnet(&self, ui: &Ui) -> bool {
        let alone = self.space_selects();
        ui.input(|i| i.key_down(Key::Space) && (i.modifiers == Modifiers::SHIFT || (alone && !i.modifiers.any())))
            && !ui.ctx().egui_wants_keyboard_input()
    }

    pub(crate) fn magnet(&self, ui: &Ui) -> bool {
        !self.ac.nodes_only || self.temporary_magnet(ui)
    }

    /// The keys held as [`BimApp::merge_selection`] reads them (Ctrl adds, Shift takes away). In Archicad's way Shift does both: what
    /// is all selected already is taken away, anything else is added.
    pub(crate) fn selection_keys(&self, found: &[Id], mods: Modifiers) -> Modifiers {
        if !mods.shift || !self.archicad_selection() {
            return mods;
        }
        let selected: std::collections::HashSet<_> = self.selection.iter().collect();
        let all = found.iter().all(|id| selected.contains(id));
        Modifiers { shift: all, command: !all, ..mods }
    }

    /// Whether a click with `mods` selects what is under it though a tool is in hand, as Archicad's Shift+click does. Only before the
    /// tool's first point: after it Shift keeps the drawing square.
    pub(crate) fn selects_over_tool(&self, mods: Modifiers) -> bool {
        mods.shift
            && self.archicad_selection()
            && !self.outline_pending
            && self.sketch.as_ref().is_none_or(crate::sketch::Sketch::waits_for_its_first_line)
            && (self.sketch.is_some() || !matches!(self.tool, Tool::SketchLine(_)))
            && waits_for_its_first_point(&self.tool)
    }

    pub(crate) fn ac_title(&mut self, ui: &mut Ui, view: &str) {
        let room = (ui.available_width() - 3. * titlebar::BUTTON_WIDTH).max(0.);
        let (r, _) = ui.allocate_exact_size(vec2(room, 22.), Sense::hover());
        let p = ui.painter_at(r);
        icons::paint(&p, Icon::Home, Rect::from_center_size(r.left_center() + vec2(8., 0.), vec2(16., 16.)), pal().accent);
        clipped_label(ui, r.with_min_x(r.left() + 23.), &self.window_title(view), FontId::proportional(13.), pal().app_bar_text);
    }

    pub(crate) fn ac_bars(&mut self, ui: &mut Ui) {
        let frame = style::card([true, true, true, false]).inner_margin(Margin::symmetric(5, 2));
        Panel::top("ac-bars").frame(frame).show_separator_line(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.;
            ui.visuals_mut().widgets.inactive.corner_radius = egui::CornerRadius::same(1);
            ui.visuals_mut().widgets.hovered.corner_radius = egui::CornerRadius::same(1);
            ui.visuals_mut().widgets.active.corner_radius = egui::CornerRadius::same(1);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                // Keep the focus border's space even when a menu is idle. A change in the row's
                // height would resize the 3D viewport and discard the owner preselected with Tab.
                let idle = &mut ui.visuals_mut().widgets.inactive;
                idle.weak_bg_fill = egui::Color32::TRANSPARENT;
                idle.bg_stroke.color = egui::Color32::TRANSPARENT;
                let menu = |label: &'static str| {
                    let heading = lang::tc("menu", label);
                    let text = if heading == label { t(label) } else { heading };
                    MenuButton::from_button(egui::Button::new(text))
                };
                let ctx = ui.ctx().clone();
                menu("File").ui(ui, |ui| self.file_menu(ui, &ctx));
                for (title, tab) in [
                    (msg!("menu", "Edit"), Tab::Modify),
                    (msg!("View"), Tab::View),
                    (msg!("Design"), Tab::Architecture),
                    (msg!("menu", "Document"), Tab::Annotate),
                    (msg!("Options"), Tab::Manage),
                    (msg!("Collaborate"), Tab::Collaborate),
                ] {
                    menu(title).ui(ui, |ui| self.ac_menu(ui, tab));
                }
                menu("Window").ui(ui, |ui| {
                    self.palette_switches(ui);
                    self.drawing_manager_menu(ui);
                    ui.separator();
                    for sheet in self.views.clone() {
                        if ui.selectable_label(sheet == self.front, self.view_title(sheet)).clicked() {
                            self.open_sheet(sheet);
                            ui.close();
                        }
                    }
                });
                menu("Tools").ui(ui, |ui| {
                    self.scale_chip(ui);
                    ui.separator();
                    if ui.button(t(if self.editing_tools { "Done" } else { "Edit Tools" })).clicked() {
                        self.edit_tools(!self.editing_tools);
                        ui.close();
                    }
                    if ui.button(t("Keyboard Shortcuts")).clicked() {
                        self.open_shortcuts();
                        ui.close();
                    }
                    for (tab, label, _) in TABS {
                        if !matches!(tab, Tab::Modify | Tab::View | Tab::Architecture | Tab::Annotate | Tab::Manage | Tab::Collaborate) {
                            SubMenuButton::new(t(label)).ui(ui, |ui| self.ac_menu(ui, tab));
                        }
                    }
                    for i in 0..self.plugin_tabs.len() {
                        let tab = Tab::Plugin(i);
                        SubMenuButton::new(ribbon::tab_label(&self.tab_name(tab))).ui(ui, |ui| self.ac_menu(ui, tab));
                    }
                });
                menu(msg!("Help")).ui(ui, |ui| {
                    if ui.button(t("Keyboard Shortcuts")).clicked() {
                        self.open_shortcuts();
                        ui.close();
                    }
                    self.update_menu(ui);
                });
            });
            ui.separator();
            if let Some(sk) = &self.sketch {
                let title = t(sk.title());
                let simple = sk.simple_outline();
                let ready = !sk.lines.is_empty();
                let mut finish = false;
                let mut cancel = false;
                egui::Frame::new().fill(pal().select_fill).inner_margin(Margin::symmetric(6, 3)).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.;
                        ui.strong(title);
                        ui.separator();
                        finish = ui.add_enabled(ready, egui::Button::new(t(msg!("Finish contour · Enter")))).clicked();
                        cancel = ui.button(t(msg!("Cancel · Esc"))).clicked();
                        if simple {
                            ui.checkbox(&mut self.ac.multiple_loops, t(msg!("Multiple contours")))
                                .on_hover_text(t(msg!("Draw openings or separate areas before finishing.")));
                            if !self.ac.multiple_loops {
                                ui.label(t(msg!("Close the outline to create the element.")));
                            }
                        }
                    });
                });
                if cancel {
                    self.cancel_sketch();
                } else if finish {
                    self.finish_sketch();
                }
            }
            ScrollArea::horizontal().id_salt("ac-toolbar").auto_shrink([false, true]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    let ctx = ui.ctx().clone();
                    let editing = self.editing_tools;
                    let armed = self.ac.transfer.armed;
                    let button = |ui: &mut Ui, icon, key: &'static str| {
                        if ribbon::scale_hides(key) || (!editing && ribbon::tool_hidden(key)) {
                            return false;
                        }
                        let r = icon_button(ui, icon, key);
                        if matches!(
                            (icon, armed),
                            (Icon::Eyedropper, Some(crate::transfer::Transfer::PickUp))
                                | (Icon::Syringe, Some(crate::transfer::Transfer::Inject))
                        ) {
                            ui.painter().rect_stroke(r.rect, 5., Stroke::new(1.5, pal().accent), StrokeKind::Inside);
                        }
                        if editing {
                            let rect = r.rect;
                            edit_tool(ui, r, rect, key);
                            false
                        } else {
                            r.clicked()
                        }
                    };
                    if button(ui, Icon::Undo, "Undo") {
                        if self.sketch.is_some() {
                            self.unsketch()
                        } else {
                            self.run("undo", json!({}));
                        }
                    }
                    self.steps_list(ui, false);
                    if button(ui, Icon::Redo, "Redo") {
                        self.run("redo", json!({}));
                    }
                    self.steps_list(ui, true);
                    ui.separator();
                    let magnet = self.magnet(ui);
                    if mode_button(ui, Icon::Snaps, msg!("Quick selection · Hold Shift+Space to select by surface"), magnet) {
                        self.ac.nodes_only = !self.ac.nodes_only;
                    }
                    if button(ui, Icon::Settings, "Snaps") {
                        self.show_snaps = true;
                    }
                    if mode_button(ui, Icon::Grid, msg!("Guide Lines"), !self.ac.guides.hidden) {
                        self.ac.guides.hidden = !self.ac.guides.hidden;
                    }
                    let options = dropdown(ui, msg!("Quick snap options"));
                    egui::Popup::menu(&options).show(|ui| {
                        if ui.checkbox(&mut self.snaps.alignment_guides, t("Snap Guides and Points")).changed() {
                            self.canvas.guides_reset();
                        }
                        ui.checkbox(&mut self.snaps.mark_on_hover, t("Mark references on hover"));
                        ui.checkbox(&mut self.snaps.endpoint, t("Endpoint"));
                        ui.checkbox(&mut self.snaps.midpoint, t("Midpoint"));
                        ui.checkbox(&mut self.snaps.intersection, t("Intersection"));
                        ui.checkbox(&mut self.snaps.centre, t("Centre"));
                        if ui.button(t(msg!("Remove All Guide Lines"))).clicked() {
                            if let Some(key) = self.plan_key() {
                                self.ac.guides.clear(key);
                            }
                            ui.close();
                        }
                    });
                    ui.separator();
                    if button(ui, Icon::ZoomIn, "Zoom In") {
                        self.zoom_view(1.25);
                    }
                    if button(ui, Icon::ZoomOut, "Zoom Out") {
                        self.zoom_view(0.8);
                    }
                    ui.separator();
                    if button(ui, Icon::Home, "Home") {
                        self.toggle_home();
                    }
                    if button(ui, Icon::Open, "Open") {
                        self.guard(Pending::Open, &ctx);
                    }
                    if button(ui, Icon::Save, "Save") {
                        self.save(&ctx, None);
                    }
                    ui.separator();
                    for (icon, label) in [
                        (Icon::Fit, "Zoom to Fit"),
                        (Icon::Measure, "Measure"),
                        (Icon::Align, "Align"),
                        (Icon::Move, "Move"),
                        (Icon::Copy, "Copy"),
                        (Icon::Rotate, "Rotate"),
                        (Icon::MirrorDraw, "Mirror Draw Axis"),
                        (Icon::Offset, "Offset"),
                        (Icon::Split, "Split"),
                        (Icon::Eyedropper, "Pick Up Parameters"),
                        (Icon::Syringe, "Inject Parameters"),
                    ] {
                        if button(ui, icon, label) {
                            if label == "Mirror Draw Axis" {
                                self.mirror_copy = false;
                            }
                            if label == "Rotate" {
                                self.rotate_copy = false;
                            }
                            self.execute_shortcut_action(label);
                        }
                    }
                    let sets = dropdown(ui, msg!("Element Transfer Settings"));
                    egui::Popup::menu(&sets).show(|ui| {
                        self.ac.transfer.set_menu(ui, &self.session.model.types.transfer_sets);
                    });
                    ui.separator();
                    if button(ui, Icon::Plan, "Floor Plan") {
                        self.ac_recall(0);
                    }
                    if button(ui, Icon::View3D, "Default 3D View") {
                        self.open_3d(None);
                    }
                    if button(ui, Icon::LayerStack, msg!("Layers")) {
                        self.layer_settings();
                    }
                    if button(ui, Icon::Visibility, "Visibility/Graphics") {
                        self.open_graphics(0);
                    }
                    if button(ui, Icon::Settings, "Settings") {
                        self.settings_page = Some(settings::Page::Interface);
                    }
                    self.agents_toggle(ui);
                    ui.separator();
                    if icon_button(ui, Icon::SelectById, msg!("Find and Select")).clicked() {
                        self.open_find_select();
                    }
                    if icon_button(ui, Icon::Search, "Find").clicked() {
                        self.find = Some(String::new());
                    }
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                let button_height = ui.spacing().interact_size.y;
                let width = (ui.available_width() - ui.spacing().item_spacing.x - 21.).max(1.);
                let expanded = self.ac.info_expanded;
                ui.allocate_ui_with_layout(vec2(width, 50.), egui::Layout::top_down(Align::Min), |ui| {
                    ui.set_min_width(width);
                    // Reserve the two-row controls and the scrollbar even when nothing
                    // is selected. Picking a wall must not resize the section viewport.
                    ui.set_min_height(55.);
                    ui.spacing_mut().interact_size.y = 42.;
                    let scroll_key = if self.note_edit.is_some() {
                        Some("note-edit".to_owned())
                    } else {
                        self.selection.first().and_then(|id| self.session.model.elements.get(*id)).map(|e| e.category().to_owned())
                    };
                    let mut contents = |ui: &mut Ui| {
                        ui.spacing_mut().interact_size.y = button_height;
                        // The live text selection has its own type and formatting.
                        // Keep it in view even after scrolling the object controls.
                        if self.note_edit.is_some() {
                            self.note_options(ui);
                            return;
                        }
                        let model = self.session.model.clone();
                        let scope = self.session.group_scope();
                        let held = openarchistudio_core::groups::held(&model, &self.selection, scope.as_ref()).is_some();
                        let subject = self.subject();
                        let selected = !self.selection.is_empty();
                        if selected {
                            ui.spacing_mut().item_spacing.x = 4.;
                            ui.spacing_mut().interact_size.y = crate::info_box::HEIGHT;
                            self.selection_header(ui, &model, subject, held);
                            self.drawing_info_bar(ui, held);
                        } else if ui
                            .add_enabled(!held, egui::Button::new(t(msg!("Default Settings"))).frame_when_inactive(false))
                            .on_hover_text("Ctrl+T")
                            .clicked()
                        {
                            self.open_element_settings();
                        }
                        let opening = selected
                            && self
                                .selection
                                .iter()
                                .all(|id| matches!(model.elements.get(*id), Some(Element::Door(_) | Element::Window(_))));
                        {
                            ui.separator();
                            ui.add_enabled_ui(!held, |ui| {
                                self.layer_selector(ui);
                                if selected {
                                    self.story_selector(ui);
                                }
                            });
                        }
                        if self.target().is_some() || (self.sketch.is_some() && matches!(self.tool, Tool::SketchPick | Tool::Modify)) {
                            ui.scope(|ui| self.geometry_methods(ui));
                            ui.separator();
                        }
                        if self.tool == Tool::Modify && self.selection.is_empty() && self.note_edit.is_none() {
                            if mode_button(ui, Icon::Modify, msg!("Pointer"), !self.ac.marquee) {
                                self.set_tool(Tool::Modify);
                                self.ac.marquee = false;
                            }
                            if mode_button(ui, Icon::Rectangle, msg!("Marquee"), self.ac.marquee) {
                                self.set_tool(Tool::Modify);
                                self.ac.marquee = true;
                            }
                            ui.separator();
                        }
                        if selected
                            && (!opening || self.selection.len() > 1)
                            && (self.selection.first().is_some_and(|id| model.wall(*id).is_some())
                                || self.flippable().len() == self.selection.len())
                        {
                            ui.add_enabled_ui(!held, |ui| self.selection_geometry(ui, &model));
                        }
                        let text = self.note_strip(ui);
                        let size = if selected {
                            let wide = self
                                .selection
                                .first()
                                .and_then(|id| model.elements.get(*id))
                                .is_some_and(|e| matches!(e, Element::Door(_) | Element::Window(_) | Element::Component(_)));
                            vec2(if wide { 213. } else { 161. }, crate::info_box::HEIGHT)
                        } else {
                            vec2(208., 50.)
                        };
                        if !text {
                            ui.allocate_ui_with_layout(size, egui::Layout::top_down(Align::Min), |ui| {
                                ui.shrink_clip_rect(ui.max_rect());
                                ui.add_enabled_ui(!held, |ui| self.type_selector(ui, &model, subject, selected));
                            });
                        }
                        if self.type_subject().is_some() {
                            if icon_button(ui, Icon::TypeProperties, msg!("Edit type properties")).clicked() {
                                self.edit_type();
                            }
                        } else if icon_button(ui, Icon::Properties, "Properties").clicked() {
                            self.toggle_properties();
                        }
                        ui.separator();
                        if held {
                            ui.disable();
                        }
                        let graphics = selected && !self.drawn_selection(&model).is_empty() && self.graphic_view().is_some();
                        if graphics && !opening {
                            self.selection_graphics(ui);
                        }
                        self.selection_dimensions(ui, &model);
                        if graphics && opening {
                            self.selection_graphics(ui);
                        }
                        self.finish_selector(ui, &model);
                        self.selection_identity(ui, &model);
                        ui.spacing_mut().interact_size.y = button_height;
                        if self.context().is_none() && self.tool == Tool::Modify && self.note_edit.is_none() {
                            if icon_button(ui, Icon::SelectById, "Select by ID").clicked() {
                                self.open_select_by_id();
                            }
                            ui.separator();
                            ui.menu_button(self.view_title(self.sheet), |ui| {
                                for sheet in self.views.clone() {
                                    if ui.selectable_label(sheet == self.front, self.view_title(sheet)).clicked() {
                                        self.open_sheet(sheet);
                                        ui.close();
                                    }
                                }
                            });
                        } else {
                            self.options(ui);
                        }
                    };
                    if expanded {
                        ui.horizontal_wrapped(&mut contents);
                    } else {
                        // Only the Info Box translates a vertical wheel into horizontal movement.
                        ui.style_mut().always_scroll_the_only_direction = true;
                        ScrollArea::horizontal().id_salt(("ac-info-scroll", scroll_key)).auto_shrink([false, true]).show(ui, |ui| {
                            ui.horizontal(&mut contents);
                        });
                    }
                });
                crate::info_box::expander(ui, &mut self.ac.info_expanded);
            });
        });
    }

    fn geometry_methods(&mut self, ui: &mut Ui) {
        use draw::Shape as Method;
        let target = self.target().unwrap_or(draw::Target::Sketch);
        let shape = self.shape();
        let drawing = self.target().is_some();
        let wall = target == draw::Target::Wall;
        ui.spacing_mut().item_spacing.x = 2.;
        ui.spacing_mut().interact_size.y = 25.;
        if wall && mode_button(ui, Icon::Line, "Single wall", shape == Method::Line && !self.chain) {
            self.chain = false;
            self.finish_wall();
            self.set_shape(target, Method::Line);
        }
        let profile = target == draw::Target::Sketch && self.editing_straight_profile();
        let curtain = target == draw::Target::Sketch && self.editing_curtain_profile();
        let methods: &[Method] = if profile {
            &[Method::Line, Method::Polyline]
        } else if target == draw::Target::Detail {
            &[Method::Line, Method::Polyline, Method::Rectangle, Method::RotatedRectangle, Method::Arc, Method::Circle]
        } else if curtain {
            &[Method::Line, Method::Rectangle, Method::RotatedRectangle]
        } else {
            &[Method::Line, Method::Rectangle, Method::RotatedRectangle, Method::Arc, Method::Circle]
        };
        for &method in methods {
            let linked = method == Method::Line && (wall || target == draw::Target::Sketch);
            let name = if linked { if wall { msg!("Chained walls") } else { msg!("Polygon") } } else { method.label() };
            let icon = if linked { Icon::Polyline } else { draw::icon(method) };
            if mode_button(ui, icon, name, drawing && shape == method && (!linked || !wall || self.chain)) {
                if wall && linked {
                    self.chain = true;
                }
                self.set_shape(target, method);
            }
        }
        if self.wand_offered() {
            let wand = Method::Wand;
            if mode_button(ui, draw::icon(wand), wand.label(), drawing && shape == wand) {
                self.set_shape(target, wand);
            }
        }
        // A shape picked from the rest stands beside the usual ones, pressed as they are; a click on it lists the rest again.
        let more = if drawing && !methods.contains(&shape) && shape != Method::Wand {
            mode_response(ui, draw::icon(shape), shape.label(), true)
        } else {
            dropdown(ui, "Draw")
        };
        egui::Popup::menu(&more).show(|ui| {
            ui.set_width(268.);
            ribbon::rows(ui, |ui| self.draw_panel(ui, target));
        });
    }

    fn ac_menu(&mut self, ui: &mut Ui, tab: Tab) {
        ui.set_width(245.0);
        if tab == Tab::Architecture {
            if ui.add_enabled(self.solid_view(), egui::Button::new(t(msg!("Solid Element Operations")))).clicked() {
                self.open_solid_operations();
                ui.close();
            }
            let mut modify = None;
            egui::containers::menu::SubMenuButton::new(t(msg!("Modify Morph"))).ui(ui, |ui| modify = self.morph_menu(ui));
            if let Some(modify) = modify {
                self.modify_morph(modify);
                ui.close();
            }
            ui.separator();
        }
        if tab == Tab::Modify {
            egui::containers::menu::SubMenuButton::new(t(msg!("Element Settings"))).ui(ui, |ui| {
                for (action, keys) in
                    [("Pick Up Parameters", "Alt"), ("Inject Parameters", if cfg!(target_os = "macos") { "⌘ + ⌥" } else { "Ctrl + Alt" })]
                {
                    if ui.add(egui::Button::new(t(action)).shortcut_text(keys)).clicked() {
                        self.execute_shortcut_action(action);
                        ui.close();
                    }
                }
                ui.separator();
                self.ac.transfer.set_menu(ui, &self.session.model.types.transfer_sets);
            });
            if ui.button(t(msg!("Find and Select"))).clicked() {
                self.open_find_select();
                ui.close();
            }
            ui.separator();
            self.arrange_menus(ui);
            egui::containers::menu::SubMenuButton::new(t(msg!("Grouping"))).ui(ui, |ui| self.grouping_menu(ui));
            let mut action = None;
            ui.add_enabled_ui(self.order_available(), |ui| {
                egui::containers::menu::SubMenuButton::new(t(msg!("Display order"))).ui(ui, |ui| {
                    action = crate::context::order_menu(ui, true);
                });
            });
            if let Some(crate::context::Action::Order(Some(op))) = action {
                self.order_action(op)
            }
            ui.separator();
        }
        if tab == Tab::Annotate {
            if let Some(view) = self.graphic_view() {
                egui::containers::menu::SubMenuButton::new(t(msg!("Model View"))).ui(ui, |ui| {
                    ui.set_min_width(244.);
                    if ui.button(t(msg!("Model View Options"))).clicked() {
                        self.edit_model_options(view.clone());
                        ui.close();
                    }
                    if ui.button(t(msg!("View Settings"))).clicked() {
                        if let Some(id) = view.as_u64() {
                            self.edit_source_view(self.session.model.guid(id));
                        } else {
                            self.edit_working_3d();
                        }
                        ui.close();
                    }
                });
            }
            egui::containers::menu::SubMenuButton::new(t(msg!("Graphic Overrides"))).ui(ui, |ui| {
                ui.set_min_width(244.);
                for (rules, label) in [(false, msg!("Graphic Override Combinations")), (true, msg!("Graphic Override Rules"))] {
                    if ui.button(t(label)).clicked() {
                        self.open_graphic_overrides(rules);
                        ui.close();
                    }
                }
            });
            egui::containers::menu::SubMenuButton::new(t(msg!("Renovation"))).ui(ui, |ui| {
                self.renovation_choices(ui);
            });
        }
        if tab == Tab::Manage || (tab == Tab::Annotate && self.layer_view().is_some()) {
            let menu = if tab == Tab::Manage { msg!("Element Attributes") } else { msg!("Layers") };
            egui::containers::menu::SubMenuButton::new(t(menu)).ui(ui, |ui| {
                if self.layer_view().is_some() && ui.button(format!("{}    Ctrl+L", t(msg!("Layers")))).clicked() {
                    self.layer_settings();
                    ui.close();
                }
                if tab == Tab::Manage {
                    if ui.button(t(msg!("Attribute Manager…"))).clicked() {
                        self.open_asset_manager();
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(t(msg!("Lines…"))).clicked() {
                        self.line_styles_dialog = Some(
                            crate::linestyles::LineStylesDialog::patterns(&self.session.model).sampled(self.ac.transfer.pattern.as_ref()),
                        );
                        ui.close();
                    }
                    if ui.button(t(msg!("Pens and Colors"))).clicked() {
                        self.open_pens();
                        ui.close();
                    }
                    if ui.button(t(msg!("Fills…"))).clicked() {
                        self.fill_patterns_dialog =
                            Some(crate::fillpatterns::FillPatternsDialog::new(&self.session.model).sampled(self.ac.transfer.fill.as_ref()));
                        ui.close();
                    }
                    if ui.button(t(msg!("Surfaces…"))).clicked() {
                        self.materials_dialog = Some(
                            crate::materials::MaterialsDialog::surfaces(&self.session.model, self.favorites_path.as_ref())
                                .sampled(&self.session.model, self.ac.transfer.surface.as_ref()),
                        );
                        ui.close();
                    }
                    if ui.button(t(msg!("Building Materials…"))).clicked() {
                        self.constructions =
                            Some(crate::constructions::Dialog::new(&self.session.model).sampled(self.ac.transfer.material.as_ref()));
                        ui.close();
                    }
                    if ui.button(t(msg!("Composites…"))).clicked() {
                        self.open_composites();
                        ui.close();
                    }
                }
            });
            ui.separator();
        }
        ScrollArea::vertical().max_height(ui.ctx().content_rect().height() * 0.72).show(ui, |ui| {
            ribbon::rows(ui, |ui| self.tab_content(ui, tab));
        });
    }

    /// The common design tools in order, followed by the remaining disciplines.
    fn toolbox_groups() -> (Vec<ToolButton>, Vec<ToolButton>) {
        let design = vec![
            (Icon::Wall, "Wall", Tool::Wall(Vec::new())),
            (Icon::Column, "Column", Tool::Column),
            (Icon::Beam, "Beam", Tool::Run("beam", None)),
            (Icon::Floor, "Floor", Tool::Floor),
            (Icon::Roof, "Roof", Tool::Roof),
            (Icon::Vault, "Shell", Tool::Shell(Vec::new())),
            (Icon::Morph, msg!("Morph"), Tool::Morph(Vec::new())),
            (Icon::Stair, "Stair", Tool::Stair(Vec::new())),
            (Icon::Railing, "Railing", Tool::Railing(Vec::new())),
            (Icon::CurtainGridVertical, CURTAIN_TOOL, Tool::Wall(Vec::new())),
            (Icon::Door, "Door", Tool::Door),
            (Icon::Window, "Window", Tool::Window),
            (Icon::Shaft, "Shaft", Tool::Shaft(None)),
            (Icon::Room, msg!("Zone"), Tool::Room),
            (Icon::Mass, "Mass", Tool::Mass(Vec::new())),
            (Icon::Component, msg!("Object"), Tool::Component),
            (Icon::Ceiling, "Ceiling", Tool::Ceiling),
            (Icon::Ramp, "Ramp", Tool::Ramp(Vec::new())),
        ];
        let views = vec![
            (Icon::Section, "Section", Tool::Section(None)),
            (Icon::Elevation, "Elevation", Tool::Elevation),
            (Icon::DetailView, "Callout", Tool::DetailView(None)),
            (Icon::Level, "Level", Tool::Level),
            (Icon::Grid, "Grid", Tool::Grid(None)),
        ];

        (design, views)
    }

    pub(crate) fn step_tool(&mut self, backwards: bool) {
        let (design, views) = Self::toolbox_groups();
        let tools: Vec<_> = std::iter::once(Tool::Modify)
            .chain(design.into_iter().chain(views).filter(|(_, name, _)| *name != CURTAIN_TOOL).map(|(_, _, tool)| tool))
            .chain([Tool::DetailLine(Vec::new()), Tool::Measure(None), Tool::Text])
            .collect();
        let n = tools.len();
        let i = tools.iter().position(|t| std::mem::discriminant(t) == std::mem::discriminant(&self.tool)).unwrap_or(0);
        self.set_tool(tools[if backwards { (i + n - 1) % n } else { (i + 1) % n }].clone());
    }

    pub(crate) fn ac_tools(&mut self, ui: &mut Ui) {
        ScrollArea::vertical().id_salt("ac-toolbox").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if self.editing_tools && ui.button(t("Done")).clicked() {
                self.edit_tools(false);
            }
            if self.editing_tools || !ribbon::panel_hidden("tab:Architecture/Select") {
                ribbon::rows(ui, |ui| {
                    let arrow = self.tool == Tool::Modify;
                    if list_row(ui, Icon::Modify, msg!("Pointer"), arrow && !self.ac.marquee, "Select").clicked() {
                        self.set_tool(Tool::Modify);
                    }
                    if list_row(
                        ui,
                        Icon::Rectangle,
                        msg!("Marquee"),
                        self.ac.marquee,
                        msg!("Drag a rectangle to select elements in the plan"),
                    )
                    .clicked()
                    {
                        self.set_tool(Tool::Modify);
                        self.ac.marquee = true;
                    }
                });
            }
            if self.sketch.is_some() {
                ribbon::rows(ui, |ui| self.tab_content(ui, Tab::Modify));
            }
            let (design, views) = Self::toolbox_groups();
            for (name, tools) in [(msg!("Design"), design.as_slice()), (msg!("Projection"), views.as_slice())] {
                if group(ui, name, name == msg!("Design")) {
                    ribbon::rows(ui, |ui| {
                        for (icon, label, tool) in tools {
                            // These rows are shortcuts to panels in other tabs. Respect their existing preset keys.
                            let panel = match *label {
                                "Beam" => "tab:Structure/Structure",
                                "Stair" | "Railing" | "Ramp" => "tab:Architecture/Circulation",
                                "Shaft" => "tab:Architecture/Opening",
                                "Zone" => "tab:Architecture/Room & Area",
                                "Mass" => "tab:Massing/Conceptual Mass",
                                "Level" | "Grid" => "tab:Architecture/Datum",
                                "Section" | "Elevation" | "Callout" => "tab:View/Create",
                                _ => "tab:Architecture/Build",
                            };
                            if self.editing_tools || !ribbon::panel_hidden(panel) {
                                self.model_tool(ui, *icon, label, label, tool);
                            }
                        }
                    });
                }
            }
            for (name, tab) in [
                (msg!("Document"), Tab::Annotate),
                ("Modify", Tab::Modify),
                ("Structure", Tab::Structure),
                ("Plumbing", Tab::Plumbing),
                ("Electrical", Tab::Electrical),
                ("Lightning Protection", Tab::Lightning),
                ("Data", Tab::Data),
                ("Insert", Tab::Insert),
            ] {
                if group(ui, name, false) {
                    ui.push_id(tab_key(tab), |ui| ribbon::rows(ui, |ui| self.tab_content(ui, tab)));
                }
            }
        });
    }
}

fn dropdown(ui: &mut Ui, label: &str) -> Response {
    let (r, response) = ui.allocate_exact_size(vec2(16., 24.), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, t(label)));
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(r, 0., pal().hover_fill);
    }
    let c = r.center();
    ui.painter().add(egui::Shape::convex_polygon(
        vec![c + vec2(-3.5, -2.), c + vec2(3.5, -2.), c + vec2(0., 2.)],
        pal().text,
        Stroke::NONE,
    ));
    response.on_hover_text(t(label))
}

pub(crate) fn mode_button(ui: &mut Ui, icon: Icon, label: &str, selected: bool) -> bool {
    mode_response(ui, icon, label, selected).clicked()
}

pub(crate) fn mode_response(ui: &mut Ui, icon: Icon, label: &str, selected: bool) -> Response {
    mode_response_with(ui, label, selected, |ui, at| crate::objects::controls::picture(ui, icon, at, 18., pal().text))
}

pub(crate) fn mode_response_with(ui: &mut Ui, label: &str, selected: bool, paint: impl FnOnce(&Ui, egui::Pos2)) -> Response {
    action_cell(ui, label, selected, vec2(31., 24.), paint)
}

/// Larger line drawings in the two-row editing palette, separate from the Info Box.
pub(crate) fn palette_action(ui: &mut Ui, icon: Icon, label: &str, selected: bool) -> Response {
    action_cell(ui, label, selected, vec2(36., 32.), |ui, at| {
        crate::objects::controls::picture(ui, icon, at, 26., if selected { pal().accent_ink } else { pal().text });
    })
}

fn action_cell(ui: &mut Ui, label: &str, selected: bool, size: egui::Vec2, paint: impl FnOnce(&Ui, egui::Pos2)) -> Response {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, selected, t(label)));
    let p = ui.painter();
    if selected || r.hovered() {
        p.rect(
            rect,
            3.,
            if selected { crate::objects::controls::selected(ui) } else { pal().hover_fill },
            Stroke::new(1., pal().border),
            StrokeKind::Inside,
        );
    }
    if r.has_focus() {
        p.rect_stroke(rect, 0., style::focus_ring(), StrokeKind::Inside);
    }
    paint(ui, rect.center());
    r.on_hover_text(t(label))
}
fn group(ui: &mut Ui, label: &str, default: bool) -> bool {
    let id = ui.make_persistent_id(("ac-group", label));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(default);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    if r.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    let label = t(label);
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, open, label));
    let p = ui.painter();
    p.rect_filled(
        rect,
        0.0,
        if r.hovered() {
            pal().hover_fill
        } else if ui.visuals().dark_mode {
            pal().bar
        } else {
            Color32::from_gray(215)
        },
    );
    if r.has_focus() {
        p.rect_stroke(rect, 0.0, style::focus_ring(), StrokeKind::Inside);
    }
    let at = rect.left_center() + vec2(9.0, 0.0);
    let dir = if open { vec2(0., 1.) } else { vec2(1., 0.) };
    let side = dir.rot90() * 4.0;
    p.add(egui::Shape::convex_polygon(vec![at - side - dir * 2., at + side - dir * 2., at + dir * 3.], pal().icon, Stroke::NONE));
    p.text(rect.left_center() + vec2(21., 0.), Align2::LEFT_CENTER, label, FontId::proportional(13.), pal().text);
    open
}

impl BimApp {
    pub(crate) fn ac_remember(&mut self, sheet: Sheet) {
        let slot = match sheet {
            Sheet::Plan(_) => 0,
            Sheet::Section(_) => 1,
            Sheet::Paper(_) => 2,
            _ => return,
        };
        self.ac.recent[slot] = Some(sheet);
    }

    /// The last plan, cut or layout is independent of the order of the tabs.
    pub(crate) fn ac_recall(&mut self, slot: usize) {
        let m = &self.session.model;
        let previous = self.ac.recent[slot].filter(|s| match *s {
            Sheet::Plan(k) => m.plan_level(k).is_some(),
            Sheet::Section(id) => m.section_geometry(id).is_some(),
            Sheet::Paper(id) => m.sheet(id).is_some(),
            _ => false,
        });
        let sheet = previous.or_else(|| match slot {
            0 => m.levels().first().map(|(id, _)| Sheet::Plan(m.primary_plan(*id, false).unwrap_or(*id))),
            1 => m.rare("section").into_iter().next().or_else(|| m.rare("elevation").into_iter().next()).map(Sheet::Section),
            _ => self.layout_ids().first().copied().map(Sheet::Paper),
        });
        if let Some(sheet) = sheet {
            self.open_sheet(sheet);
        } else {
            let message = match slot {
                0 => msg!("This project has no levels. Add one with the Level tool."),
                1 => msg!("Create a section or elevation first."),
                _ => msg!("Create a sheet first."),
            };
            self.status = Status { text: t(message).into(), error: false };
        }
    }

    pub(crate) fn ac_story(&mut self, up: bool) {
        let m = &self.session.model;
        let current = self.plan_level().or_else(|| match self.ac.recent[0] {
            Some(Sheet::Plan(k)) => m.plan_level(k),
            _ => None,
        });
        let levels = m.levels();
        let Some(i) = levels.iter().position(|(id, _)| Some(*id) == current) else {
            self.ac_recall(0);
            return;
        };
        if let Some((id, _)) = levels.get(if up { i + 1 } else { i.saturating_sub(1) })
            && Some(*id) != current
        {
            self.open_sheet(Sheet::Plan(m.primary_plan(*id, false).unwrap_or(*id)));
        }
    }

    pub(crate) fn ac_navigation_dialogs(&mut self, ctx: &Context) {
        self.ac_action_dialog(ctx);
        if (self.ac.story_dialog || self.ac.projection_dialog) && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.ac.story_dialog = false;
            self.ac.projection_dialog = false;
        }
        if self.ac.story_dialog {
            let mut open = true;
            let shown = egui::Window::new(t(msg!("Go to story"))).collapsible(false).open(&mut open).show(ctx, |ui| {
                let m = Arc::clone(&self.session.model);
                egui::ScrollArea::vertical().max_height(420.).show(ui, |ui| {
                    for (id, level) in m.levels() {
                        if ui.selectable_label(self.plan_level() == Some(id), &level.name).clicked() {
                            self.open_sheet(Sheet::Plan(m.primary_plan(id, false).unwrap_or(id)));
                            self.ac.story_dialog = false;
                        }
                    }
                });
            });
            if let Some(r) = shown {
                crate::capture::dialog(ctx, t("Go to story"), r.response.rect);
            }
            self.ac.story_dialog &= open;
        }
        if self.ac.projection_dialog {
            let mut open = true;
            let shown = egui::Window::new(t(msg!("3D projection settings"))).collapsible(false).open(&mut open).show(ctx, |ui| {
                self.camera_properties(ui, self.active_3d());
            });
            if let Some(r) = shown {
                crate::capture::dialog(ctx, t("3D projection settings"), r.response.rect);
            }
            self.ac.projection_dialog = open && self.sheet == Sheet::View3D;
        }
    }

    fn layout_ids(&self) -> Vec<Id> {
        use openarchistudio_core::browser::{self, Node, Opens, Tree};
        fn visit(nodes: Vec<Node>, out: &mut Vec<Id>) {
            for node in nodes {
                match node {
                    Node::Group(g) => visit(g.kids, out),
                    Node::Row(row) => {
                        if let Opens::Sheet(id) = row.opens {
                            out.push(id);
                        }
                    }
                }
            }
        }
        let mut pages = Vec::new();
        visit(browser::organize(&self.session.model, Tree::Sheets), &mut pages);
        pages
    }

    pub(crate) fn step_layout(&mut self, next: bool) {
        let pages: Vec<_> = self.layout_ids().into_iter().map(Sheet::Paper).collect();
        let at = pages.iter().position(|s| *s == self.sheet);
        let i = match (at, next) {
            (Some(i), true) => i + 1,
            (Some(i), false) => i.saturating_sub(1),
            (None, true) => 0,
            (None, false) => pages.len().saturating_sub(1),
        };
        if let Some(page) = pages.get(i) {
            self.open_sheet(*page);
        }
    }

    pub(crate) fn selection_in_3d(&mut self, isolate: Option<bool>) {
        let selection = self.selection.clone();
        if self.sheet != Sheet::View3D || self.vector_document().is_some() {
            self.open_3d(None);
        }
        self.selection = selection;
        match isolate {
            Some(true) => self.temp_isolate(false),
            Some(false) => self.temp_hide(false),
            None => self.temp_reset(),
        }
    }

    pub(crate) fn zoom_history(&mut self, forward: bool) {
        if let Sheet::Plan(id) | Sheet::Ceiling(id) | Sheet::Section(id) | Sheet::Paper(id) = self.sheet {
            self.canvas.zoom_history(id, forward);
        }
    }

    pub(crate) fn tracker_key(&self, key: Key) -> bool {
        matches!(key, Key::X | Key::Y | Key::R | Key::A)
            || key == Key::F
                && self.line_angle_field()
                && self
                    .shortcuts
                    .action_for_chord(&crate::shortcuts::KeyChord::from_event(key, Modifiers::NONE))
                    .is_some_and(|id| matches!(id.as_ref(), "ui.edit.next_field" | "ui.edit.prev_field"))
    }

    pub(crate) fn tracker_mode(&mut self, xy: bool, field: usize) {
        if !self.line_angle_field() {
            return;
        }
        if self.ac.xy != xy && (!self.typed_length.is_empty() || !self.drawing.other.is_empty()) {
            self.ac.tracker_pending = Some(field);
            self.drawing.armed = true;
            self.drawing.selected = true;
            return;
        }
        self.ac.tracker_pending = None;
        if self.ac.xy != xy {
            self.clear_typed();
            self.ac.xy = xy;
        }
        self.select_tracker(field);
    }

    pub(crate) fn tracker_field(&self) -> usize {
        let pending = self.ac.tracker_pending;
        2 * usize::from(self.ac.xy != pending.is_some()) + pending.unwrap_or(self.drawing.field).min(1)
    }

    pub(crate) fn step_tracker(&mut self, backwards: bool) {
        if self.line_angle_field() && self.shortcuts.profile == crate::shortcuts::Profile::Archicad {
            let next = match (self.drawing.armed, backwards) {
                (false, false) => 0,
                (false, true) => 3,
                (true, _) => (self.tracker_field() + if backwards { 3 } else { 1 }) % 4,
            };
            self.tracker_mode(next >= 2, next % 2);
        } else {
            self.select_tracker(1 - self.drawing.field.min(1));
        }
    }

    pub(crate) fn edit_tracker_field(&mut self) {
        let Some(field) = self.ac.tracker_pending.take() else { return };
        let xy = !self.ac.xy;
        // A fully specified vector leaves its other component fixed when
        // editing in the new coordinates. With one constraint the pointer
        // still supplies the free component. Never parse rounded UI text.
        let other = self.tracker_companion(xy, field);
        self.clear_typed();
        self.ac.xy = xy;
        self.select_tracker(field);
        self.drawing.other = other.unwrap_or_default();
    }

    pub(crate) fn lock_tracker(&mut self, xy: bool, field: usize) {
        let (Some(base), Some(at)) = (self.base(), self.canvas.cursor) else { return };
        if !self.line_angle_field() {
            return;
        }
        let at = self.typed_end(&[], self.canvas.found.get().map_or(at, |p| p.at));
        self.tracker_mode(xy, field);
        self.edit_tracker_field();
        if self.typed_length.is_empty() {
            let d = at - base;
            if !xy && field == 1 {
                self.typed_length = format!("{:.5}", openarchistudio_core::snap::ruler(base, at).angle);
            } else {
                let value = if !xy {
                    d.length()
                } else if field == 0 {
                    d.0
                } else {
                    d.1
                };
                self.typed_length = self.session.model.with_unit(value);
            }
        } else {
            self.typed_length.clear();
        }
    }

    pub(crate) fn select_tracker(&mut self, field: usize) {
        if self.line_angle_field() || self.typed_fields() == 2 {
            if self.drawing.field != field {
                std::mem::swap(&mut self.typed_length, &mut self.drawing.other);
                self.drawing.field = field;
            }
            self.drawing.armed = true;
            self.drawing.selected = true;
        }
    }

    pub(crate) fn perspective_on(&self) -> bool {
        self.active_3d()
            .and_then(|id| self.session.model.elements.get(id))
            .is_some_and(|e| matches!(e, Element::View3D(v) if v.lens().is_some()))
    }

    pub(crate) fn ac_projection(&mut self, perspective: bool) {
        if self.sheet != Sheet::View3D || self.vector_document().is_some() {
            self.open_3d(None);
        }
        if self.perspective_on() != perspective {
            let view = self.active_3d().map_or_else(|| json!("{3D}"), |id| json!(id));
            self.run("perspective", json!({"view":view,"on":perspective}));
        }
    }
}

/// Single-line text in a fixed rectangle, keeping space for adjacent controls.
pub(crate) fn clipped_label(ui: &Ui, rect: Rect, text: &str, font: FontId, ink: Color32) {
    if !rect.is_positive() {
        return;
    }
    let label = egui::WidgetText::from(RichText::new(text).font(font));
    let g = label.into_galley(ui, Some(egui::TextWrapMode::Truncate), rect.width(), egui::TextStyle::Body);
    ui.painter_at(rect).galley(rect.left_center() - vec2(0., g.size().y * 0.5), g, ink);
}

pub(crate) fn tab(ui: &mut Ui, sheet: Sheet, name: &str, active: bool, sense: Sense, count: usize) -> Response {
    let many = count > 1;
    let icon = match sheet {
        Sheet::Plan(_) => Icon::Plan,
        Sheet::Ceiling(_) => Icon::Ceiling,
        Sheet::Section(_) => Icon::Section,
        Sheet::View3D => Icon::View3D,
        Sheet::Paper(_) => Icon::Sheet,
        Sheet::Schedule(_) | Sheet::Table(_) => Icon::Schedule,
        Sheet::Object(..) => Icon::ObjectEditor,
    };
    let font = FontId::proportional(13.);
    let size = ui.painter().layout_no_wrap(name.into(), font.clone(), pal().text).size();
    let room = ((ui.clip_rect().width() - 32.) / count.max(1) as f32 - 2.).max(101.);
    let (rect, r) = ui.allocate_exact_size(vec2((size.x + 62.).clamp(205., 320.).min(room.floor()), 26.), sense);
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, active, name));
    let p = ui.painter();
    p.rect_filled(
        rect,
        0.,
        if active {
            pal().surface
        } else if r.hovered() {
            pal().hover_fill
        } else {
            if ui.visuals().dark_mode { pal().bar } else { Color32::from_gray(218) }
        },
    );
    p.vline(rect.right(), rect.y_range(), Stroke::new(1., pal().border));
    icons::paint(p, icon, Rect::from_center_size(rect.left_center() + vec2(14., 0.), vec2(18., 18.)), pal().icon);
    let clip = rect.with_max_x(rect.right() - if many { 28. } else { 4. });
    clipped_label(ui, clip.with_min_x(rect.left() + 28.), name, font, pal().text);
    if r.has_focus() {
        p.rect_stroke(rect, 0., style::focus_ring(), StrokeKind::Inside);
    }
    r
}
