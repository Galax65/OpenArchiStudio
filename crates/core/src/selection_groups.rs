//! A selection group joins ordinary elements without changing their type,
//! host, layer or geometry. Groups can nest. Only the parent lookup is
//! derived. It makes picking independent of the total number of groups.
use crate::model::{Guid, Id, Model};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Tree {
    children: BTreeMap<Guid, Vec<Guid>>,
    /// Links to generated view graphics and other source records that have
    /// no independent editable element. Never resolve these to unrelated IDs.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    source_only: BTreeSet<Guid>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Tree")]
pub struct Groups {
    #[serde(flatten)]
    tree: Tree,
    #[serde(skip)]
    parents: BTreeMap<Guid, Guid>,
}

impl TryFrom<Tree> for Groups {
    type Error = String;
    fn try_from(tree: Tree) -> Result<Self, String> {
        let mut parents = BTreeMap::new();
        for (&id, children) in &tree.children {
            if children.is_empty() || tree.source_only.contains(&id) {
                return Err("invalid selection group".into());
            }
            for &child in children {
                if parents.insert(child, id).is_some() {
                    return Err("element in two selection groups".into());
                }
            }
        }
        let mut reached = 0;
        let mut stack: Vec<_> = tree.children.keys().filter(|id| !parents.contains_key(*id)).copied().collect();
        while let Some(key) = stack.pop() {
            reached += 1;
            stack.extend(tree.children[&key].iter().filter(|id| tree.children.contains_key(*id)).copied());
        }
        if reached != tree.children.len() {
            return Err("selection group cycle".into());
        }
        Ok(Self { tree, parents })
    }
}
impl Groups {
    pub fn is_empty(&self) -> bool {
        self.tree.children.is_empty()
    }
    pub fn members(&self) -> &BTreeMap<Guid, Vec<Guid>> {
        &self.tree.children
    }
    pub fn unresolved(&self) -> usize {
        self.tree.source_only.len()
    }
    pub(crate) fn from_source(m: &Model, children: BTreeMap<Guid, Vec<Guid>>) -> Result<Self, String> {
        let source_only =
            children.values().flatten().filter(|k| !children.contains_key(*k) && !m.elements.contains_key(**k)).copied().collect();
        Self::try_from(Tree { children, source_only })
    }
    pub fn parent(&self, id: Guid) -> Option<Guid> {
        self.parents.get(&id).copied()
    }
    pub fn root(&self, mut id: Guid) -> Guid {
        while let Some(g) = self.parent(id) {
            id = g
        }
        id
    }
    fn roots(&self, m: &Model, ids: &[Id]) -> Vec<Guid> {
        let mut seen = BTreeSet::new();
        ids.iter().filter_map(|&id| m.elements.guid(id)).map(|k| self.root(k)).filter(|k| seen.insert(*k)).collect()
    }
    pub fn expand(&self, m: &Model, ids: &[Id]) -> Vec<Id> {
        if self.is_empty() || ids.is_empty() {
            return ids.to_vec();
        }
        let mut stack = self.roots(m, ids);
        stack.reverse();
        let mut out = Vec::new();
        while let Some(k) = stack.pop() {
            if let Some(children) = self.tree.children.get(&k) {
                stack.extend(children.iter().rev())
            } else if !self.tree.source_only.contains(&k)
                && let Some(id) = m.elements.id(k)
            {
                out.push(id)
            }
        }
        out
    }
    fn insert(&mut self, key: Guid, children: Vec<Guid>) {
        for &child in &children {
            self.parents.insert(child, key);
        }
        self.tree.children.insert(key, children);
    }
    fn ungroup(&mut self, key: Guid) {
        if let Some(members) = self.tree.children.remove(&key) {
            for k in members {
                self.parents.remove(&k);
                self.tree.source_only.remove(&k);
            }
        }
    }
    fn forget(&mut self, mut child: Guid) {
        while let Some(parent) = self.parents.remove(&child) {
            let Some(items) = self.tree.children.get_mut(&parent) else { break };
            items.retain(|&id| id != child);
            if items.len() > 1 {
                break;
            }
            let survivor = items.first().copied();
            self.tree.children.remove(&parent);
            if let Some(s) = survivor {
                self.parents.remove(&s);
                if let Some(grand) = self.parents.remove(&parent) {
                    if let Some(slot) = self.tree.children.get_mut(&grand).and_then(|v| v.iter_mut().find(|k| **k == parent)) {
                        *slot = s;
                        self.parents.insert(s, grand);
                    }
                } else {
                    self.tree.source_only.remove(&s);
                }
                break;
            }
            child = parent;
        }
    }

    /// Retain the hierarchy of copied members. A single leaf copied on its
    /// own is independent. A subset never refers back to the original.
    pub(crate) fn remapped(&self, mut map: BTreeMap<Guid, Guid>, fresh: bool) -> Self {
        if self.is_empty() || map.is_empty() {
            return Self::default();
        }
        let mut output = Self::default();
        let mut todo: Vec<_> = self.tree.children.keys().filter(|g| self.parent(**g).is_none()).map(|g| (*g, false)).collect();
        while let Some((g, ready)) = todo.pop() {
            let children = &self.tree.children[&g];
            if !ready {
                todo.push((g, true));
                todo.extend(children.iter().filter(|k| self.tree.children.contains_key(*k)).map(|k| (*k, false)));
            } else {
                let new: Vec<_> = children.iter().filter_map(|c| map.get(c).copied()).collect();
                match new.as_slice() {
                    [] => {}
                    [one] => {
                        map.insert(g, *one);
                    }
                    _ => {
                        let key = if fresh { Guid::new() } else { g };
                        output.insert(key, new);
                        map.insert(g, key);
                    }
                }
            }
        }
        output
    }
}
impl Model {
    pub fn selection_members(&self, ids: &[Id]) -> Vec<Id> {
        self.project_layers.groups.expand(self, ids)
    }
    pub fn selection_group(&self, id: Id) -> Option<Guid> {
        let groups = &self.project_layers.groups;
        let key = self.elements.guid(id)?;
        groups.parent(key).map(|p| groups.root(p))
    }
    pub(crate) fn group_elements(&mut self, ids: &[Id]) -> Result<Guid, String> {
        if ids.iter().any(|&id| !self.elements.get(id).is_some_and(crate::project_layers::assignable)) {
            return Err("select drawing or model elements to group".into());
        }
        let roots = self.project_layers.groups.roots(self, ids);
        if roots.len() < 2 {
            return Err("select at least two independent elements or groups".into());
        }
        let key = self.elements.fresh();
        std::sync::Arc::make_mut(&mut self.project_layers.groups).insert(key, roots);
        Ok(key)
    }
    pub(crate) fn dissolve_groups(&mut self, ids: &[Id]) -> Result<(), String> {
        let groups = self.project_layers.groups.roots(self, ids);
        if !groups.iter().any(|k| self.project_layers.groups.members().contains_key(k)) {
            return Err("select a group".into());
        }
        let book = std::sync::Arc::make_mut(&mut self.project_layers.groups);
        for id in groups {
            book.ungroup(id);
        }
        Ok(())
    }
    pub(crate) fn put_selection_groups(&mut self, source: &Model, ids: &BTreeMap<Id, Id>) {
        if source.project_layers.groups.is_empty() {
            return;
        }
        let map = ids.iter().filter_map(|(&k, &v)| Some((source.elements.guid(k)?, self.elements.guid(v)?))).collect();
        let copy = source.project_layers.groups.remapped(map, true);
        let book = std::sync::Arc::make_mut(&mut self.project_layers.groups);
        book.parents.extend(copy.parents);
        book.tree.children.extend(copy.tree.children);
    }
    pub(crate) fn copy_selection_groups(&mut self, ids: &BTreeMap<Guid, Guid>) {
        if self.project_layers.groups.is_empty() {
            return;
        }
        let copy = self.project_layers.groups.remapped(ids.clone(), true);
        let book = std::sync::Arc::make_mut(&mut self.project_layers.groups);
        book.parents.extend(copy.parents);
        book.tree.children.extend(copy.tree.children);
    }
    pub(crate) fn trim_selection_groups(&mut self) {
        if !self.project_layers.groups.is_empty() {
            let map = self.elements.keys().map(|&id| self.guid(id)).map(|k| (k, k)).collect();
            self.project_layers.groups = self.project_layers.groups.remapped(map, false).into();
        }
    }
}
pub(crate) fn keep(s: &mut crate::engine::Session, before: &Model, first: Id, cmd: &str) -> Result<(), String> {
    use crate::ids::Changed;
    if !s.model.project_layers.groups.is_empty() {
        let lost = |id: Id| {
            before.elements.guid(id).filter(|k| s.model.project_layers.groups.parent(*k).is_some() && !s.model.elements.contains_key(*k))
        };
        let removed: Vec<_> = match s.model.elements.changed_since(&before.elements) {
            Changed::Ids(ids) => ids.into_iter().filter_map(lost).collect(),
            Changed::All => before.elements.keys().copied().filter_map(lost).collect(),
        };
        if !removed.is_empty() {
            let a = std::sync::Arc::make_mut(&mut s.model_mut().project_layers.groups);
            for k in removed {
                a.forget(k);
            }
        }
    }
    if s.auto_group && matches!(cmd, "wall" | "beam" | "line" | "detail_line" | "polyline" | "model_line") {
        let ids: Vec<_> =
            (first..s.model.next_id).filter(|&id| s.model.elements.get(id).is_some_and(crate::project_layers::assignable)).collect();
        if ids.len() > 1 {
            s.model_mut().group_elements(&ids)?;
        }
    }
    Ok(())
}
