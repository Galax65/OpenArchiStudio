//! Project layers are separate from material plies and the layers of imported CAD files.
//! Keys survive renames. A drawing resolves its source view; paper has one independent combination.
use crate::model::{Changed, Element, Guid, Id, Model};
use openarchistudio_i18n::ui_msg;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Combination {
    pub name: String,
    pub hidden: BTreeSet<u32>,
    pub locked: BTreeSet<u32>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub wireframe: BTreeSet<u32>,
    /// Group one is implicit. Group zero disables automatic joins, even
    /// between two walls on the same layer. Combination zero is the model.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub intersection_groups: BTreeMap<u32, u32>,
}
impl Combination {
    pub fn intersection_group(&self, layer: u32) -> u32 {
        self.intersection_groups.get(&layer).copied().unwrap_or(1)
    }
    pub fn set_intersection_group(&mut self, layer: u32, group: u32) {
        if group == 1 {
            self.intersection_groups.remove(&layer);
        } else {
            self.intersection_groups.insert(layer, group);
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub name: String,
    pub folder: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalogue {
    pub layers: BTreeMap<u32, Layer>,
    pub combinations: BTreeMap<u32, Combination>,
}
impl Default for Catalogue {
    fn default() -> Self {
        let layers = [
            (0, "General", ""),
            (1, "Walls", ui_msg!("Building")),
            (2, "Floors", ui_msg!("Building")),
            (3, "Roofs", ui_msg!("Building")),
            (4, "Stairs", ui_msg!("Building")),
            (5, "Structure", ui_msg!("Building")),
            (6, "Furniture", ui_msg!("Interior")),
            (7, ui_msg!("Equipment"), ui_msg!("Interior")),
            (8, "Annotations", ui_msg!("Documentation")),
            (9, ui_msg!("Drawings"), ui_msg!("Documentation")),
            (10, ui_msg!("Site"), ui_msg!("Site")),
            (11, ui_msg!("Zones"), ui_msg!("Documentation")),
        ]
        .into_iter()
        .map(|(id, name, folder)| (id, Layer { name: name.into(), folder: folder.into() }))
        .collect();
        let combinations = [
            (0, ui_msg!("All layers"), vec![]),
            (1, ui_msg!("Working plans"), vec![10]),
            (2, ui_msg!("Structural plans"), vec![6, 7, 10, 11]),
            (3, ui_msg!("Furnishing plans"), vec![3, 10, 11]),
            (4, ui_msg!("Presentation"), vec![8, 11]),
        ]
        .into_iter()
        .map(|(id, name, hidden)| (id, Combination { name: name.into(), hidden: hidden.into_iter().collect(), ..Combination::default() }))
        .collect();
        Self { layers, combinations }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Book {
    #[serde(skip_serializing_if = "crate::selection_groups::Groups::is_empty")]
    pub groups: std::sync::Arc<crate::selection_groups::Groups>,
    #[serde(skip_serializing_if = "crate::graphic_overrides::Book::is_empty")]
    pub overrides: crate::graphic_overrides::Book,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub symbols: BTreeMap<Guid, PlanSymbol>,
    pub catalogue: Catalogue,
    pub members: BTreeMap<Guid, u32>,
    /// A shared stacking order across visible layers, independent of elevation.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub display_order: BTreeMap<Guid, u8>,
    pub layout: u32,
}
/// Plan representation of a placed object or insert. This never changes the
/// cutter in the model or the geometry used in sections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stories {
    Home,
    HomeAbove,
    HomeBelow,
    HomeAdjacent,
    Above,
    Below,
    All,
    #[default]
    Relevant,
}
impl Stories {
    pub fn visible(self, m: &Model, home: Guid, level: Guid, relevant: bool) -> bool {
        match self {
            Self::Relevant => relevant,
            Self::All => true,
            Self::Home => home == level,
            Self::HomeAbove | Self::HomeBelow | Self::HomeAdjacent if home == level => true,
            other => {
                let levels = m.levels();
                let at = |guid| levels.iter().position(|(id, _)| m.guid(*id) == guid);
                let (Some(a), Some(b)) = (at(home), at(level)) else {
                    return false;
                };
                match other {
                    Self::HomeAbove | Self::Above => b == a + 1,
                    Self::HomeBelow | Self::Below => a == b + 1,
                    Self::HomeAdjacent => a.abs_diff(b) == 1,
                    _ => false,
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Representation {
    Projected,
    #[default]
    ProjectedOverhead,
    Symbolic,
    Overhead,
    /// Of a shell: the lines of its outline alone, without what the plan's plane cuts of it.
    Outlines,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlanSymbol {
    pub stories: Stories,
    /// Only for global plan markers without a model level (e.g. a grid).
    /// A wall or opening always follows the current level of its owner.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marker_level: Option<Guid>,
    pub display: Representation,
    pub fill_pen: Option<u8>,
    pub pen: Option<u8>,
    pub line_style: Option<String>,
}

impl Book {
    pub fn is_default(&self) -> bool {
        self.members.is_empty()
            && self.groups.is_empty()
            && self.overrides.is_empty()
            && self.symbols.is_empty()
            && self.display_order.is_empty()
            && self.layout == 0
            && self.catalogue == Catalogue::default()
    }
    pub fn validate(&self, m: &Model) -> Result<(), String> {
        self.overrides.validate()?;
        if self
            .symbols
            .values()
            .any(|s| s.pen == Some(0) || s.fill_pen == Some(0) || s.line_style.as_ref().is_some_and(|k| !m.line_styles.contains_key(k)))
        {
            return Err("Invalid symbol pen or line style".into());
        }
        if self.display_order.values().any(|k| !(1..=14).contains(k)) {
            return Err("Display order must be between 1 and 14".into());
        }
        let c = &self.catalogue;
        let mut names = BTreeSet::new();
        if (0..=11).any(|k| !c.layers.contains_key(&k))
            || c.layers.values().any(|l| l.name.trim().is_empty() || !names.insert(l.name.trim().to_lowercase()))
        {
            return Err("Missing standard layer or duplicate layer name".into());
        }
        names.clear();
        if !c.combinations.contains_key(&0)
            || !c.combinations.contains_key(&self.layout)
            || c.combinations.iter().any(|(id, v)| {
                v.name.trim().is_empty()
                    || !names.insert(v.name.trim().to_lowercase())
                    || (*id == 0 && (!v.hidden.is_empty() || !v.locked.is_empty() || !v.wireframe.is_empty()))
                    || v.hidden
                        .iter()
                        .chain(&v.locked)
                        .chain(&v.wireframe)
                        .chain(v.intersection_groups.keys())
                        .any(|l| *l == 0 || !c.layers.contains_key(l))
            })
        {
            return Err("Invalid layer combination or duplicate name".into());
        }
        if self.members.values().any(|l| !c.layers.contains_key(l))
            || m.elements
                .values()
                .filter_map(crate::graphics::graphics_of_element)
                .any(|g| !c.combinations.contains_key(&g.layer_combination))
            || m.elements
                .values()
                .any(|e| matches!(e, Element::Schedule(sc) if sc.layer_combination.is_some_and(|k| !c.combinations.contains_key(&k))))
        {
            return Err("This layer or combination is in use".into());
        }
        Ok(())
    }
}
pub fn automatic(e: &Element) -> u32 {
    match e.category() {
        "wall" | "door" | "window" => 1,
        "floor" | "ceiling" => 2,
        "roof" | "shell" => 3,
        "stair" | "railing" | "ramp" => 4,
        "column" | "beam" | "foundation" | "rebar" | "framing" => 5,
        "component" | "furniture" => 6,
        "pipe" | "duct" | "conduit" | "equipment" | "wire" => 7,
        "text" | "note" | "dimension" | "tag" | "line" | "detail" | "region" | "annotation" | "grid" | "spot" | "leader" => 8,
        "viewport" | "image" => 9,
        "topography" | "toposolid" | "site" | "terrain" => 10,
        "room" | "space" => 11,
        _ => 0,
    }
}
impl Model {
    pub fn plan_symbol(&self, id: Id) -> Option<&PlanSymbol> {
        if self.project_layers.symbols.is_empty() {
            return None;
        }
        self.project_layers.symbols.get(&self.guid(id))
    }
    pub fn plan_home(&self, id: Id, view: Option<Id>) -> Option<Guid> {
        let e = self.elements.get(id)?;
        match e {
            Element::PlanView(_) => None,
            Element::Dimension3D(d) => self.plan_level(d.view).map(|l| self.guid(l)),
            Element::Grid(_)
            | Element::RefPlane(_)
            | Element::Section(_)
            | Element::Elevation(_)
            | Element::ScopeBox(_)
            | Element::Link(_) => self
                .plan_symbol(id)
                .and_then(|s| s.marker_level)
                .filter(|l| self.level(*l).is_some())
                .or_else(|| view.and_then(|v| self.plan_level(v)).map(|l| self.guid(l))),
            Element::Tag(_) => self.annotation_plan(e).and_then(|v| self.plan_level(v)).map(|l| self.guid(l)).or_else(|| self.level_of(e)),
            _ => self.level_of(e),
        }
    }

    pub fn plan_stories(&self, id: Id) -> Stories {
        self.plan_symbol(id).map(|s| s.stories).unwrap_or_else(|| match self.elements.get(id) {
            Some(Element::Floor(f)) if f.home_plan_only => Stories::Home,
            _ => Stories::Relevant,
        })
    }

    /// Apply story restrictions after view filters and before drawing and picking.
    /// Restrict the wall's inserts too, without changing geometry, layers or 3D views.
    pub(crate) fn hidden_on_story(&self, level: Guid) -> BTreeSet<Id> {
        let mut hidden = BTreeSet::new();
        for (guid, s) in &self.project_layers.symbols {
            if matches!(s.stories, Stories::Relevant | Stories::All) {
                continue;
            }
            let Some(id) = self.elements.id(*guid) else { continue };
            let Some(home) = self.plan_home(id, None) else { continue };
            if !s.stories.visible(self, home, level, true) {
                hidden.insert(id);
                if matches!(self.elements.get(id), Some(Element::Wall(_) | Element::Stair(_) | Element::Ramp(_))) {
                    hidden.extend(self.lookup().referrers(guid).filter(|&child| self.host_of(child) == Some(id)));
                }
            }
        }
        hidden
    }
    pub fn layer_owner(&self, id: Id) -> Id {
        let on_wall = match self.elements.get(id) {
            Some(Element::Window(_) | Element::Door(_)) => true,
            // A pure void has no separate visible body. Follow the actual
            // host when the wall moves between layers or the cut is rehosted.
            Some(Element::Component(c)) if c.host.is_some() => {
                self.objects.get(&c.object).is_some_and(|o| !o.forms.is_empty() && o.forms.iter().all(|f| f.void) && o.symbols.is_empty())
            }
            _ => false,
        };
        if on_wall
            && let Some(host) = self.host_of(id)
            && matches!(self.elements.get(host), Some(Element::Wall(_)))
        {
            return host;
        }
        id
    }
    pub fn project_layer(&self, id: Id) -> u32 {
        let id = self.layer_owner(id);
        self.project_layers.members.get(&self.guid(id)).copied().unwrap_or_else(|| self.elements.get(id).map_or(0, automatic))
    }
    pub fn layer_combination(&self, view: Id) -> u32 {
        if self.sheet(view).is_some() {
            self.project_layers.layout
        } else if let Some(Element::Schedule(sc)) = self.elements.get(view) {
            sc.layer_combination.unwrap_or(0)
        } else {
            crate::graphics::graphics_of(self, view).map_or(0, |g| g.layer_combination)
        }
    }
    pub(crate) fn layers_join(&self, combination: u32, a: Id, b: Id) -> bool {
        let Some(c) = self.project_layers.catalogue.combinations.get(&combination) else { return true };
        if c.intersection_groups.is_empty() {
            return true;
        }
        let group = c.intersection_group(self.project_layer(a));
        group != 0 && group == c.intersection_group(self.project_layer(b))
    }
    pub fn layer_state(&self, view: Id) -> Option<&Combination> {
        self.project_layers.catalogue.combinations.get(&self.layer_combination(view))
    }
    pub fn layer_visible(&self, view: Id, id: Id) -> bool {
        self.layer_state(view).is_none_or(|c| c.hidden.is_empty() || !c.hidden.contains(&self.project_layer(id)))
    }
}

pub fn assignable(e: &Element) -> bool {
    !matches!(e, Element::Sheet(_))
        && crate::graphics::graphics_of_element(e).is_none()
        && (crate::graphics::drawn(e.category())
            || matches!(
                e,
                Element::Viewport(_) | Element::Component(_) | Element::Annotation(_) | Element::Image(_) | Element::Dimension3D(_)
            ))
}

// Locks are scoped to the view in which the user is editing. Validate actual changes,
// including deletions through hosts, before the engine commits its undo step.
pub(crate) fn keep(s: &mut crate::engine::Session, before: &Model, first: Id, cmd: &str) -> Result<(), String> {
    let (view, target) = s.layer_context;
    let active = view.and_then(|id| before.layer_state(id));
    if let Some(state) = active.filter(|c| !c.locked.is_empty())
        && cmd != "layers"
    {
        let changed = match s.model.elements.changed_since(&before.elements) {
            Changed::Ids(ids) => ids,
            Changed::All => before.elements.keys().copied().collect(),
        };
        for id in changed {
            if let Some(old) = before.elements.get(id)
                && assignable(old)
                && state.locked.contains(&before.project_layer(id))
                && s.model.elements.get(id) != Some(old)
            {
                return Err(format!("Layer locked: {}", before.project_layers.catalogue.layers[&before.project_layer(id)].name));
            }
        }
    }
    if !s.model.project_layers.members.is_empty() && s.model.project_layers.members.keys().any(|g| s.model.elements.id(*g).is_none()) {
        let m = s.model_mut();
        m.project_layers.members.retain(|g, _| m.elements.id(*g).is_some());
    }
    if s.model.project_layers.display_order.keys().any(|g| s.model.elements.id(*g).is_none()) {
        let m = s.model_mut();
        m.project_layers.display_order.retain(|g, _| m.elements.id(*g).is_some());
    }
    if s.model.project_layers.overrides.element_filters.keys().any(|g| s.model.elements.id(*g).is_none()) {
        let m = s.model_mut();
        m.project_layers.overrides.element_filters.retain(|g, _| m.elements.id(*g).is_some());
    }
    if s.model.project_layers.overrides.drawing_filters.keys().any(|g| s.model.elements.id(*g).is_none()) {
        let m = s.model_mut();
        m.project_layers.overrides.drawing_filters.retain(|g, _| m.elements.id(*g).is_some());
    }
    if s.model.project_layers.overrides.assigned.keys().any(|g| s.model.elements.id(*g).is_none()) {
        let m = s.model_mut();
        m.project_layers.overrides.assigned.retain(|g, _| m.elements.id(*g).is_some());
    }
    // Duplicating a view preserves the source annotations' layers, including hidden ones.
    if view.is_none() || first >= s.model.next_id || matches!(cmd, "layers" | "duplicate_view") {
        return Ok(());
    }
    let mut add = Vec::new();
    for id in first..s.model.next_id {
        let Some(_) = s.model.elements.get(id).filter(|e| assignable(e)) else { continue };
        if s.model.layer_owner(id) != id {
            if active.is_some_and(|c| c.locked.contains(&s.model.project_layer(id))) {
                return Err("Layer of host wall is locked".into());
            }
            continue;
        }
        let layer = target.filter(|k| s.model.project_layers.catalogue.layers.contains_key(k)).unwrap_or_else(|| s.model.project_layer(id));
        if active.is_some_and(|c| c.locked.contains(&layer) || c.hidden.contains(&layer)) {
            return Err(format!("Layer hidden or locked: {}", s.model.project_layers.catalogue.layers[&layer].name));
        }
        if target.is_some() {
            add.push((s.model.guid(id), layer));
        }
    }
    if !add.is_empty() {
        s.model_mut().project_layers.members.extend(add);
    }
    Ok(())
}
