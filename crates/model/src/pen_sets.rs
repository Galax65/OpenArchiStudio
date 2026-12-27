//! Named indexed ink palettes. A pen number and a native line weight are
//! distinct. The layout book never recolours the contents of a viewport.

use crate::model::Element;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Key;
use crate::model::MAX_TEXT;
use crate::model::Model;
use crate::render::Prim;
use crate::render::Rgb;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

pub mod starters;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub rgb: [u8; 3],
    pub mm: f64,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Set {
    pub name: String,
    pub pens: Vec<Entry>,
}

impl Set {
    pub fn new(name: String) -> Self {
        starters::plan(name)
    }
    pub fn entry(&self, index: u8) -> Option<&Entry> {
        self.pens.get(usize::from(index.checked_sub(1)?))
    }
}

pub type Catalogue = BTreeMap<u32, Arc<Set>>;

/// The pens of a view that no set is applied to.
pub fn standard() -> &'static Arc<Set> {
    static SET: std::sync::OnceLock<Arc<Set>> = std::sync::OnceLock::new();
    SET.get_or_init(|| Arc::new(Set::new("Line Weights".into())))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Book {
    pub sets: Catalogue,
    pub model: u32,
    pub layout: u32,
    /// View and drawing GUIDs. No drawing entry means inherit the source view.
    pub assigned: BTreeMap<Guid, u32>,
    /// Optional explicit colour pen for an element, independent of the set.
    pub numbers: BTreeMap<Guid, u8>,
    /// A filled region can stroke its boundary independently of its fill.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub outlines: BTreeMap<Guid, u8>,
    /// Uncut contours in plan and projection. A section uses its own pen.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub projected: BTreeMap<Guid, u8>,
}

impl Book {
    pub fn is_default(&self) -> bool {
        self.sets.is_empty()
            && self.model == 0
            && self.layout == 0
            && self.assigned.is_empty()
            && self.numbers.is_empty()
            && self.outlines.is_empty()
            && self.projected.is_empty()
    }
    pub fn validate(&self) -> Result<(), String> {
        let mut names = BTreeSet::new();
        for (id, set) in &self.sets {
            let name = set.name.trim();
            if *id == 0 || name.is_empty() || name.chars().count() > MAX_TEXT || !names.insert(name.to_lowercase()) {
                return Err("Pen sets require distinct names and positive IDs".into());
            }
            if set.pens.len() != 255 || set.pens.iter().any(|e| !(0.0..=100.0).contains(&e.mm) || e.description.chars().count() > MAX_TEXT)
            {
                return Err(format!("{} requires 255 pens from 0 to 100 mm", set.name));
            }
        }
        if [self.model, self.layout].into_iter().any(|key| key != 0 && !self.sets.contains_key(&key))
            || self.assigned.values().any(|key| !self.sets.contains_key(key))
            || self.numbers.values().chain(self.outlines.values()).chain(self.projected.values()).any(|n| *n == 0)
        {
            return Err("Unknown pen or pen set in use".into());
        }
        Ok(())
    }
    pub fn in_use(&self, key: u32) -> bool {
        self.layout == key || self.model == key || self.assigned.values().any(|v| *v == key)
    }
    pub fn ordered(&self) -> Vec<(u32, &Set)> {
        let mut sets: Vec<_> = self.sets.iter().map(|(i, s)| (*i, s.as_ref())).collect();
        sets.sort_by_cached_key(|(_, s)| s.name.to_lowercase());
        sets
    }
}

impl Model {
    pub fn pen_set(&self, target: impl Key) -> u32 {
        if self.sheet(target).is_some() {
            return self.pen_sets.layout;
        }
        let id = self.guid(target);
        if let Some(&key) = self.pen_sets.assigned.get(&id) {
            return key;
        }
        if let Some(Element::Viewport(v)) = self.elements.get(id) {
            return self.pen_sets.assigned.get(&v.view).copied().unwrap_or(self.pen_sets.model);
        }
        self.pen_sets.model
    }
    /// The pens view `target` draws with, or the model's views without one: what a pen's number means there.
    pub fn pens(&self, target: Option<Id>) -> &Arc<Set> {
        self.pens_of(target.map_or(self.pen_sets.model, |id| self.pen_set(id)))
    }
    /// Pen set `key`, or the standard one when the project has none under it.
    pub fn pens_of(&self, key: u32) -> &Arc<Set> {
        self.pen_sets.sets.get(&key).unwrap_or_else(|| standard())
    }
    pub fn element_pen(&self, id: Id) -> Option<u8> {
        self.pen_sets.numbers.get(&self.guid(id)).copied()
    }
    pub fn projection_pen(&self, id: Id) -> Option<u8> {
        self.pen_sets.projected.get(&self.guid(id)).copied()
    }
}

pub fn apply(prim: &mut Prim, e: &Entry, k: f32, fill: bool) {
    let [r, g, b] = e.rgb;
    let ink = Rgb(r, g, b);
    match prim {
        Prim::Line { color, width, .. } => {
            *color = ink;
            *width = e.mm as f32 * k;
        }
        Prim::Fill { color, .. } if fill => *color = ink,
        Prim::Text { fallback, .. } if fill => {
            for p in fallback {
                apply(p, e, k, true)
            }
        }
        _ => {}
    }
}
