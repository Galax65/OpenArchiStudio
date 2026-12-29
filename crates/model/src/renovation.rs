//! Renovation filters are project phase filters with per-status drawing
//! options. The exchange order is existing, new, demolished. The UI shows
//! demolition before new construction.

use crate::graphics;
use crate::graphics::Graphics;
use crate::model::Element;
use crate::model::Guid;
use crate::model::Model;
use crate::phasing;
use crate::phasing::PhaseFilter;
use crate::phasing::Presentation;
use crate::phasing::Status;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

pub const ORDER: [Status; 3] = [Status::Existing, Status::New, Status::Demolished];

pub const HIDE_MARKERS: u16 = 2;

pub const HIDE_SYMBOL: u16 = 4;

pub const HIDE_ROOMS: u16 = 8;

pub const HIDE_OBJECTS: u16 = 16;

pub const SOLID: u16 = 32;

pub const NO_JOIN: u16 = 64;

pub const TRANSPARENT: u16 = 128;

pub const CROSS: u16 = 256;

pub const KEEP_NOTES: u16 = 512;

pub const KEEP_DRAFTING: u16 = 1024;

pub const DEMOLISH_INFILL: u16 = 2048;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Guid>,
    pub available: [u16; 3],
    pub checked: [u16; 3],
}

impl Default for Options {
    fn default() -> Self {
        Self { source: None, available: [1634, 1536, 4094], checked: [KEEP_NOTES; 3] }
    }
}

impl PhaseFilter {
    pub fn flags(&self, status: Status) -> u16 {
        let Some(opts) = &self.renovation else { return 0 };
        if self.of(status) == Presentation::NotDisplayed {
            return 0;
        }
        ORDER.iter().position(|&s| s == status).map_or(0, |i| opts.checked[i] & opts.available[i])
    }
    pub fn disallows(&self, status: Status, e: &Element) -> bool {
        let mask = self.flags(status);
        match e {
            Element::Room(_) => mask & HIDE_ROOMS != 0,
            Element::Component(_) => mask & HIDE_OBJECTS != 0,
            Element::Tag(_) => mask & HIDE_MARKERS != 0,
            _ => false,
        }
    }
    pub fn from_codes(codes: [usize; 3], options: Options) -> Result<Self, String> {
        let mut filter = Self { renovation: Some(options), temporary: Presentation::NotDisplayed, ..Default::default() };
        for (s, n) in ORDER.into_iter().zip(codes) {
            filter.set(
                s,
                match n {
                    0 => Presentation::ByCategory,
                    1 => Presentation::Overridden,
                    2 => Presentation::NotDisplayed,
                    _ => return Err(format!("invalid renovation action {n}")),
                },
            );
        }
        Ok(filter)
    }
    pub fn renovation_xml(&self, name: &str) -> String {
        let name = quick_xml::escape::escape(name);
        let mut xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="no" ?>
<PlanTypeValue Mv="3" Sv="0">
    <CustomCategoryValue Mv="1" Sv="1">
        <GeneratedId>true</GeneratedId>
        <Visible>true</Visible>
        <UsableAsCriteria>true</UsableAsCriteria>
        <Name>{name}</Name>
    </CustomCategoryValue>
    <FilterSize>3</FilterSize>
    <Filter>
"#
        );
        for s in ORDER {
            let code = match self.of(s) {
                Presentation::ByCategory => 0,
                Presentation::Overridden => 1,
                Presentation::NotDisplayed => 2,
            };
            xml.push_str(&format!("        <FilterValue>{code}</FilterValue>\n"));
        }
        xml.push_str("        <ExtraOverrideSize>3</ExtraOverrideSize>\n        <ExtraOverride>\n");
        let o = self.renovation.clone().unwrap_or_default();
        for (a, b) in o.available.into_iter().zip(o.checked) {
            xml.push_str(&format!("            <ExtraOverrideSize>2</ExtraOverrideSize>\n            <ExtraOverrideValue>{a}</ExtraOverrideValue>\n            <ExtraOverrideValue>{b}</ExtraOverrideValue>\n"));
        }
        xml.push_str("        </ExtraOverride>\n    </Filter>\n</PlanTypeValue>\n");
        xml
    }
}

pub fn parse_xml(xml: &str) -> Result<(String, PhaseFilter), String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| e.to_string())?;
    let invalid = "invalid renovation filter";
    let root = doc.root_element();
    fn child<'a, 'b>(node: roxmltree::Node<'a, 'b>, tag: &str) -> Option<roxmltree::Node<'a, 'b>> {
        node.children().find(|c| c.has_tag_name(tag))
    }
    let name = child(root, "CustomCategoryValue").and_then(|v| child(v, "Name")).and_then(|n| n.text()).ok_or(invalid)?.trim();
    let filter = child(root, "Filter").ok_or(invalid)?;
    let opts = child(filter, "ExtraOverride").ok_or(invalid)?;
    let numbers = |node: roxmltree::Node<'_, '_>, tag: &str| {
        node.children()
            .filter(|c| c.has_tag_name(tag))
            .map(|n| n.text().unwrap_or("").trim().parse::<u16>().map_err(|_| invalid))
            .collect::<Result<Vec<_>, _>>()
    };
    if !root.has_tag_name("PlanTypeValue")
        || name.is_empty()
        || name.contains(['\n', '\r'])
        || numbers(root, "FilterSize")? != [3]
        || numbers(filter, "ExtraOverrideSize")? != [3]
        || numbers(opts, "ExtraOverrideSize")? != [2; 3]
    {
        return Err(invalid.into());
    }
    let codes: [u16; 3] = numbers(filter, "FilterValue")?.try_into().map_err(|_| invalid)?;
    let [a, b, c, d, e, f]: [u16; 6] = numbers(opts, "ExtraOverrideValue")?.try_into().map_err(|_| invalid)?;
    Ok((name.into(), PhaseFilter::from_codes(codes.map(usize::from), Options { source: None, available: [a, c, e], checked: [b, d, f] })?))
}

impl Model {
    pub fn renovation_name(&self, key: Guid) -> Option<&str> {
        let view = match self.elements.get(key) {
            Some(Element::Viewport(v)) => {
                if let Some(name) = self.project_layers.overrides.drawing_filters.get(&key) {
                    return (!name.is_empty()).then_some(name.as_str());
                }
                v.view
            }
            _ => key,
        };
        let g = graphics::graphics_of(self, view)?;
        if let Some(name) = g.controlled_by(self, graphics::Group::Phase) {
            return self.view_templates.get(name)?.graphics.phase_filter.as_deref();
        }
        g.phase_filter.as_deref()
    }
    pub fn restricted_in(&self, id: crate::model::Id, g: &Graphics) -> bool {
        let map = &self.project_layers.overrides.element_filters;
        !map.is_empty() && g.phase_filter.as_ref().is_some_and(|active| map.get(&self.guid(id)).is_some_and(|only| only != active))
    }
    pub fn renovation_for(&self, key: Guid) -> Option<&PhaseFilter> {
        self.phase_filters.get(self.renovation_name(key)?)
    }
    pub fn renovation_flags(&self, g: &Graphics, e: &Element) -> u16 {
        let Some(f) = g.phase_filter.as_ref().and_then(|n| self.phase_filters.get(n)) else { return 0 };
        let at = g.phase.as_deref().and_then(|n| phasing::index(self, n)).unwrap_or(self.phases.len().saturating_sub(1));
        phasing::status(self, e, at).map_or(0, |s| f.flags(s))
    }
}

impl Model {
    pub fn set_renovation(
        &mut self,
        catalogue: Option<BTreeMap<String, PhaseFilter>>,
        renamed: BTreeMap<String, String>,
        assignment: Option<(Guid, Option<String>)>,
    ) -> Result<(), String> {
        let filters = catalogue.as_ref().unwrap_or(&self.phase_filters);
        let mut names = BTreeSet::new();
        if filters.len() > phasing::MAX_PHASE_FILTERS
            || filters
                .keys()
                .any(|n| n.is_empty() || n.trim() != n || n.len() > 1024 || n.contains(['\n', '\r']) || !names.insert(n.to_lowercase()))
        {
            return Err("invalid or duplicate renovation filter name".into());
        }
        let mut destinations = BTreeSet::new();
        for (old, new) in &renamed {
            if !self.phase_filters.contains_key(old) || !filters.contains_key(new) || !destinations.insert(new) {
                return Err("invalid renovation filter rename".into());
            }
        }
        if let Some((id, set)) = &assignment {
            if !matches!(self.elements.get(*id), Some(Element::Viewport(_))) {
                let g = graphics::graphics_of(self, *id).ok_or("expected view or drawing")?;
                if let Some(name) = g.controlled_by(self, graphics::Group::Phase) {
                    return Err(format!("phase controlled by {name}"));
                }
            }
            if let Some(name) = set
                && !name.is_empty()
                && !filters.contains_key(name)
            {
                return Err(format!("unknown renovation filter {name}"));
            }
        }
        if catalogue.is_some() || !renamed.is_empty() {
            for name in self
                .elements
                .values()
                .filter_map(graphics::graphics_of_element)
                .chain(self.view_templates.values().map(|t| &t.graphics))
                .filter_map(|g| g.phase_filter.as_ref())
                .chain(self.project_layers.overrides.drawing_filters.values())
                .chain(self.project_layers.overrides.element_filters.values())
            {
                if !name.is_empty() && !filters.contains_key(renamed.get(name).unwrap_or(name)) {
                    return Err(format!("renovation filter {name} is in use"));
                }
            }
            if !renamed.is_empty() {
                let overrides = &mut self.project_layers.overrides;
                for name in self
                    .elements
                    .values_mut()
                    .filter_map(graphics::graphics_mut)
                    .chain(self.view_templates.values_mut().map(|t| &mut t.graphics))
                    .filter_map(|g| g.phase_filter.as_mut())
                    .chain(overrides.drawing_filters.values_mut())
                    .chain(overrides.element_filters.values_mut())
                {
                    if let Some(next) = renamed.get(name) {
                        *name = next.clone()
                    }
                }
            }
            if let Some(filters) = catalogue {
                self.phase_filters = filters;
            }
        }
        if let Some((id, value)) = assignment {
            if matches!(self.elements.get(id), Some(Element::Viewport(_))) {
                let map = &mut self.project_layers.overrides.drawing_filters;
                if let Some(name) = value {
                    map.insert(id, name);
                } else {
                    map.remove(&id);
                }
            } else if let Some(g) = self.elements.get_mut(id).and_then(graphics::graphics_mut) {
                g.phase_filter = value.filter(|n| !n.is_empty());
            }
        }
        Ok(())
    }
}
