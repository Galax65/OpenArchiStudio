//! A schedule's rows, kept between edits: after one, only the rows it reaches ([`super::edits`]) are made again and put back
//! in their order; the rest are the ones made before. The table made whole ([`super::table`]) is the oracle: where tests hold
//! the twins, every table brought up to date is compared with it.

use super::Field;
use super::Filter;
use super::Kind;
use super::Own;
use super::Row;
use super::Table;
use super::TableKey;
use super::edits::At;
use super::edits::Edits;
use super::edits::Reads;
use super::edits::loose;
use super::edits::reads;
use crate::commands::Parts;
use crate::commands::element_fields_of;
use crate::model::Element;
use crate::model::Id;
use crate::model::Model;
use crate::model::Schedule;
use crate::rooms::Rooms;
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// What a value sorts and groups by: numbers (and numeric text such as marks "2" and "10") by value first, then other text,
/// in any case first.
#[derive(Clone, Debug)]
pub(super) struct Key {
    number: Option<f64>,
    lower: String,
    text: String,
}

impl Key {
    pub(super) fn of(v: &Value) -> Key {
        let text = super::cell(v);
        let number = text.trim().parse::<f64>().ok();
        Key { number, lower: if number.is_some() { String::new() } else { text.to_lowercase() }, text }
    }

    pub(super) fn order(&self, other: &Key) -> Ordering {
        match (self.number, other.number) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => self.lower.cmp(&other.lower).then_with(|| self.text.cmp(&other.text)),
        }
    }
}

/// A row made: its element and which of that element's it is, its cells (one for each field), and what it sorts by.
#[derive(Debug)]
pub(super) struct Made {
    pub(super) id: Id,
    nth: usize,
    pub(super) cells: Vec<Value>,
    pub(super) keys: Vec<Key>,
}

impl Made {
    /// Whether the two come together where rows are grouped.
    pub(super) fn groups_with(&self, other: &Made) -> bool {
        self.keys.iter().zip(&other.keys).all(|(a, b)| a.order(b) == Ordering::Equal)
    }
}

/// Some of the elements, to make the rows of alone.
pub(super) struct Among {
    pub(super) ids: BTreeSet<Id>,
    /// Those, and every other whose solid may lie against one of theirs.
    pub(super) round: BTreeSet<Id>,
}

/// The elements of `m`, or of it those in `ids`, in order.
pub(super) fn elements<'a>(m: &'a Model, ids: Option<&BTreeSet<Id>>) -> Vec<(Id, &'a Element)> {
    match ids {
        Some(ids) => ids.iter().filter_map(|id| Some((*id, m.elements.get(*id)?))).collect(),
        None => m.elements.iter().map(|(id, e)| (*id, e)).collect(),
    }
}

/// Elements enough to be read by every core.
const SPREAD: usize = 64;

/// Elements enough to be measured by every core: one wall may take a tenth of a second.
const MEASURED: usize = 8;

/// The parts elements read from their fields are made in.
const PARTS: usize = 64;

/// `make` of each of `items`, in their order, on every core where they are many.
pub(super) fn each<T: Send, R: Send>(items: Vec<T>, make: impl Fn(T) -> R + Sync) -> Vec<R> {
    if items.len() < MEASURED { items.into_iter().map(make).collect() } else { spread(items, make) }
}

/// `make` of each of `items`, in their order, on every core.
fn spread<T: Send, R: Send>(items: Vec<T>, make: impl Fn(T) -> R + Sync) -> Vec<R> {
    match crate::view3d::render_pool() {
        Some(pool) => {
            use rayon::prelude::*;
            // The costly ones come together (a project's walls): none waits behind a long run of others.
            pool.install(|| items.into_par_iter().with_max_len(4).map(&make).collect())
        }
        None => items.into_iter().map(make).collect(),
    }
}

/// What makes the rows of one schedule of one model.
pub(super) struct Maker<'a> {
    pub(super) m: &'a Model,
    pub(super) sc: &'a Schedule,
    pub(super) cat: &'a str,
    pub(super) fields: &'a [Field],
    /// What each of its fields holds, as its column says.
    pub(super) kinds: &'a [Kind],
    pub(super) formulas: &'a BTreeMap<&'a str, (&'a str, Kind)>,
    /// Its category's fields, and what each holds.
    pub(super) available: &'a BTreeMap<&'a str, Kind>,
    /// Its sort fields, each with whether it runs down.
    pub(super) sort: &'a [(&'a str, bool)],
    /// Where each sheet comes in an index of sheets; it lists no other.
    pub(super) index: Option<&'a BTreeMap<Id, usize>>,
}

impl Maker<'_> {
    /// Every field it reads: its columns', its filters' and its sort's, and those its formulas read.
    fn names(&self) -> BTreeSet<String> {
        let read = self.formulas.values().flat_map(|(formula, _)| crate::object::names(formula).unwrap_or_default());
        let own = self.fields.iter().map(|f| f.name.clone()).chain(self.sc.filters.iter().map(|f| f.field.clone()));
        let sorted = self.sort.iter().map(|(n, _)| n.to_string());
        own.chain(sorted).chain(read).filter(|n| !self.formulas.contains_key(n.as_str())).collect()
    }

    fn kind(&self, name: &str) -> Option<Kind> {
        self.formulas.get(name).map(|(_, k)| *k).or_else(|| self.available.get(name).copied())
    }

    /// Element `e`'s `nth` row, unless a filter leaves it out.
    fn row(&self, id: Id, nth: usize, e: &Element, json: Value) -> Option<Made> {
        let mut row =
            Row { m: self.m, id, e, cat: self.cat, json, formulas: self.formulas, done: BTreeMap::new(), faces: Default::default() };
        let kept = |row: &mut Row, f: &Filter| super::keeps(f, &row.get(&f.field), self.kind(&f.field), self.m.units);
        if self.index.is_some_and(|index| !index.contains_key(&id)) || !self.sc.filters.iter().all(|f| kept(&mut row, f)) {
            return None;
        }
        let cells = self.fields.iter().zip(self.kinds).map(|(f, k)| super::rounded(self.m, f, *k, row.get(&f.name))).collect();
        let keys = self.sort.iter().map(|(n, _)| Key::of(&super::sorts_as(self.m, self.cat, n, row.get(n)))).collect();
        Some(Made { id, nth, cells, keys })
    }

    /// The rows of every element, or of those `among`, in the elements' order.
    fn make(&self, among: Option<&Among>) -> Vec<Arc<Made>> {
        let ids = among.map(|a| &a.ids);
        let Some(cats) = self.plain() else {
            let mut last = None;
            let mut nth = 0;
            let of: Vec<(usize, (Id, &Element, Value))> = super::sources(self.m, self.sc, self.cat, among)
                .into_iter()
                .map(|(id, e, json)| {
                    nth = if last == Some(id) { nth + 1 } else { 0 };
                    last = Some(id);
                    (nth, (id, e, json))
                })
                .collect();
            return each(of, |(nth, (id, e, json))| self.row(id, nth, e, json).map(Arc::new)).into_iter().flatten().collect();
        };
        let listed: Vec<(Id, &Element)> = elements(self.m, ids).into_iter().filter(|(_, e)| cats.contains(e.category())).collect();
        let names = self.names();
        let light = super::light(self.m, self.sc, self.cat);
        let parts = Parts { told: false, quantities: names.iter().any(|n| measured(n)) };
        let some = |some: &[(Id, &Element)]| -> Vec<Arc<Made>> {
            let rooms = Rooms::new(self.m);
            some.iter()
                .filter_map(|&(id, e)| {
                    let json = match light {
                        Some(values) => super::light_fields(self.m, id, e, values),
                        None => element_fields_of(self.m, id, &rooms, parts),
                    };
                    self.row(id, 0, e, json).map(Arc::new)
                })
                .collect()
        };
        if listed.len() < SPREAD {
            return some(&listed);
        }
        // Made once for the model, before every core asks for it.
        self.m.lookup();
        // In a few parts, each of which keeps what it finds of the rooms and the bars.
        let part = listed.len().div_ceil(PARTS);
        spread(listed.chunks(part).collect(), some).into_iter().flatten().collect()
    }

    /// The categories of the elements it has a row of each of, read from their fields ([`element_fields_of`]); none where its
    /// rows are made another way ([`super::sources`]).
    fn plain(&self) -> Option<BTreeSet<String>> {
        match self.cat {
            "inventory" | "finish" | "buildingmaterial" | "curtainpanel" | "mullion" | "framingmember" | "massfloor" => None,
            super::MULTI => Some(super::listed(self.sc).into_iter().collect()),
            "opening" => Some(["opening", "door", "window"].map(String::from).into()),
            cat => Some([cat.to_string()].into()),
        }
    }

    /// How row `a` stands to `b`: by its sort fields; then as their elements come.
    fn order(&self, a: &Made, b: &Made) -> Ordering {
        if let Some(index) = self.index.filter(|_| self.sc.sort.is_empty()) {
            return index.get(&a.id).cmp(&index.get(&b.id));
        }
        for ((name, down), (x, y)) in self.sort.iter().zip(a.keys.iter().zip(&b.keys)) {
            let o = if *name == "Level" && self.sc.sheet_index.as_ref().is_some_and(|i| i.groups_levels(self.sc)) {
                let elevation =
                    |id: Id| self.m.elements.get(id).and_then(|e| self.m.level_of(e)).map_or(0., |level| self.m.elevation(level));
                elevation(a.id).total_cmp(&elevation(b.id)).then_with(|| x.order(y))
            } else {
                x.order(y)
            };
            if o != Ordering::Equal {
                return if *down { o.reverse() } else { o };
            }
        }
        a.id.cmp(&b.id).then(a.nth.cmp(&b.nth))
    }

    /// Every row, sorted; rows that sort the same, in order of their elements.
    pub(super) fn all(&self) -> Vec<Arc<Made>> {
        let mut rows = self.make(None);
        rows.sort_by(|a, b| self.order(a, b));
        rows
    }

    /// `rows` with those of the elements `among` made again and put in their order.
    fn again(&self, rows: &[Arc<Made>], among: &Among) -> Vec<Arc<Made>> {
        let mut fresh = self.make(Some(among));
        fresh.sort_by(|a, b| self.order(a, b));
        let mut fresh = fresh.into_iter().peekable();
        let mut out = Vec::with_capacity(rows.len() + 16);
        for row in rows.iter().filter(|r| !among.ids.contains(&r.id)) {
            while let Some(made) = fresh.next_if(|made| self.order(made, row) == Ordering::Less) {
                out.push(made);
            }
            out.push(Arc::clone(row));
        }
        out.extend(fresh);
        out
    }

    fn definition(&self) -> Definition {
        let field = |f: &Field| (f.name.clone(), f.formula.clone(), f.kind, f.precision);
        Definition {
            cat: self.cat.to_string(),
            categories: self.sc.categories.clone(),
            fields: self.fields.iter().map(field).collect(),
            filters: self.sc.filters.clone(),
            sort: self.sort.iter().map(|(n, down)| (n.to_string(), *down)).collect(),
            contacts: self.sc.contact_layers,
        }
    }
}

/// Whether field `name` is measured from solids or from the bars and members round its element ([`Parts`]).
pub(super) fn measured(name: &str) -> bool {
    const MEASURED: &[&str] = &[
        "area_m2",
        "openings_area_m2",
        "plan_area_m2",
        "plan_perimeter",
        "net_volume_m3",
        "volume_m3",
        "formwork_m2",
        "rebar_kg",
        "rebar_ratio",
    ];
    let from = |own: &[Own]| own.iter().any(|(n, _, from)| *n == name && matches!(from, super::From::Key(k) if MEASURED.contains(k)));
    from(super::SHARED.2) || super::OWN.iter().any(|(_, _, own)| from(own))
}

/// A field as a schedule asks for it: its name, its formula and what that holds, and the places it is rounded to.
type Asked = (String, Option<String>, Option<Kind>, Option<u8>);

/// What a schedule's rows are made by: with the same, of the same model, they are the same rows.
#[derive(Clone, Debug, PartialEq)]
struct Definition {
    cat: String,
    categories: Vec<String>,
    fields: Vec<Asked>,
    filters: Vec<Filter>,
    sort: Vec<(String, bool)>,
    contacts: Option<u32>,
}

/// A schedule's rows, and what they were made of.
struct Kept {
    definition: Definition,
    at: At,
    rows: Vec<Arc<Made>>,
    /// The elements whose rows read past what their fields say ([`loose`]), made again after every edit; those a filter leaves
    /// out too.
    loose: BTreeSet<Id>,
    bytes: usize,
}

/// The table of a schedule that is no list of elements' rows (a material takeoff), and what it is of.
struct Settled {
    sc: Schedule,
    at: At,
    table: Arc<Table>,
}

/// The schedules' rows kept with a model's copies.
#[derive(Default)]
pub(crate) struct Store {
    edits: Mutex<Edits>,
    kept: Mutex<HashMap<TableKey, Kept>>,
    settled: Mutex<HashMap<TableKey, Settled>>,
}

impl Store {
    /// The edits, for this thread alone. A worker of a pool doesn't wait for them: whoever has them may be waiting for the
    /// pool, and the table is made whole instead.
    fn edits(&self) -> Option<MutexGuard<'_, Edits>> {
        if rayon::current_thread_index().is_some() { self.edits.try_lock().ok() } else { self.edits.lock().ok() }
    }
}

/// The most bytes of rows kept; a schedule past what is left is made whole each time.
const BYTES: usize = 256 << 20;

fn bytes_of(rows: &[Arc<Made>]) -> usize {
    let text = |v: &Value| v.as_str().map_or(0, str::len);
    let row = |r: &Arc<Made>| {
        96 + r.cells.iter().map(|v| 40 + text(v)).sum::<usize>() + r.keys.iter().map(|k| 72 + k.lower.len() + k.text.len()).sum::<usize>()
    };
    rows.iter().map(row).sum()
}

/// Whether the schedule at `key` is still the project's.
fn standing(m: &Model, key: &TableKey) -> bool {
    match key {
        TableKey::Element(g) => m.elements.id(*g).is_some(),
        TableKey::Builtin(_) => true,
    }
}

#[cfg(any(test, feature = "oracles"))]
thread_local! {
    /// How many elements' rows the last table made again on this thread, of those it had kept; none where it was made whole.
    pub static AGAIN: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Schedule `sc`'s table, as [`super::table`] makes it, from the rows kept of the schedule at `key` where they still stand.
pub(super) fn table(m: &Model, key: &TableKey, sc: &Schedule) -> Result<Table, String> {
    #[cfg(any(test, feature = "oracles"))]
    AGAIN.set(None);
    // An index of sheets is as its folder or its list has them.
    if sc.sheet_index.is_some() {
        return super::table(m, sc);
    }
    let store = m.derived.schedules();
    let mut keep = None;
    let table = super::table_of(m, sc, &mut |maker| {
        let definition = maker.definition();
        let names = maker.names();
        // A name that is no field of it is read from what isn't known.
        let known = names.iter().all(|n| maker.available.contains_key(n.as_str()));
        let reads = if known { reads(maker.cat, &super::listed(sc), names.iter().map(String::as_str)) } else { Reads::BUILT };
        // Taken out while it is worked on, so no other table waits for this one.
        let old = store.kept.lock().ok().and_then(|mut s| s.remove(key)).filter(|k| k.definition == definition);
        let Some(mut edits) = store.edits() else { return maker.all() };
        if reads.solids {
            edits.want_solids();
        }
        let at = edits.follow(m);
        let found = old.and_then(|k| {
            let mut ids = edits.since(k.at, reads)?;
            ids.extend(&k.loose);
            let round = edits.solids().filter(|_| reads.solids).map(|s| s.round(&ids)).unwrap_or_default();
            Some((k, Among { ids, round }))
        });
        drop(edits);
        let own = |ids: Option<&BTreeSet<Id>>| elements(m, ids).into_iter().filter(|(_, e)| !reads.solids && loose(e)).map(|(id, _)| id);
        let (rows, loose) = match found {
            // Nothing built changed: every row stands, of a schedule made of more than its elements too.
            Some((k, _)) if reads.built => (k.rows, k.loose),
            Some((mut k, among)) => {
                #[cfg(any(test, feature = "oracles"))]
                AGAIN.set(Some(among.ids.len()));
                k.loose.retain(|id| !among.ids.contains(id));
                k.loose.extend(own(Some(&among.ids)));
                (maker.again(&k.rows, &among), k.loose)
            }
            None => (maker.all(), own(None).collect()),
        };
        keep = Some(Kept { definition, at, bytes: bytes_of(&rows), rows: rows.clone(), loose });
        rows
    })?;
    if let (Some(k), Ok(mut s)) = (keep, store.kept.lock()) {
        // Schedules deleted since let go of theirs.
        s.retain(|key, _| standing(m, key));
        if s.values().map(|k| k.bytes).sum::<usize>() + k.bytes <= BYTES {
            s.insert(key.clone(), k);
        }
    }
    #[cfg(any(test, feature = "oracles"))]
    if crate::oracles::held() {
        let whole = super::table(m, sc)?;
        let same = table.rows == whole.rows && table.ids == whole.ids && table.totals == whole.totals;
        assert!(same, "schedule `{}` of {} brought up to date isn't the one made whole", sc.name, sc.of);
    }
    Ok(table)
}

/// Schedule `sc`'s table, the one made before while nothing built and no setting of the project has changed.
pub(super) fn settled(m: &Model, key: &TableKey, sc: &Schedule) -> Result<Arc<Table>, String> {
    let store = m.derived.schedules();
    let Some(mut edits) = store.edits() else { return super::table(m, sc).map(Arc::new) };
    let at = edits.follow(m);
    let stands = |k: &Settled| k.sc == *sc && edits.since(k.at, Reads::BUILT).is_some();
    let found = store.settled.lock().ok().and_then(|s| s.get(key).filter(|k| stands(k)).map(|k| Arc::clone(&k.table)));
    drop(edits);
    let table = match found {
        Some(table) => table,
        None => Arc::new(super::table(m, sc)?),
    };
    if let Ok(mut s) = store.settled.lock() {
        s.retain(|key, _| standing(m, key));
        s.insert(key.clone(), Settled { sc: sc.clone(), at, table: Arc::clone(&table) });
    }
    Ok(table)
}
