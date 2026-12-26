//! Ordered publishing selections. A node has both an inventory and a
//! separate display sequence. The former can be in creation order.
use super::*;
use openarchistudio_core::{
    library::{Entry as Item, Kind},
    printset::PrintSet,
    publish::{Entry, Folder, Link, Member, PublishSet, Selection},
};

const ORDER: [u8; 16] = 0xbb8f78336c8e8d4aa816705f8d1ce5c6u128.to_be_bytes();

fn folder(db: &Records, v: Data<'_>) -> Result<Link> {
    if let Ok(id) = db.link(v, "subset") {
        let row = db.get(id);
        return Ok(Link::Folder { source: Some(native_guid(id)), code: row.text(58)?, name: row.text(65 + 2 * row.int(58)?)? });
    }
    for kind in ["view-folder", "book"] {
        if let Ok(id) = db.link(v, kind) {
            return Ok(Link::Folder { source: Some(native_guid(id)), code: String::new(), name: db.get(id).text(65)? });
        }
    }
    Ok(Link::Folder { source: None, code: String::new(), name: String::new() })
}

fn selection(db: &Records, root: Data<'_>, progress: &Progress) -> Result<Selection> {
    let report = db.one(root, "publisher-options").and_then(|v| db.link(v, "schedule-item")).ok().map(native_guid);
    let mut pending: Vec<_> = db.many(root, "publisher-item").into_iter().map(|id| (id, None)).collect();
    pending.reverse();
    let mut seen = HashSet::new();
    let mut tree = Selection { report, items: Vec::new() };
    let mut referenced = HashSet::new();
    while let Some((id, parent)) = pending.pop() {
        progress.check()?;
        require(seen.insert(id), "cycle in publisher tree")?;
        let v = db.get(id);
        let key = native_guid(id);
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
                pending.push((child, Some(key)));
            }
            referenced.extend(expected);
            tree.items.push(Member { id: key, parent, link: folder(db, v)? });
            continue;
        };
        tree.items.push(Member { id: key, parent, link: Link::View { target: native_guid(source) } });
    }
    require(referenced.is_subset(&seen), "unreachable publisher member")?;
    Ok(tree)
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
                let tree = selection(db, root, self.progress)?;
                let set = PrintSet { views: tree.views(&self.session.model, None)? };
                set.check(&name)?;
                let m = self.session.model_mut();
                require(!m.print_sets.contains_key(&name) && !m.publish_sets.contains_key(&name), "duplicated publishing set")?;
                let mut publish = PublishSet { selection: Some(tree), overwrite: false, ..Default::default() };
                if !set.views.is_empty() {
                    // A saved destination may be an absolute path on someone
                    // else's machine. Leave the destination unset. Do not write
                    // any files as a side effect of reading a project.
                    let sheets =
                        set.views.iter().all(|&g| matches!(m.elements.get(g), Some(openarchistudio_core::model::Element::Sheet(_))));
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
