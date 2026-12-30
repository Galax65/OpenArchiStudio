//! Project layers are separate from material plies and the layers of imported CAD files.
//! Keys survive renames. A drawing resolves its source view; paper has one independent combination.

use crate::model::Element;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Model;
use openarchistudio_i18n::ui_msg;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Combination {
    pub name: String,
    /// The switches of one view alone, as they are set in it: no combination to choose, and listed nowhere else.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub custom: bool,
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
    /// For the standard layers the project hasn't, those of its own that what would go on them goes on ([`automatic`]): a file
    /// with layers of its own is read with those alone.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stand_ins: BTreeMap<u32, u32>,
}

impl Catalogue {
    /// Standard layer `key`, or the one that stands in for it; layer 0 is always there.
    pub fn standard(&self, key: u32) -> u32 {
        if self.layers.contains_key(&key) {
            return key;
        }
        self.stand_ins.get(&key).copied().filter(|k| self.layers.contains_key(k)).unwrap_or(0)
    }

    /// The combinations there are to choose, and the one a view has of its own, if `current` is one.
    pub fn choices(&self, current: u32) -> impl Iterator<Item = (u32, &Combination)> {
        self.combinations.iter().map(|(k, c)| (*k, c)).filter(move |(k, c)| !c.custom || *k == current)
    }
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
        Self { layers, combinations, stand_ins: BTreeMap::new() }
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
    /// Of a shell or a morph: the lines of its outline alone, without what the plan's plane cuts of it.
    Outlines,
    /// Of a morph: what the plan's plane cuts of it alone.
    Cut,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlanSymbol {
    pub stories: Stories,
    /// Project this element down to the plan's absolute display limit, if set.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub absolute_limit: bool,
    /// The hosted roof window uses the skylight controls of a view.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub skylight: bool,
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
        if !c.layers.contains_key(&0)
            || (1..=11).any(|k| !c.layers.contains_key(&k) && !c.stand_ins.contains_key(&k))
            || c.stand_ins.iter().any(|(k, v)| !(1..=11).contains(k) || !c.layers.contains_key(v))
            || c.layers.values().any(|l| l.name.trim().is_empty() || !names.insert(l.name.trim().to_lowercase()))
        {
            return Err("Missing standard layer or duplicate layer name".into());
        }
        names.clear();
        if !c.combinations.contains_key(&0)
            || !c.combinations.contains_key(&self.layout)
            || c.combinations.iter().any(|(id, v)| {
                v.name.trim().is_empty()
                    || (!v.custom && !names.insert(v.name.trim().to_lowercase()))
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
        "component" | "furniture" | "morph" => 6,
        "pipe" | "duct" | "conduit" | "equipment" | "wire" => 7,
        "text" | "note" | "dimension" | "tag" | "line" | "detail" | "region" | "annotation" | "grid" | "spot" | "leader" => 8,
        "viewport" | "image" => 9,
        "topography" | "toposolid" | "site" | "terrain" => 10,
        "room" | "space" => 11,
        _ => 0,
    }
}

impl Element {
    pub fn has_projection_limit(&self) -> bool {
        matches!(
            self,
            Element::Wall(_)
                | Element::Column(_)
                | Element::StructuralColumn(_)
                | Element::Beam(_)
                | Element::Shell(_)
                | Element::Morph(_)
                | Element::Roof(_)
        )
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
        self.project_layers
            .members
            .get(&self.guid(id))
            .copied()
            .unwrap_or_else(|| self.project_layers.catalogue.standard(self.elements.get(id).map_or(0, automatic)))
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
    /// Forget the views' own switches no view has any more.
    pub fn drop_custom_combinations(&mut self) {
        let c = &self.project_layers.catalogue.combinations;
        if !c.values().any(|v| v.custom) {
            return;
        }
        let mut used = BTreeSet::from([0, self.project_layers.layout]);
        for e in self.elements.values() {
            used.extend(crate::graphics::graphics_of_element(e).map(|g| g.layer_combination));
            if let Element::Schedule(sc) = e {
                used.extend(sc.layer_combination.into_iter().chain(sc.contact_layers));
            }
        }
        self.project_layers.catalogue.combinations.retain(|k, v| !v.custom || used.contains(k));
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
