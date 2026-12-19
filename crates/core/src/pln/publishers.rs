//! Ordered publishing selections. A node has both an inventory and a
//! separate display sequence. The former can be in creation order.
use super::*;
use crate::{
    library::{Entry as Item, Kind},
    printset::PrintSet,
    publish::{Entry, Folder, PublishSet},
};

const ORDER: [u8; 16] = 0xbb8f78336c8e8d4aa816705f8d1ce5c6u128.to_be_bytes();

fn selection(db: &Records, root: Data<'_>, m: &Model, progress: &Progress) -> Result<PrintSet> {
    let mut pending = db.many(root, "publisher-item");
    pending.reverse();
    let mut seen = HashSet::new();
    let mut set = PrintSet::default();
    let mut referenced = HashSet::new();
    while let Some(id) = pending.pop() {
        progress.check()?;
        require(seen.insert(id), "cycle in publisher tree")?;
        let v = db.get(id);
        let source = if let Ok(source) = db.link(v, "saved-view") {
            source
        } else if let Ok(node) = db.one(v, "layout-node") {
            let link = db.one(node, "layout-link")?;
            db.link(db.one(link, "layout-info")?, "layout")?
        } else {
            // The order marker also precedes a leaf's parent reference.
            // The order list is authoritative. AC30 can link all nested
            // leaves here as well. Check reachability after visiting them.
            let at = v.0.windows(16).position(|s| s == ORDER).ok_or("missing publisher order")? + 16;
            let n = v.int(at)?;
            require(n <= v.0.len().saturating_sub(at + 4) / 16 && n <= db.ids("publisher-item").len(), "publisher sequence length")?;
            let children = db.many(v, "publisher-item");
            let mut expected: HashSet<_> = children.into_iter().filter(|k| !seen.contains(k)).collect();
            require(n <= expected.len(), "publisher member count")?;
            for i in (0..n).rev() {
                let child = v.id(at + 4 + 16 * i)?;
                require(expected.remove(&child), "unexpected publisher member")?;
                pending.push(child);
            }
            referenced.extend(expected);
            continue;
        };
        let guid = native_guid(source);
        require(crate::printset::printable(m, guid), "unavailable publishing source")?;
        set.views.push(guid);
    }
    require(referenced.is_subset(&seen), "unreachable publisher member")?;
    Ok(set)
}

impl Project<'_> {
    pub(super) fn publishers(&mut self) -> Result<()> {
        let db = self.db;
        for &id in db.ids("navigator-set") {
            self.progress.check()?;
            let root = db.get(id);
            let Ok(properties) = db.one(root, "publisher-name") else { continue };
            let mut read = || -> Result<()> {
                let name = properties.text(63)?;
                let set = selection(db, root, &self.session.model, self.progress)?;
                set.check(&name)?;
                let m = self.session.model_mut();
                require(!m.print_sets.contains_key(&name) && !m.publish_sets.contains_key(&name), "duplicated publishing set")?;
                let mut publish = PublishSet { overwrite: false, ..Default::default() };
                if !set.views.is_empty() {
                    // A saved destination may be an absolute path on someone
                    // else's machine. Leave the destination unset. Do not write
                    // any files as a side effect of reading a project.
                    let sheets = set.views.iter().all(|&g| matches!(m.elements.get(g), Some(crate::model::Element::Sheet(_))));
                    let entry = Entry {
                        print_set: name.clone(),
                        format: "pdf".into(),
                        combine: sheets.then(|| "{PrintSet}".to_owned()),
                        ..Default::default()
                    };
                    publish.folders.push(Folder { entries: vec![entry], ..Default::default() });
                }
                publish.check(&name)?;
                let guid = native_guid(id);
                require(!m.elements.contains_key(guid), "publisher identity already used")?;
                let key = m.fresh_library_id();
                m.library.insert(key, Item { kind: Kind::PublishSet, name: name.clone(), guid })?;
                if !set.views.is_empty() {
                    m.print_sets.insert(name.clone(), set);
                }
                m.publish_sets.insert(name, publish);
                Ok(())
            };
            match read() {
                Ok(()) => self.report.partial(id, "ordered publishing selection, portable PDF defaults without destination"),
                Err(e) => self.report.skip("publishing set", id, &e),
            }
        }
        Ok(())
    }
}
