//! Named indexed ink palettes. Line weights remain the fallback when no
//! set is active. The layout book never recolours the contents of a viewport.
use crate::{
    model::{Element, Guid, Id, Key, MAX_TEXT, Model},
    render::{Drawing, Prim, Rgb},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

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
    /// An original neutral palette for projects that start with line weights.
    pub fn new(name: String) -> Self {
        let pens = (1..=255u8)
            .map(|i| {
                let weight = crate::pen::Pen((i - 1) % 16 + 1);
                let shade = if i <= 16 { 25 } else { (i - 17).saturating_add(16) };
                Entry { rgb: [shade; 3], mm: weight.mm(), description: String::new() }
            })
            .collect();
        Self { name, pens }
    }
    pub fn entry(&self, index: u8) -> Option<&Entry> {
        self.pens.get(usize::from(index.checked_sub(1)?))
    }
}

pub type Catalogue = BTreeMap<u32, Arc<Set>>;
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
}

impl Book {
    pub fn is_default(&self) -> bool {
        self.sets.is_empty() && self.model == 0 && self.layout == 0 && self.assigned.is_empty() && self.numbers.is_empty()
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
            || self.numbers.values().any(|n| *n == 0)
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
    pub fn element_pen(&self, id: Id) -> Option<u8> {
        self.pen_sets.numbers.get(&self.guid(id)).copied()
    }
}

fn apply(prim: &mut Prim, e: &Entry, k: f32, fill: bool) {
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
impl Drawing {
    pub(crate) fn apply_set(&mut self, m: &Model, key: u32, layout: bool) {
        let Some(set) = m.pen_sets.sets.get(&key) else { return };
        let k = self.paper_density();
        let mut prev = None;
        let mut number = None;
        let mut viewport = false;
        let mut fillable = false;
        for ((p, &owner), &weight) in self.prims.iter_mut().zip(&self.owners).zip(&self.pens) {
            if prev != owner {
                prev = owner;
                number = owner.and_then(|id| m.element_pen(id));
                fillable = owner.is_some_and(|id| {
                    matches!(m.elements.get(id), Some(Element::FilledRegion(_) | Element::Text(_) | Element::DetailLine(_)))
                });
                viewport = layout && owner.is_some_and(|id| matches!(m.elements.get(id), Some(Element::Viewport(_))));
            }
            if viewport {
                continue;
            }
            if let Some(pen) = number.or_else(|| weight.map(|w| w.0)).and_then(|i| set.entry(i)) {
                apply(p, pen, k, fillable || weight.is_some());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Session;
    use serde_json::json;
    #[test]
    fn drawing_inherits_its_view_until_overridden_and_restores_after_undo() {
        let mut s = Session::new();
        s.script(
            r#"wall {"points":[[0,0],[8000,0]]}
        sheet {"name":"Paper","title_block":"none"}
        place {"sheet":"A101","view":"Level 1","at":[100,100],"hide_title":true}"#,
        )
        .unwrap();
        let view = s.model.view_named("Level 1").unwrap();
        let sheet = s.model.sheet_numbered("A101").unwrap();
        let vp = s.model.on_sheet(sheet)[0];
        let wall = s.model.elements.iter().find(|(_, e)| matches!(e, Element::Wall(_))).unwrap().0.to_owned();
        s.execute(
            "pen_sets",
            &json!({"view":view,"save_as":"Plan","number":222,"entry":{"rgb":[201,25,55],"mm":0.55,"description":"Outline"}}),
        )
        .unwrap();
        s.execute("pen_sets", &json!({"ids":[wall],"number":222})).unwrap();
        let has = |s: &Session, r, g, b, mm: f32| {
            crate::sheet::draw(&s.model, sheet)
                .unwrap()
                .prims
                .iter()
                .any(|p| matches!(p,Prim::Line{color,width,..} if *color==Rgb(r,g,b)&&(*width-mm*5.).abs()<0.001))
        };
        assert_eq!(s.model.pen_set(vp), 1);
        assert!(has(&s, 201, 25, 55, 0.55));
        s.execute("pen_sets", &json!({"layout":true,"save_as":"Book"})).unwrap();
        assert!(has(&s, 201, 25, 55, 0.55));
        s.execute("pen_sets", &json!({"drawing":vp,"save_as":"Detail","number":222,"entry":{"rgb":[17,131,192],"mm":0.2}})).unwrap();
        assert!(has(&s, 17, 131, 192, 0.2));
        assert_eq!(s.model.pen_set(view), 1);
        let (m, _) = Model::read(&s.model.to_json().unwrap()).unwrap();
        assert_eq!(m.pen_sets, s.model.pen_sets);
        assert!(s.execute("pen_sets", &json!({"set":3,"remove":true})).is_err());
        assert!(s.execute("pen_sets", &json!({"set":1,"number":222,"entry":{"mm":-1}})).is_err());
        s.execute("undo", &json!({})).unwrap();
        assert!(has(&s, 201, 25, 55, 0.55));
        s.execute("redo", &json!({})).unwrap();
        assert!(has(&s, 17, 131, 192, 0.2));
    }
}
