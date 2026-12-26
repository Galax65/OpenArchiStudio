//! Shared layout book numbering, sheet metadata and placement rules.

use super::Folder;
use super::Item;
use super::Tree;
use crate::geom::P2;
use crate::model::Element;
use crate::model::Id;
use crate::model::Model;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sequence {
    pub prefix: String,
    pub style: u8,
    pub first: u32,
}

impl Default for Sequence {
    fn default() -> Self {
        Self { prefix: String::new(), style: 0, first: 1 }
    }
}

impl Sequence {
    pub fn label(&self, index: usize) -> String {
        let n = self.first as usize + index;
        let s = match self.style {
            1 => format!("{n:02}"),
            2 => format!("{n:03}"),
            3 | 4 => {
                let mut num = n.max(1);
                let mut s = String::new();
                while num > 0 {
                    num -= 1;
                    s.insert(0, (if self.style == 3 { b'A' } else { b'a' } + (num % 26) as u8) as char);
                    num /= 26;
                }
                s
            }
            _ => n.to_string(),
        };
        format!("{}{s}", self.prefix)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Book {
    pub linear: bool,
    pub ids: Sequence,
    pub issues: Vec<[String; 3]>,
    pub by_revision: bool,
    pub changes: Sequence,
    pub fields: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Subset {
    pub excluded: bool,
    pub custom_id: Option<String>,
    pub separate: bool,
    pub include_parent: bool,
    pub ids: Sequence,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Info {
    pub automatic: bool,
    pub excluded: bool,
    pub drawings: Sequence,
    pub continued: bool,
    pub revisions: Vec<[String; 3]>,
    pub values: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Top, bottom, left and right in mm.
    pub margins: [f64; 4],
    /// Row major from the upper left.
    pub anchor: u8,
    pub above: bool,
    pub grid: bool,
    pub columns: u8,
    pub rows: u8,
    pub default_master: bool,
    /// Centre the paper artwork on a whole-point print canvas, retaining
    /// the specified physical page size and the model's exact coordinates.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rounded_print_origin: bool,
    /// Shared, embedded artwork in paper coordinates. Each placement's
    /// level field identifies its source master database.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<crate::model::PlacedImage>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            margins: [5.; 4],
            anchor: 8,
            above: false,
            grid: false,
            columns: 2,
            rows: 2,
            default_master: false,
            rounded_print_origin: false,
            pictures: Vec::new(),
        }
    }
}

impl Settings {
    pub fn area(&self, paper: P2) -> [f64; 4] {
        let [t, b, l, r] = self.margins;
        [l, b, paper.0 - r, paper.1 - t]
    }
    pub fn valid(&self, paper: P2) -> bool {
        let [x, y, a, b] = self.area(paper);
        x < a
            && y < b
            && self.margins.iter().all(|n| n.is_finite() && *n >= 0.)
            && self.anchor <= 8
            && (1..=64).contains(&self.columns)
            && (1..=64).contains(&self.rows)
    }
    pub fn snap(&self, paper: P2, point: P2) -> P2 {
        let [x, y, a, b] = self.area(paper);
        let snap = |v: f64, lo: f64, hi: f64, count: u8| {
            let n = f64::from(count.max(1));
            let step = (hi - lo) / n;
            lo + (((v - lo) / step).floor().clamp(0., n - 1.) + 0.5) * step
        };
        P2(snap(point.0, x, a, self.columns), snap(point.1, y, b, self.rows))
    }
}

pub fn settings(m: &Model, id: impl crate::model::Key) -> Option<&Settings> {
    Some(&m.browser.masters.get(m.sheet(id)?.master.as_ref()?)?.settings)
}

/// Reserve special IDs before assigning automatic ones. Renumber in tree order after a move.
pub fn renumber(m: &mut Model) {
    let ids = m.sheets();
    let mut reserved = BTreeSet::new();
    let mut unfiled = BTreeSet::new();
    for &id in &ids {
        if let Some(sh) = m.sheet(id) {
            if !sh.info.as_ref().is_some_and(|s| s.automatic && !s.excluded) {
                reserved.insert((m.sheet_scope(id), sh.number.clone()));
            }
            unfiled.insert(id);
        }
    }
    if reserved.len() == ids.len() {
        return;
    }
    let mut in_folder = BTreeMap::new();
    for f in m.browser.folders(Tree::Sheets) {
        for item in &f.items {
            if let Item::View(g) = item
                && let Some(id) = m.elements.id(*g)
                && unfiled.remove(&id)
            {
                in_folder.entry(f.guid).or_insert_with(Vec::new).push(id);
            }
        }
    }
    struct Plan<'a> {
        m: &'a Model,
        reserved: BTreeSet<(Option<crate::ids::Guid>, String)>,
        changes: Vec<(Id, String)>,
        members: BTreeMap<crate::ids::Guid, Vec<Id>>,
    }
    impl Plan<'_> {
        fn walk(&mut self, layouts: &[Id], folders: &[Folder], seq: &Sequence, index: &mut usize) {
            for &id in layouts {
                let info = self.m.sheet(id).and_then(|sh| sh.info.as_deref());
                if info.is_some_and(|i| i.excluded) {
                    continue;
                }
                if info.is_some_and(|i| i.automatic) {
                    let mut label = seq.label(*index);
                    let scope = self.m.sheet_scope(id);
                    while !self.reserved.insert((scope, label.clone())) {
                        *index += 1;
                        label = seq.label(*index);
                    }
                    self.changes.push((id, label));
                }
                *index += 1;
            }
            for f in folders {
                let sub = f.subset.clone().unwrap_or_default();
                let members = self.members.remove(&f.guid).unwrap_or_default();
                if self.m.browser.book.linear || (!sub.separate && sub.excluded) {
                    self.walk(&members, &f.folders, seq, index);
                    continue;
                }
                let parent = sub.custom_id.unwrap_or_else(|| seq.label(*index));
                if !sub.excluded {
                    *index += 1;
                }
                let mut child = if sub.separate { sub.ids } else { Sequence { style: seq.style, ..Default::default() } };
                if !sub.separate || sub.include_parent {
                    child.prefix = format!("{parent}{}{}", if sub.separate { "" } else { "." }, child.prefix);
                }
                self.walk(&members, &f.folders, &child, &mut 0);
            }
        }
    }
    let mut root: Vec<_> = unfiled.into_iter().collect();
    if !m.browser.sheet_order.is_empty() {
        let rank = m.browser.sheet_ranks();
        for list in in_folder.values_mut().chain(std::iter::once(&mut root)) {
            list.sort_by_key(|id| rank.get(&m.guid(*id)).copied().unwrap_or(usize::MAX));
        }
    }
    let mut plan = Plan { m, reserved, changes: Vec::new(), members: in_folder };
    plan.walk(&root, &m.browser.sheets.folders, &m.browser.book.ids, &mut 0);
    for (id, label) in plan.changes {
        if let Some(Element::Sheet(sh)) = m.elements.get_mut(id) {
            sh.number = label;
        }
    }
}

pub fn drawing_offset(m: &Model, sheet: Id) -> usize {
    let mut offset = 0;
    for id in m.sheets() {
        if !m.sheet(id).and_then(|s| s.info.as_ref()).is_some_and(|i| i.continued) {
            offset = 0;
        }
        if id == sheet {
            return offset;
        }
        offset += m.on_sheet(id).into_iter().filter(|v| matches!(m.elements.get(*v), Some(Element::Viewport(_)))).count();
    }
    0
}
