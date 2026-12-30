//! The object selection menu on a plan. Keep the same command checks as the other views.
//! Only the popup and its submenus inherit the tighter spacing and the icon column.

use super::{Action, BimApp, Item, Sheet, Tool, instance_choices, level_choices, order_menu, position_choices, t};
use crate::icons::{self, Icon};
use egui::containers::menu::{SubMenuButton, menu_style};
use egui::{Atom, Button, Color32, CornerRadius, Margin, Popup, Rect, Response, ScrollArea, Sense, Stroke, Style, Ui, vec2};
use openarchistudio_core::model::Element;
use openarchistudio_i18n::msg;

pub(super) fn applies(app: &BimApp, groups: &[Vec<Item>]) -> bool {
    // ElementSettings excludes sketches, camera picks and other shortcut profiles.
    // ComposeObject requires a project selection consisting entirely of instances.
    matches!(app.sheet, Sheet::Plan(_) | Sheet::Ceiling(_))
        && app.tool == Tool::Modify
        && groups.iter().flatten().any(|i| i.action == Action::ElementSettings)
        && groups.iter().flatten().any(|i| i.action == Action::ComposeObject)
}

fn style(s: &mut Style) {
    menu_style(s);
    s.spacing.menu_margin = Margin::same(2);
    s.spacing.item_spacing = vec2(5., 0.);
    s.spacing.interact_size.y = 22.;
    let v = &mut s.visuals;
    v.menu_corner_radius = CornerRadius::ZERO;
    v.popup_shadow = egui::epaint::Shadow { offset: [2, 2], blur: 3, spread: 0, color: Color32::from_black_alpha(85) };
    if !v.dark_mode {
        v.window_fill = Color32::from_gray(240);
        v.window_stroke = Stroke::new(1., Color32::from_gray(158));
    }
    for state in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.open, &mut v.widgets.active] {
        state.corner_radius = CornerRadius::ZERO;
        state.expansion = 0.;
    }
}

fn separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.), Sense::hover());
    ui.painter().hline(rect.left() + 22. ..=rect.right(), rect.center().y, ui.visuals().window_stroke);
}

fn gutter() -> Atom<'static> {
    Atom::custom(egui::Id::new("context-icon"), [16., 16.])
}

fn icon(ui: &Ui, response: &Response, icon: Icon) {
    let center = response.rect.left_center() + vec2(10., 0.);
    let ink = if icon == Icon::Close { ui.visuals().error_fg_color } else { ui.style().interact(response).fg_stroke.color };
    icons::paint(ui.painter(), icon, Rect::from_center_size(center, vec2(16., 16.)), ink);
}

fn submenu(ui: &mut Ui, label: &str, mark: Option<Icon>, body: impl FnOnce(&mut Ui)) {
    let (response, _) = SubMenuButton::new((gutter(), t(label))).ui(ui, body);
    if let Some(mark) = mark {
        icon(ui, &response, mark);
    }
}

fn command(ui: &mut Ui, action: Action, chosen: &mut Option<Action>) {
    use Action::*;
    let mark = match action {
        ElementSettings => Some(Icon::Properties),
        EditObject => Some(Icon::ObjectEditor),
        EditType => Some(Icon::TypeProperties),
        Cut => Some(Icon::Cut),
        CopyToClipboard => Some(Icon::CopyClipboard),
        Paste => Some(Icon::Paste),
        Delete => Some(Icon::Close),
        SelectionIn3D => Some(Icon::ScopeBox),
        AllIn3D => Some(Icon::View3D),
        FitSelection | ZoomToFit => Some(Icon::Fit),
        ZoomIn => Some(Icon::ZoomIn),
        ZoomOut => Some(Icon::ZoomOut),
        HideElement | HideCategory => Some(Icon::EyeClosed),
        OverrideGraphics => Some(Icon::Visibility),
        LayerSettings => Some(Icon::LayerStack),
        ComposeObject => Some(Icon::Component),
        Placement(_) | Dimensions | Length => Some(Icon::Dimension),
        _ => None,
    };
    let label = if action == ElementSettings { msg!("Object Settings") } else { action.label() };
    let binding = match action {
        CreateGroup => "Create Group",
        Ungroup => "Ungroup",
        _ => action.label(),
    };
    // The primary binding follows the user's current shortcut assignments, including F4 and Ctrl+T.
    let keys = crate::shortcuts::hint_for_label(binding);
    let key = keys.first().map(String::as_str).or_else(|| action.shortcut()).unwrap_or_default();
    let mut button = Button::new((gutter(), t(label)));
    if !key.is_empty() {
        button = button.right_text((key, Atom::custom(egui::Id::new("context-inset"), [6., 0.])));
    }
    let row = ui.add(button);
    if let Some(mark) = mark {
        icon(ui, &row, mark);
    }
    if row.clicked() {
        *chosen = Some(action);
        ui.close();
    }
}

fn layers(ui: &mut Ui, app: &BimApp, chosen: &mut Option<Action>) {
    command(ui, Action::LayerSettings, chosen);
    let m = &app.session.model;
    let Some(view) = app.layer_id() else { return };
    let state = m.layer_state(view);
    if app.selection.iter().any(|&id| {
        m.layer_owner(id) != id
            || !m.elements.get(id).is_some_and(openarchistudio_core::project_layers::assignable)
            || state.is_some_and(|s| s.locked.contains(&m.project_layer(id)))
    }) {
        return;
    }
    let current =
        app.selection.first().map(|&id| m.project_layer(id)).filter(|&key| app.selection.iter().all(|&id| m.project_layer(id) == key));
    separator(ui);
    ui.set_min_width(215.);
    ScrollArea::vertical().max_height(280.).show(ui, |ui| {
        for (&key, layer) in &m.project_layers.catalogue.layers {
            let selected = Some(key) == current;
            let locked = state.is_some_and(|s| s.locked.contains(&key));
            let hidden = state.is_some_and(|s| s.hidden.contains(&key));
            let row = ui.add_enabled(!locked && !selected, Button::selectable(selected, (gutter(), t(&layer.name))).truncate());
            icon(
                ui,
                &row,
                if locked {
                    Icon::LayerLocked
                } else if hidden {
                    Icon::EyeClosed
                } else {
                    Icon::LayerStack
                },
            );
            if row.clicked() {
                *chosen = Some(Action::SetLayer(key));
                ui.close();
            }
        }
    });
}

fn contents(ui: &mut Ui, app: &BimApp, groups: &[Vec<Item>], chosen: &mut Option<Action>) {
    use Action::*;
    let items = groups.iter().flatten().filter(|item| item.enabled).map(|item| item.action);
    let has = |action| items.clone().any(|a| a == action);
    if has(Dimensions) {
        for action in [Move(false), Dimensions, Length, EditBoundary, EditProfile] {
            if has(action) {
                command(ui, action, chosen);
            }
        }
    }
    command(ui, ElementSettings, chosen);
    for action in items.clone().filter(|a| matches!(a, Placement(_))) {
        command(ui, action, chosen);
    }
    if let [id] = app.selection.as_slice()
        && matches!(app.session.model.elements.get(*id), Some(Element::Component(c)) if c.adaptive.is_none() && c.host.is_none())
    {
        command(ui, CreateSimilar, chosen);
    }
    if has(ChangeLevel(None)) {
        submenu(ui, msg!("Home Story"), Some(Icon::Level), |ui| {
            ScrollArea::vertical().max_height(300.).show(ui, |ui| level_choices(ui, &app.level_choices(), chosen));
        });
    }
    for action in [EditObject, EditType, PickNewHost, EditGroup, ExcludeMember, RestoreExcluded] {
        if has(action) {
            command(ui, action, chosen);
        }
    }
    separator(ui);
    for action in [Cut, CopyToClipboard, Paste, Delete] {
        if has(action) {
            command(ui, action, chosen);
        }
    }
    separator(ui);
    submenu(ui, Position.label(), None, |ui| {
        position_choices(ui, chosen);
        ui.separator();
        for action in [Pin, Unpin] {
            if has(action) {
                command(ui, action, chosen);
            }
        }
    });
    if has(Order(None)) {
        separator(ui);
        submenu(ui, Order(None).label(), None, |ui| {
            if let Some(action) = order_menu(ui, false) {
                *chosen = Some(action);
            }
        });
    }
    separator(ui);
    submenu(ui, msg!("Layers"), None, |ui| layers(ui, app, chosen));
    separator(ui);
    submenu(ui, msg!("Grouping"), Some(Icon::ObjectVariants), |ui| {
        for action in [GroupSelection, UngroupSelection, SuspendGroups, CreateGroup, Ungroup, ComposeObject] {
            if has(action) {
                command(ui, action, chosen);
            }
        }
    });
    if has(SolidOperations) {
        separator(ui);
        submenu(ui, msg!("Connect"), Some(Icon::Connector), |ui| {
            command(ui, SolidOperations, chosen);
            if has(RemoveConnections) {
                command(ui, RemoveConnections, chosen);
            }
        });
    }
    separator(ui);
    command(ui, SelectionIn3D, chosen);
    command(ui, AllIn3D, chosen);
    separator(ui);
    if has(SelectAllInstances) {
        submenu(ui, SelectAllInstances.label(), Some(Icon::Filter), |ui| {
            if let Some(scope) = instance_choices(ui, true) {
                *chosen = Some(SelectInstances(scope));
            }
        });
    }
    submenu(ui, msg!("View"), Some(Icon::Visibility), |ui| {
        for action in [FitSelection, ZoomToFit, ZoomIn, ZoomOut, HideElement, HideCategory, OverrideGraphics] {
            if has(action) {
                command(ui, action, chosen);
            }
        }
    });
    separator(ui);
    command(ui, ClearSelection, chosen);
}

pub(super) fn menu(app: &mut BimApp, response: &Response, groups: &[Vec<Item>]) {
    let mut chosen = None;
    let screen = response.ctx.content_rect().size();
    let width = 310_f32.min((screen.x - 12.).max(1.));
    Popup::context_menu(response).width(width).style(style).show(|ui| {
        // Measure the whole list so egui can flip it above a click near the bottom.
        // A scroll area alone would shrink to the space below the pointer on its first frame.
        ui.set_width(width);
        ui.set_max_height((screen.y - 12.).max(1.));
        ScrollArea::vertical().show(ui, |ui| contents(ui, app, groups, &mut chosen));
    });
    if let Some(action) = chosen {
        app.act(action);
    }
}
