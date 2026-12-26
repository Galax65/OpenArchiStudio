//! Classification is an instance property. An unclassified element has no
//! entry, even when another instance of the same type has a code.
use super::*;
use openarchistudio_core::classification::{Binding, Form, Item, MAX_CODE, MAX_ITEMS, MAX_TABLES, Table};
use openarchistudio_core::model::{Classification, MAX_TEXT, PARAMETER_CATEGORIES, ProjectParameter};

const PARENT: [u8; 16] = 0x4e24798dbb352f4181482b4a8839159au128.to_be_bytes();
const ASSIGNED: [u8; 16] = 0x2d0334958dda444cb42b6363688cafc6u128.to_be_bytes();

fn relations(v: Data<'_>, tag: u8, key: [u8; 16]) -> impl Iterator<Item = Id> + '_ {
    v.0.windows(33).filter(move |s| s[0] == tag && s[1..17] == key).filter_map(|s| Some(Id::from_be_bytes(s[17..].try_into().ok()?)))
}

fn system(v: Data<'_>) -> Result<(String, String)> {
    let name = v.text(61)?;
    let edition = v.text(67 + 2 * v.int(61)?)?;
    require(!name.trim().is_empty() && name.len() + edition.len() < MAX_TEXT, "classification system name")?;
    Ok((name, edition))
}

fn entry(v: Data<'_>, parent: Option<String>) -> Result<Item> {
    let code = v.text(61)?;
    let title = v.text(67 + 2 * v.int(61)?)?;
    require(
        !code.trim().is_empty() && code.chars().count() <= MAX_CODE && title.chars().count() <= MAX_TEXT,
        "classification item length",
    )?;
    Ok(Item { code, title, parent })
}

impl Project<'_> {
    pub(super) fn classifications(&mut self) -> Result<()> {
        let db = self.db;
        if db.ids("classification-system").is_empty() {
            return Ok(());
        }
        let mut children = HashMap::<Id, Vec<Id>>::new();
        let mut unvisited = HashSet::new();
        for &id in db.ids("classification-item") {
            let mut parents = relations(db.get(id), 18, PARENT);
            if let Some(parent) = parents.next() {
                if parents.next().is_some() {
                    self.report.partial(id, "ambiguous classification parent");
                    continue;
                }
                children.entry(parent).or_default().push(id);
            }
            unvisited.insert(id);
        }
        let mut lookup = HashMap::new();
        for &id in db.ids("classification-system") {
            self.progress.check()?;
            let v = db.get(id);
            let graph = system(v).and_then(|(name, edition)| Ok((name, edition, db.link(v, "classification-item")?)));
            let (system, edition, root) = match graph {
                Ok(t) => t,
                Err(why) => {
                    self.report.partial(id, &why);
                    continue;
                }
            };
            let m = self.session.model_mut();
            if m.classification.tables.len() >= MAX_TABLES || !unvisited.remove(&root) {
                self.report.partial(id, "classification table limit or shared root");
                continue;
            }
            let mut name = format!("{system} {edition}").trim().to_owned();
            if m.parameters.contains_key(&name) || m.classification.tables.contains_key(&name) {
                name = format!("{name} · {}", native_guid(id));
            }
            let mut table = Table {
                system: "custom".into(),
                key: native_guid(id).to_string(),
                edition: edition.clone(),
                source: "PLN".into(),
                ..Table::default()
            };
            let mut queue = vec![(root, None)];
            while let Some((parent, code)) = queue.pop() {
                self.progress.check()?;
                for child in children.remove(&parent).unwrap_or_default() {
                    if !unvisited.remove(&child) || table.items.len() >= MAX_ITEMS {
                        self.report.partial(child, "repeated classification or item limit");
                        continue;
                    }
                    let item = match entry(db.get(child), code.clone()) {
                        Ok(item) => item,
                        Err(why) => {
                            self.report.partial(child, &why);
                            continue;
                        }
                    };
                    if table.item_ids.contains_key(&item.code) {
                        self.report.partial(child, "duplicate classification code");
                        continue;
                    }
                    table.item_ids.insert(item.code.clone(), native_guid(child));
                    lookup.insert(child, (name.clone(), item.code.clone()));
                    queue.push((child, Some(item.code.clone())));
                    table.items.push(item);
                }
            }
            m.classification.tables.insert(name.clone(), table);
            m.classification.bindings.push(Binding { parameter: name.clone(), title: None, table: name.clone(), form: Form::Code });
            m.parameters.insert(
                name,
                ProjectParameter {
                    classification: Some(Classification { system, edition: (!edition.is_empty()).then_some(edition) }),
                    categories: PARAMETER_CATEGORIES.iter().map(|c| c.to_string()).collect(),
                    ..ProjectParameter::default()
                },
            );
        }
        for id in unvisited {
            self.report.partial(id, "orphan classification item")
        }
        let m = self.session.model_mut();
        let ids: Vec<_> = m.elements.with_guids().map(|(key, g, _)| (key, native_guid(g.as_u128()).as_u128())).collect();
        for (key, id) in ids {
            self.progress.check()?;
            if !db.contains_record(id) {
                continue;
            }
            for item in relations(db.get(id), 17, ASSIGNED) {
                let Some((name, code)) = lookup.get(&item) else {
                    self.report.partial(id, "missing classification code");
                    continue;
                };
                let Some(values) = m.elements.get_mut(key).and_then(|e| e.params_mut()) else {
                    self.report.partial(id, "classification on element without parameters");
                    continue;
                };
                if values.contains_key(name) {
                    self.report.partial(id, "multiple codes from one classification");
                    continue;
                }
                values.insert(name.clone(), serde_json::Value::String(code.clone()));
            }
        }
        Ok(())
    }
}
