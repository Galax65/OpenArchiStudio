//! Persistent, non-modal criteria palette. The model supplies the predicates,
//! while each open view supplies its own visible, locally selectable IDs.
use super::{BimApp, Sheet};
use crate::lang::{category, t};
use egui::{Context, Modifiers};
use openarchistudio_core::model::{Id, Model};
use openarchistudio_core::selection::{self, Criteria, Criterion, MatchMode, Operator};
use std::collections::BTreeSet;
use std::sync::{Arc, Weak};

mod palette;
mod query;
pub(crate) use query::{reaches, scene_ids};
mod sets;

pub(super) struct Region {
    sheet: Sheet,
    model: Weak<Model>,
    ids: Arc<BTreeSet<Id>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Area {
    Inside,
    Outside,
}
enum Management {
    Save,
    Rename,
    Remove,
}

pub(super) struct Palette {
    sets: sets::Sets,
    name: String,
    criteria: Criteria,
    row: usize,
    picking: bool,
    area: Option<Area>,
    manage: Option<Management>,
    draft: String,
    message: String,
    add: bool,
    search: String,
    highlighted: Option<String>,
    focus_search: bool,
    menu: Option<usize>,
    choices: Vec<String>,
    choice_view: Option<(Sheet, Option<Id>, Weak<Model>)>,
    numeric: BTreeSet<String>,
    task: Option<query::Worker>,
    catalog: Vec<String>,
    source: Weak<Model>,
    types: Vec<String>,
    categories: Vec<String>,
}

fn rule(field: &str, value: &str) -> Criterion {
    Criterion { field: field.to_owned(), op: Operator::Equal, value: value.to_owned() }
}

impl Palette {
    pub(super) fn busy(&self) -> bool {
        self.task.is_some()
    }

    fn set(&mut self, name: String, criteria: Criteria) {
        self.row = 0;
        self.name = name;
        self.criteria = criteria;
        self.criteria.group_fields();
        self.message.clear();
        self.task = None;
        self.menu = None;
        self.add = false;
        self.picking = false;
        self.manage = None;
    }

    fn changed(&mut self) {
        self.menu = None;
        self.name.clear();
        self.message.clear();
        self.task = None;
    }

    pub(super) fn copy(&mut self, m: &Model, id: Id) {
        self.changed();
        self.picking = false;
        if !m.elements.contains_key(id) {
            return;
        }
        let values = selection::samples(m, id, self.criteria.rules.iter().map(|r| r.field.as_str()));
        let mut missing = Vec::new();
        let fields = std::cell::OnceCell::new();
        for r in &mut self.criteria.rules {
            if let Some(value) = values.get(&r.field) {
                r.value.clone_from(value);
                if matches!(r.op, Operator::IsEmpty | Operator::IsNotEmpty) {
                    r.op = Operator::Equal;
                }
            } else {
                r.value.clear();
                r.op = Operator::IsEmpty;
                if !fields.get_or_init(|| selection::criteria_fields(m, &[id])).iter().any(|(key, _)| key == &r.field) {
                    missing.push(r.field.as_str());
                }
            }
        }
        if !missing.is_empty() {
            self.message = format!("{} · {}", t("Missing"), missing.join(", "));
        }
    }
}

impl BimApp {
    pub(super) fn open_find_select(&mut self) {
        if self.find_select.is_some() || matches!(self.sheet, Sheet::Object(..)) {
            return;
        }
        let (sets, message) = match sets::Sets::load(self.settings_path.as_deref()) {
            Ok(sets) => (sets, String::new()),
            Err(e) => (sets::Sets::unavailable(), e),
        };
        let (name, criteria) = sets::builtins()
            .into_iter()
            .next()
            .unwrap_or_else(|| (String::new(), Criteria { mode: MatchMode::Auto, rules: vec![rule("Category", "*")] }));
        self.find_select = Some(Palette {
            sets,
            name,
            criteria,
            row: 0,
            picking: false,
            area: self.active_find_region().map(|_| Area::Inside),
            manage: None,
            draft: String::new(),
            message,
            add: false,
            search: String::new(),
            highlighted: None,
            focus_search: false,
            menu: None,
            choices: Vec::new(),
            choice_view: None,
            numeric: BTreeSet::new(),
            task: None,
            catalog: vec![],
            source: Weak::new(),
            types: vec![],
            categories: vec![],
        });
    }

    fn active_find_region(&self) -> Option<Arc<BTreeSet<Id>>> {
        self.find_region
            .as_ref()
            .filter(|r| self.ac.marquee && r.sheet == self.sheet && r.model.ptr_eq(&Arc::downgrade(&self.session.model)))
            .map(|r| r.ids.clone())
    }

    pub(super) fn pick_region(&mut self, found: Vec<Id>, mods: Modifiers) {
        if self.ac.marquee {
            self.find_region = Some(Region {
                sheet: self.sheet,
                model: Arc::downgrade(&self.session.model),
                ids: Arc::new(found.iter().copied().collect()),
            });
            if let Some(p) = self.find_select.as_mut() {
                p.menu = None;
                p.area = Some(Area::Inside);
                p.task = None;
            }
        }
        self.pick_up_boxed(found, mods);
    }

    pub(super) fn capture_find_example(&mut self, found: &[Id], mods: Modifiers) -> bool {
        if let Some(p) = self.find_select.as_mut()
            && p.picking
            && mods.alt
            && !mods.command
            && !mods.ctrl
            && let Some(&id) = found.last()
        {
            p.copy(&self.session.model, id);
            return true;
        }
        false
    }

    pub(super) fn find_select_window(&mut self, ctx: &Context) {
        let Some(mut palette) = self.find_select.take() else { return };
        if palette.area.is_some() && self.active_find_region().is_none() {
            palette.menu = None;
            palette.area = None;
            palette.task = None;
        }
        if palette.menu.is_some()
            && let Some((sheet, view, model)) = &palette.choice_view
            && (*sheet != self.sheet || *view != self.layer_id() || !model.ptr_eq(&Arc::downgrade(&self.view_model())))
        {
            palette.menu = None;
        }
        palette.poll(self, ctx);
        if palette.show(self, ctx) {
            self.find_select = Some(palette);
        }
    }
}
