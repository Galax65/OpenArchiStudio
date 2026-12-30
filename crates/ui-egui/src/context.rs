//! The right-click menu every view has (plans, ceiling plans, sections, elevations, the 3D view,
//! sheets and schedules). The open view and selection determine the available actions. A menu is groups
//! of [`Item`]s, drawn with separators between them; [`BimApp::context_items`] says which items the
//! moment offers, and [`BimApp::act`] does what one says. A new item is an [`Action`] variant, its
//! label (a row in `lang::WORDS`), the group it joins in `context_items`, and its arm in `act`.

use openarchistudio_i18n::msg;

use egui::{Button, Response, Ui};

use crate::lang::t;
use crate::{BimApp, Sheet, Tool};

pub(super) mod dimensions;
mod plan;

/// The two scopes offered wherever a type can select its instances.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InstanceScope {
    View,
    Project,
}

/// Shared submenu for canvas selections and Project Browser types. `shortcut` shows the action's key beside Visible in View: it acts on
/// the canvas's selection, so a browser type's menu leaves it out.
pub(crate) fn instances_menu(ui: &mut egui::Ui, enabled: bool, shortcut: bool) -> Option<InstanceScope> {
    let mut chosen = None;
    ui.add_enabled_ui(enabled, |ui| {
        ui.menu_button(t(msg!("Select All Instances")), |ui| {
            chosen = instance_choices(ui, shortcut);
        });
    });
    chosen
}

fn instance_choices(ui: &mut Ui, shortcut: bool) -> Option<InstanceScope> {
    let mut chosen = None;
    for (scope, label) in [(InstanceScope::View, msg!("Visible in View")), (InstanceScope::Project, msg!("In Entire Project"))] {
        let mut button = Button::new(t(label));
        if shortcut && scope == InstanceScope::View {
            let keys = crate::shortcuts::hint_for_label("Select All Instances");
            if !keys.is_empty() {
                button = button.shortcut_text(keys.join(", "));
            }
        }
        if ui.add(button).clicked() {
            chosen = Some(scope);
            ui.close();
        }
    }
    chosen
}

/// A menu row uses vector marks so its arrows have the same appearance
/// at every DPI and with fonts that lack arrow glyphs.
pub(crate) fn order_menu(ui: &mut Ui, reset: bool) -> Option<Action> {
    ui.set_min_width(240.);
    let mut picked = None;
    for (op, label, up, limit) in [
        ("front", msg!("Bring to Front"), true, true),
        ("forward", msg!("Bring Forward"), true, false),
        ("backward", msg!("Send Backward"), false, false),
        ("back", msg!("Send to Back"), false, true),
    ] {
        let r = ui
            .add_sized([ui.available_width(), 25.], Button::new(format!("       {}", t(label))).right_text("").frame_when_inactive(false));
        let c = r.rect.left_center() + egui::vec2(12., 0.);
        let y = if up { -1. } else { 1. };
        let ink = ui.visuals().widgets.inactive.fg_stroke;
        let p = ui.painter();
        p.add(egui::Shape::closed_line(vec![c + egui::vec2(-5., -3. * y), c + egui::vec2(5., -3. * y), c + egui::vec2(0., 4. * y)], ink));
        if limit {
            p.line_segment([c + egui::vec2(-6., 7. * y), c + egui::vec2(6., 7. * y)], ink);
        }
        if r.clicked() {
            picked = Some(Action::Order(Some(op)));
            ui.close()
        }
    }
    if reset {
        ui.separator();
        if ui.button(t(msg!("Restore Default Order"))).clicked() {
            picked = Some(Action::Order(Some("reset")));
            ui.close()
        }
    }
    picked
}

impl BimApp {
    pub(crate) fn order_available(&self) -> bool {
        let m = &self.session.model;
        let Some(view) = self.layer_id() else { return false };
        if self.sheet == crate::Sheet::View3D
            && !matches!(m.elements.get(view),Some(openarchistudio_core::model::Element::View3D(v)) if v.document.is_some())
        {
            return false;
        }
        !self.selection.is_empty()
            && self.selection.iter().all(|&id| {
                let Some(e) = m.elements.get(id) else { return false };
                if matches!(self.sheet, crate::Sheet::Section(_) | crate::Sheet::View3D)
                    && m.annotation_plan(e).is_none()
                    && !matches!(e, openarchistudio_core::model::Element::Dimension3D(_))
                {
                    return false;
                }
                openarchistudio_core::project_layers::assignable(e)
                    && !m.layer_state(view).is_some_and(|s| s.locked.contains(&m.project_layer(id)))
            })
    }

    pub(crate) fn order_action(&mut self, operation: &str) {
        if !self.order_available() {
            return;
        }
        self.run(
            "layers",
            serde_json::json!({"view":self.layer_id(),"ids":self.selection,"display_order":(operation!="reset").then_some(operation)}),
        );
    }
}

/// What an item of the menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Esc: the tool's points, else the tool, else the selection.
    Cancel,
    ElementSettings,
    Placement(crate::objects::QuickAction),
    Dimensions,
    Length,
    CreateSimilar,
    LayerSettings,
    SetLayer(u32),
    ClearSelection,
    Position,
    Move(bool),
    Rotate(bool),
    Mirror(bool),
    Multiply,
    SelectionIn3D,
    AllIn3D,
    FitSelection,
    /// Enter: a spline or a polyline made of the points clicked so far.
    Finish,
    /// Enter: the detail lines selected are a custom fill pattern's (Fill Patterns' New Pattern > Custom).
    FinishPick,
    ZoomToFit,
    ZoomIn,
    ZoomOut,
    /// The 3D view's default orientation.
    HomeView,
    NewDocument,
    ReplaceDocument,
    Isolate3D,
    Reset3D,
    /// The Object Editor on the object of what is selected.
    EditObject,
    /// The outline and the holes of a floor, a roof, a shell and the like drawn again; and the profile of a wall, a shell or
    /// an extruded roof.
    EditBoundary,
    EditProfile,
    EditType,
    PickNewHost,
    SelectAllInstances,
    SelectInstances(InstanceScope),
    HideElement,
    HideCategory,
    OverrideGraphics,
    CreateGroup,
    Order(Option<&'static str>),
    /// Modify Morph's rows; one of them, picked.
    Morph(Option<crate::morph::Modify>),
    SolidOperations,
    DrawingManager,
    UpdateDrawings,
    RemoveConnections,
    GroupSelection,
    UngroupSelection,
    SuspendGroups,
    ComposeObject,
    Ungroup,
    /// The group selected in Edit Group.
    EditGroup,
    /// The members selected excluded from their groups, or every excluded member of the groups selected back.
    ExcludeMember,
    RestoreExcluded,
    Delete,
    /// The linked CAD drawings selected, read again from their files.
    ReloadCad,
    /// The camera selected in a plan: open its 3D view.
    OpenView,
    /// The 3D view's Work Plane dialog.
    WorkPlane,
    /// The selected walls' and runs' joins refused (Revit's Disallow Join), or taken up again.
    DisallowJoin,
    AllowJoin,
    /// The selected elements pinned where they are, or unpinned.
    Pin,
    Unpin,
    /// Edit Dimension References: the selected dimension's references picked again.
    EditDimensionReferences,
    /// Of a curtain wall's mullion picked: every mullion along its grid.
    SelectAlongGrid,
    /// Change Base Level: the selection put on a level where it stands (`change_level`). `None` is the item that opens the
    /// list of levels; `Some` the level picked from it.
    ChangeLevel(Option<openarchistudio_core::model::Id>),
    /// The selection to the clipboard, taken away or kept; and the clipboard pasted by hand (`clipboard.rs`).
    Cut,
    CopyToClipboard,
    Paste,
}

impl Action {
    /// Its label, in English: the menu translates it.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Action::Cancel => "Cancel",
            Action::ElementSettings => msg!("Element Settings"),
            Action::Placement(action) => action.label(),
            Action::Dimensions => msg!("Size"),
            Action::Length => msg!("Length"),
            Action::CreateSimilar => msg!("Create Similar"),
            Action::LayerSettings => msg!("Layer Settings…"),
            Action::SetLayer(_) => msg!("Layer assignment"),
            Action::ClearSelection => msg!("Clear selection"),
            Action::Position => msg!("Change position"),
            Action::Move(false) => msg!("Move"),
            Action::Move(true) => msg!("Move a Copy"),
            Action::Rotate(false) => msg!("Rotate"),
            Action::Rotate(true) => msg!("Rotate a Copy"),
            Action::Mirror(false) => msg!("Mirror About Line"),
            Action::Mirror(true) => msg!("Mirror a Copy"),
            Action::Multiply => msg!("Multiply selection"),
            Action::SelectionIn3D => msg!("Show selection in 3D"),
            Action::AllIn3D => msg!("Show all in 3D"),
            Action::FitSelection => msg!("Zoom to selection"),
            Action::Finish => msg!("Finish Drawing"),
            Action::FinishPick => "Finish",
            Action::ZoomToFit => "Zoom to Fit",
            Action::ZoomIn => "Zoom In",
            Action::ZoomOut => "Zoom Out",
            Action::HomeView => "Home View",
            Action::NewDocument => msg!("New 3D Document from Window"),
            Action::ReplaceDocument => msg!("Redefine 3D Document"),
            Action::Isolate3D => msg!("Show Selection"),
            Action::Reset3D => msg!("Show All"),
            Action::EditObject => "Edit Object",
            Action::EditBoundary => "Edit Boundary",
            Action::EditProfile => msg!("Edit Profile"),
            Action::EditType => "Edit Type",
            Action::PickNewHost => msg!("Pick New Host"),
            Action::SelectAllInstances => msg!("Select All Instances"),
            Action::SelectInstances(InstanceScope::View) => msg!("Visible in View"),
            Action::SelectInstances(InstanceScope::Project) => msg!("In Entire Project"),
            Action::HideElement => "Hide Element",
            Action::HideCategory => "Hide Category",
            Action::OverrideGraphics => "Override Graphics",
            Action::Order(_) => msg!("Display order"),
            Action::Morph(Some(crate::morph::Modify::Convert)) => msg!("Convert Selection to Morph"),
            Action::Morph(_) => msg!("Modify Morph"),
            Action::SolidOperations => msg!("Solid Element Operations"),
            Action::DrawingManager => msg!("Drawing Manager"),
            Action::UpdateDrawings => msg!("Update Drawings"),
            Action::RemoveConnections => msg!("Remove all connections"),
            Action::GroupSelection => msg!("Group selection"),
            Action::UngroupSelection => msg!("Ungroup selection"),
            Action::SuspendGroups => msg!("Suspend groups"),
            Action::CreateGroup => msg!("Create group type…"),
            Action::ComposeObject => msg!("Create Object from Selection"),
            Action::Ungroup => msg!("Separate group instance"),
            Action::EditGroup => msg!("Edit Group"),
            Action::ExcludeMember => msg!("Exclude"),
            Action::RestoreExcluded => msg!("Restore All Excluded"),
            Action::Delete => "Delete",
            Action::ReloadCad => msg!("Reload CAD"),
            Action::OpenView => msg!("Open Camera View"),
            Action::WorkPlane => msg!("Set Work Plane…"),
            Action::DisallowJoin => msg!("Disallow Join"),
            Action::AllowJoin => msg!("Allow Join"),
            Action::Pin => msg!("Pin"),
            Action::Unpin => msg!("Unpin"),
            Action::EditDimensionReferences => msg!("Edit Dimension References"),
            Action::SelectAlongGrid => msg!("Select Along Grid"),
            Action::Cut => msg!("Cut to Clipboard"),
            Action::CopyToClipboard => msg!("Copy to Clipboard"),
            Action::Paste => msg!("Paste"),
            Action::ChangeLevel(_) => msg!("Change Base Level"),
        }
    }

    /// The keys that do the same, shown beside it.
    pub(crate) fn shortcut(self) -> Option<&'static str> {
        match self {
            Action::Cancel => Some("Esc"),
            Action::Finish | Action::FinishPick => Some("Enter"),
            Action::GroupSelection => Some("Ctrl+G"),
            Action::UngroupSelection => Some("Ctrl+Shift+G"),
            Action::SuspendGroups => Some("Alt+G"),
            Action::Delete => Some("Del"),
            Action::Cut => Some("Ctrl+X"),
            Action::CopyToClipboard => Some("Ctrl+C"),
            Action::Paste => Some("Ctrl+V"),
            _ => None,
        }
    }
}

/// An item of the menu: what it does, and whether it can now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub action: Action,
    pub enabled: bool,
}

impl Item {
    fn new(action: Action, enabled: bool) -> Item {
        Item { action, enabled }
    }
}

/// The levels Change Base Level offers: each level's id, what the list says of it, and whether the selection is on it.
pub(crate) type Levels = Vec<(openarchistudio_core::model::Id, String, bool)>;

fn position_choices(ui: &mut Ui, chosen: &mut Option<Action>) {
    for copy in [false, true] {
        for (action, id) in [
            (Action::Move(copy), if copy { "cmd.copy" } else { "cmd.move" }),
            (Action::Rotate(copy), if copy { "ui.edit.rotate_copy" } else { "cmd.rotate" }),
            (Action::Mirror(copy), if copy { "ui.edit.mirror_copy" } else { "ui.edit.mirror" }),
        ] {
            let key = crate::shortcuts::hint_for_action(id);
            if ui.add(Button::new(t(action.label())).shortcut_text(key)).clicked() {
                *chosen = Some(action);
                ui.close();
            }
        }
        ui.separator();
    }
    if ui.add(Button::new(t(Action::Multiply.label())).shortcut_text(crate::shortcuts::hint_for_action("ui.edit.multiply"))).clicked() {
        *chosen = Some(Action::Multiply);
        ui.close();
    }
}

fn level_choices(ui: &mut Ui, levels: &Levels, chosen: &mut Option<Action>) {
    for (id, name, on) in levels {
        // The level it is on already is said, and changes nothing.
        if ui.add_enabled(!on, Button::new(name.as_str()).selected(*on)).clicked() {
            *chosen = Some(Action::ChangeLevel(Some(*id)));
            ui.close();
        }
    }
}

/// The menu of `groups` on `response`'s right click; the item clicked goes to `chosen`. Free of the
/// app, so a view drawing in a closure that holds it can still offer the menu. `levels` are Change Base Level's.
pub(crate) fn menu(response: &Response, groups: &[Vec<Item>], levels: &Levels, chosen: &mut Option<Action>) {
    response.context_menu(|ui| {
        for (i, group) in groups.iter().filter(|g| !g.is_empty()).enumerate() {
            if i > 0 {
                ui.separator();
            }
            for item in group {
                if item.action == Action::Position {
                    ui.menu_button(t(item.action.label()), |ui| position_choices(ui, chosen));
                    continue;
                }
                if item.action == Action::Order(None) {
                    ui.add_enabled_ui(item.enabled, |ui| {
                        ui.menu_button(t(item.action.label()), |ui| {
                            if let Some(action) = order_menu(ui, false) {
                                *chosen = Some(action);
                            }
                        });
                    });
                    continue;
                }
                if item.action == Action::SelectAllInstances {
                    if let Some(scope) = instances_menu(ui, item.enabled, true) {
                        *chosen = Some(Action::SelectInstances(scope));
                    }
                    continue;
                }
                if item.action == Action::ChangeLevel(None) {
                    ui.add_enabled_ui(item.enabled, |ui| {
                        ui.menu_button(t(item.action.label()), |ui| level_choices(ui, levels, chosen));
                    });
                    continue;
                }
                let label = t(item.action.label());
                if item.action == Action::RemoveConnections {
                    ui.menu_button(t(msg!("Connect")), |ui| {
                        if ui.add_enabled(item.enabled, Button::new(label)).clicked() {
                            *chosen = Some(item.action);
                            ui.close();
                        }
                    });
                    continue;
                }
                let mut button = match item.action {
                    Action::Placement(crate::objects::QuickAction::Turn(degrees)) => Button::new(format!("{label} {degrees}°")),
                    _ => Button::new(label),
                };
                let live = crate::shortcuts::hint_for_label(match item.action {
                    Action::CreateGroup => "Create Group",
                    Action::Ungroup => "Ungroup",
                    _ => item.action.label(),
                });
                if !live.is_empty() {
                    button = button.shortcut_text(live.join(", "));
                } else if let Some(keys) = item.action.shortcut() {
                    button = button.shortcut_text(keys);
                }
                if ui.add_enabled(item.enabled, button).clicked() {
                    *chosen = Some(item.action);
                    ui.close();
                }
            }
        }
    });
}

impl BimApp {
    /// What the menu offers now, in groups: cancelling; what the selection can do; what the view
    /// can (zooming, but not in a schedule).
    pub(crate) fn context_items(&self) -> Vec<Vec<Item>> {
        let some = !self.selection.is_empty();
        let mut first = vec![Item::new(Action::Cancel, some || self.tool != Tool::Modify)];
        if self.finishable() {
            first.insert(0, Item::new(Action::Finish, true));
        }
        if self.picking_pattern_lines() {
            first.insert(0, Item::new(Action::FinishPick, true));
        }
        let mut groups = vec![first];
        if some {
            let m = &self.session.model;
            // A camera picked in a plan: open its 3D view, or delete it.
            let camera = matches!(self.selection.as_slice(), [id] if matches!(m.elements.get(id), Some(openarchistudio_core::model::Element::View3D(_))));
            if self.curtain_mullion_picked() {
                groups.push(vec![Item::new(Action::SelectAlongGrid, true)]);
            }
            if camera {
                groups.push(vec![Item::new(Action::OpenView, true), Item::new(Action::Delete, true)]);
            } else {
                if self.shortcuts.profile == crate::shortcuts::Profile::Archicad
                    && self.sketch.is_none()
                    && matches!(self.sheet, Sheet::Plan(_) | Sheet::Ceiling(_) | Sheet::View3D)
                {
                    let mut common = vec![
                        Item::new(Action::ElementSettings, true),
                        Item::new(Action::Position, true),
                        Item::new(Action::FitSelection, true),
                    ];
                    if self.sheet != Sheet::View3D {
                        common.extend([Item::new(Action::SelectionIn3D, true), Item::new(Action::AllIn3D, true)]);
                    }
                    groups.insert(0, common);
                }
                // An object instance selected: its object, as Revit offers it.
                let object = self.selection.iter().any(|id| m.elements.get(id).is_some_and(|e| e.object_ref().is_some()));
                let mut edits = Vec::new();
                if self.rehost_selected() {
                    edits.push(Item::new(Action::PickNewHost, self.rehost_available()));
                }
                if object {
                    edits.push(Item::new(Action::EditObject, true));
                }
                // One that follows a room has the room's outline.
                if self.boundary_selected() {
                    edits.push(Item::new(Action::EditBoundary, !self.follows_a_room(&self.selection)));
                }
                if self.open_profile_selected().is_some() || self.profiled_wall().is_some() {
                    edits.push(Item::new(Action::EditProfile, true));
                }
                edits.extend([
                    Item::new(Action::EditType, self.type_subject().is_some()),
                    Item::new(
                        Action::SelectAllInstances,
                        self.selection
                            .iter()
                            .filter_map(|id| m.elements.get(*id))
                            .any(|e| openarchistudio_core::selection::instance_type(e).is_some()),
                    ),
                    Item::new(Action::Delete, true),
                ]);
                groups.push(edits);
                // What is pinned stays where it is until it is unpinned.
                let pinned: Vec<bool> = self.selection.iter().map(|id| m.is_pinned(*id)).collect();
                groups.push(vec![Item::new(Action::Pin, pinned.iter().any(|p| !*p)), Item::new(Action::Unpin, pinned.iter().any(|p| *p))]);
                // A selection of one kind groups; a group comes apart, is edited, or gets its excluded members back; a member
                // Tab picked is excluded.
                // A mixed selection groups too: Create Group asks which kind to make of it.
                let groupable = self.groupable().is_some() || {
                    let split = openarchistudio_core::groups::split(&self.session.model, &self.selection);
                    !split.model.is_empty() || !split.detail.is_empty()
                };
                let (grouped, members) = (self.groups_selected(), self.members_selected());
                if self.solid_view() && self.has_solid_selection() {
                    groups.push(vec![
                        Item::new(Action::SolidOperations, true),
                        Item::new(Action::RemoveConnections, self.can_disconnect_solids()),
                    ]);
                }
                let convert = crate::morph::Modify::Convert;
                if self.solid_view() && self.can_modify_morph(crate::morph::Modify::Solidify) {
                    groups.push(vec![Item::new(Action::Morph(None), true)]);
                } else if self.solid_view() && self.can_modify_morph(convert) {
                    groups.push(vec![Item::new(Action::Morph(Some(convert)), true)]);
                }
                if self.order_available() {
                    groups.push(vec![Item::new(Action::Order(None), true)]);
                }
                if self.can_group_selection() || self.can_ungroup_selection() || self.group_suspended {
                    groups.push(vec![
                        Item::new(Action::GroupSelection, self.can_group_selection()),
                        Item::new(Action::UngroupSelection, self.can_ungroup_selection()),
                        Item::new(Action::SuspendGroups, true),
                    ]);
                }
                let compose = !self.selection.is_empty()
                    && !self.object_doc()
                    && self
                        .selection
                        .iter()
                        .all(|id| matches!(m.elements.get(*id), Some(openarchistudio_core::model::Element::Component(_))));
                if compose || groupable || !grouped.is_empty() || !members.is_empty() {
                    let mut items = vec![Item::new(Action::CreateGroup, groupable), Item::new(Action::Ungroup, !grouped.is_empty())];
                    if compose {
                        items.push(Item::new(Action::ComposeObject, true));
                    }
                    if !grouped.is_empty() {
                        items.push(Item::new(Action::EditGroup, grouped.len() == 1 && self.editing_group().is_none()));
                        items.push(Item::new(Action::RestoreExcluded, !self.groups_excluding().is_empty()));
                    }
                    if !members.is_empty() {
                        items.push(Item::new(Action::ExcludeMember, true));
                    }
                    groups.push(items);
                }
            }
            // Walls and runs mitre against what they meet; any of them may refuse (Revit's Disallow
            // Join). Each item is offered when some selected element would change by taking it.
            let joins: Vec<bool> = self
                .selection
                .iter()
                .filter_map(|id| match m.elements.get(*id) {
                    Some(openarchistudio_core::model::Element::Wall(w)) => Some(w.join),
                    Some(e) => e.run().map(|r| r.join),
                    _ => None,
                })
                .collect();
            if !self.linked_cads().is_empty() {
                groups.push(vec![Item::new(Action::ReloadCad, true)]);
            }
            // What the view on screen hides and paints.
            if self.graphic_view().is_some() && !camera {
                groups.push(vec![
                    Item::new(Action::HideElement, true),
                    Item::new(Action::HideCategory, true),
                    Item::new(Action::OverrideGraphics, true),
                ]);
            }
            // What stands on a level may go on another, where it is.
            if openarchistudio_core::relevel::can_change_level(m, &self.selection) {
                groups.push(vec![Item::new(Action::ChangeLevel(None), true)]);
            }
            if !joins.is_empty() {
                groups.push(vec![
                    Item::new(Action::DisallowJoin, joins.iter().any(|j| *j)),
                    Item::new(Action::AllowJoin, joins.iter().any(|j| !*j)),
                ]);
            }
            // A dimension selected alone may have its references edited.
            if let [id] = self.selection.as_slice()
                && let Some(openarchistudio_core::model::Element::Dimension(d)) = m.elements.get(*id)
                && !d.alignment
            {
                groups.push(vec![Item::new(Action::EditDimensionReferences, true)]);
            }
        }
        if self.drawings_available() {
            let drawings = some
                && self.selection.iter().all(|id| {
                    matches!(
                        self.session.model.elements.get(*id),
                        Some(openarchistudio_core::model::Element::Viewport(_) | openarchistudio_core::model::Element::Image(_))
                    )
                });
            if matches!(self.sheet, Sheet::Paper(_)) || drawings {
                let mut actions = vec![Item::new(Action::DrawingManager, true)];
                if drawings {
                    actions.push(Item::new(Action::UpdateDrawings, self.can_update_drawings(&self.selection)));
                }
                groups.push(actions);
            }
        }
        // The clipboard: the selection to it, and it pasted here (by hand, else to the same place).
        if matches!(self.sheet, Sheet::Plan(_) | Sheet::Ceiling(_) | Sheet::Section(_) | Sheet::Paper(_) | Sheet::View3D) {
            groups.push(vec![
                Item::new(Action::Cut, some),
                Item::new(Action::CopyToClipboard, some),
                Item::new(Action::Paste, self.sketch.is_none()),
            ]);
        }
        let zoom = vec![Item::new(Action::ZoomToFit, true), Item::new(Action::ZoomIn, true), Item::new(Action::ZoomOut, true)];
        match self.sheet {
            Sheet::Plan(_) | Sheet::Ceiling(_) | Sheet::Section(_) | Sheet::Paper(_) => groups.push(zoom),
            Sheet::View3D => {
                let ready = self.orbit.camera.is_some() && self.sketch.is_none();
                let m = &self.session.model;
                let documents =
                    m.elements.iter().any(|(_, e)| matches!(e,openarchistudio_core::model::Element::View3D(v) if v.document.is_some()));
                groups.insert(1, vec![Item::new(Action::NewDocument, ready), Item::new(Action::ReplaceDocument, ready && documents)]);
                groups.insert(
                    2,
                    vec![Item::new(Action::Isolate3D, some), Item::new(Action::Reset3D, self.temporary().is_some_and(|v| v.hides()))],
                );
                groups.push(vec![Item::new(Action::WorkPlane, self.sketch.is_none())]);
                groups.push([vec![Item::new(Action::HomeView, true)], zoom].concat());
            }
            Sheet::Schedule(_) | Sheet::Table(_) | Sheet::Object(..) => {}
        }
        if let Some(id) = self.measurable() {
            let mut quick = vec![Item::new(Action::Move(false), true), Item::new(Action::Dimensions, true)];
            if dimensions::length(&self.session.model, id).is_some() {
                quick.push(Item::new(Action::Length, true));
            }
            for group in &mut groups {
                group.retain(|i| {
                    if matches!(i.action, Action::EditBoundary | Action::EditProfile | Action::ChangeLevel(None)) && i.enabled {
                        quick.push(Item::new(i.action, true));
                        false
                    } else {
                        true
                    }
                });
            }
            if self.sheet == Sheet::View3D {
                quick.extend([Item::new(Action::Rotate(false), true), Item::new(Action::Mirror(false), true)]);
            }
            groups.insert(0, quick);
        }
        let actions = self.placement_actions();
        if !actions.is_empty() {
            // The general plan tools take points on a drawing plane. In a 3D
            // view offer only transforms that operate on this placement.
            for group in &mut groups {
                group.retain(|i| i.action != Action::ElementSettings && !(self.sheet == Sheet::View3D && i.action == Action::Position));
            }
            let mut quick: Vec<_> = actions.into_iter().map(|a| Item::new(Action::Placement(a), true)).collect();
            quick.push(Item::new(Action::ElementSettings, true));
            groups.insert(0, quick);
        }
        groups
    }

    /// Do what `action` says.
    pub(crate) fn act(&mut self, action: Action) {
        match action {
            Action::Cancel => self.escape(),
            Action::ElementSettings => self.open_element_settings(),
            Action::Placement(action) => self.placement_action(action),
            Action::Dimensions | Action::Length => self.open_measurements(action == Action::Length),
            Action::CreateSimilar => self.create_similar(),
            Action::LayerSettings => self.layer_settings(),
            Action::SetLayer(layer) => {
                if let Some(view) = self.layer_view() {
                    self.run("layers", serde_json::json!({"view":view,"ids":self.selection,"layer":layer}));
                    self.keep_visible_selection();
                }
            }
            Action::ClearSelection => self.selection.clear(),
            Action::Position => {}
            Action::Move(copy) => self.set_tool(if copy { Tool::Copy(None) } else { Tool::Move(None) }),
            Action::Rotate(copy) => {
                self.rotate_copy = copy;
                self.execute_shortcut_action("Rotate");
            }
            Action::Mirror(copy) => {
                self.mirror_copy = copy;
                self.execute_shortcut_action("Mirror Draw Axis");
            }
            Action::Multiply => self.ac_distribute(true),
            Action::SelectionIn3D => self.selection_in_3d(Some(true)),
            Action::AllIn3D => self.selection_in_3d(None),
            Action::FitSelection => self.ac_fit_selection(),
            Action::Cut => self.clip_request = Some(crate::clipboard::Request::Cut),
            Action::CopyToClipboard => self.clip_request = Some(crate::clipboard::Request::Copy),
            Action::Paste => self.clip_request = Some(crate::clipboard::Request::Paste),
            Action::Finish => self.finish_open_shape(),
            Action::FinishPick => self.finish_pattern_lines(),
            Action::ZoomToFit => self.fit(),
            Action::ZoomIn => self.zoom_view(1.25),
            Action::ZoomOut => self.zoom_view(0.8),
            Action::HomeView => self.home3d(),
            Action::NewDocument => self.document_from_window(false),
            Action::ReplaceDocument => self.document_from_window(true),
            Action::Isolate3D => self.temp_isolate(false),
            Action::Reset3D => self.temp_reset(),
            Action::EditObject => {
                if let Some(f) = self.object_in_hand() {
                    self.edit_object(&f);
                }
            }
            Action::EditBoundary => self.edit_boundary(),
            Action::EditProfile => match self.profiled_wall() {
                Some(id) => self.edit_profile(id),
                None => self.edit_open_profile(),
            },
            Action::EditType => self.edit_type(),
            Action::SelectAllInstances => self.select_all_instances(),
            Action::SelectInstances(scope) => self.select_instances(serde_json::json!({"ids": self.selection}), scope),
            Action::HideElement => self.hide_selection(false),
            Action::HideCategory => self.hide_selection(true),
            Action::OverrideGraphics => self.override_selection(),
            Action::SolidOperations => {
                self.open_solid_operations();
            }
            Action::RemoveConnections => self.disconnect_solids(),
            Action::DrawingManager => self.open_drawing_selection(&self.selection.clone()),
            Action::UpdateDrawings => {
                self.update_selected_drawings();
            }
            Action::Morph(modify) => {
                if let Some(modify) = modify {
                    self.modify_morph(modify);
                }
            }
            Action::Order(op) => {
                if let Some(op) = op {
                    self.order_action(op)
                }
            }
            Action::GroupSelection => self.selection_group_action(true),
            Action::UngroupSelection => self.selection_group_action(false),
            Action::SuspendGroups => self.suspend_groups(),
            Action::CreateGroup => self.create_group(),
            Action::ComposeObject => self.compose_object(),
            Action::Ungroup => self.ungroup(),
            Action::EditGroup => self.edit_group(),
            Action::ExcludeMember => self.exclude_selected(),
            Action::RestoreExcluded => self.restore_excluded(),
            Action::Delete => self.delete(),
            Action::PickNewHost => self.start_rehost(),
            Action::WorkPlane => self.open_work_plane(),
            Action::SelectAlongGrid => self.select_along_grid(),
            Action::ReloadCad => {
                for cad in self.linked_cads() {
                    self.run("reload_cad", serde_json::json!({"cad": cad}));
                }
            }
            Action::OpenView => {
                if let Some(&id) = self.selection.first() {
                    self.open_3d(Some(id));
                }
            }
            Action::DisallowJoin => self.set_joins(false),
            Action::AllowJoin => self.set_joins(true),
            Action::Pin => self.set_pinned(true),
            Action::Unpin => self.set_pinned(false),
            Action::EditDimensionReferences => self.start_dimension_refs_edit(),
            Action::ChangeLevel(None) => {}
            Action::ChangeLevel(Some(level)) => {
                self.run("change_level", serde_json::json!({"ids": self.selection, "level": level}));
            }
        }
    }

    /// The levels Change Base Level lists, low to high, each with its elevation; the one every selected element is on already
    /// marked.
    pub(crate) fn level_choices(&self) -> Levels {
        let m = &self.session.model;
        let on: std::collections::BTreeSet<_> =
            self.selection.iter().filter_map(|id| m.elements.get(*id)).filter_map(|e| m.level_of(e)).collect();
        m.levels()
            .into_iter()
            .map(|(id, l)| {
                let here = on.len() == 1 && on.contains(&m.guid(id));
                (id, format!("{}  ({})", l.name, m.with_unit(l.elevation)), here)
            })
            .collect()
    }

    /// Pin every selected element, or unpin them, as one command; those already as asked are left.
    pub(crate) fn set_pinned(&mut self, pinned: bool) {
        let ids: Vec<openarchistudio_core::model::Id> =
            self.selection.iter().copied().filter(|id| self.session.model.is_pinned(*id) != pinned).collect();
        if !ids.is_empty() {
            self.run(if pinned { "pin" } else { "unpin" }, serde_json::json!({"ids": ids}));
        }
    }

    /// Turn the joins of every selected wall and run off or on, as one command: the flag acts on the
    /// whole element, both ends alike, and is saved with it.
    fn set_joins(&mut self, join: bool) {
        let ids: Vec<openarchistudio_core::model::Id> = self
            .selection
            .iter()
            .copied()
            .filter(|id| {
                self.session
                    .model
                    .elements
                    .get(*id)
                    .is_some_and(|e| matches!(e, openarchistudio_core::model::Element::Wall(_)) || e.run().is_some())
            })
            .collect();
        if !ids.is_empty() {
            self.run("modify", serde_json::json!({"ids": ids, "join": join}));
        }
    }

    /// The linked CAD drawings the selection places, when all it holds are imports of linked drawings; else none.
    fn linked_cads(&self) -> Vec<String> {
        let m = &self.session.model;
        let mut names = Vec::new();
        for id in &self.selection {
            match m.elements.get(*id) {
                Some(openarchistudio_core::model::Element::CadImport(ci)) if m.cads.get(&ci.cad).is_some_and(|c| c.path().is_some()) => {
                    if !names.contains(&ci.cad) {
                        names.push(ci.cad.clone());
                    }
                }
                _ => return Vec::new(),
            }
        }
        names
    }

    /// The menu on a view's `response`, doing what's chosen from it.
    pub(crate) fn context_menu(&mut self, response: &Response) {
        // Computing selection joins, edit scopes and level choices can
        // inspect the model. A drag over a closed menu needs none of them.
        if !response.secondary_clicked() && !response.context_menu_opened() {
            return;
        }
        let groups = self.context_items();
        if plan::applies(self, &groups) {
            plan::menu(self, response, &groups);
            return;
        }
        let levels = self.level_choices();
        let mut chosen = None;
        menu(response, &groups, &levels, &mut chosen);
        if let Some(action) = chosen {
            self.act(action);
        }
    }
}
