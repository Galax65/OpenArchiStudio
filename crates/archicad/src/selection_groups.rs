//! Selection groups have their own identities. The same relation key
//! describes a child array, a single child, or an enclosing group.
use super::*;
use openarchistudio_core::selection_groups::Groups;

fn children(v: Data<'_>) -> Result<Vec<openarchistudio_core::ids::Guid>> {
    const KEY: [u8; 16] = 0x80b955a819fd60458bc17a2b82c4f5aau128.to_be_bytes();
    require(v.bytes(103, 16)? == KEY, "selection group member key")?;
    let (start, n) = match v.byte(102)? {
        1 => (123, v.int(119)?),
        17 => (119, 1),
        _ => return Err("selection group member encoding".into()),
    };
    require(n > 0 && n <= v.0.len().saturating_sub(start) / 16, "selection group extent")?;
    (0..n).map(|i| v.id(start + 16 * i).map(native_guid)).collect()
}

impl Project<'_> {
    pub(super) fn selection_groups(&mut self) -> Result<()> {
        let mut groups = BTreeMap::new();
        let db = self.db;
        for &id in db.ids("selection-group") {
            self.progress.check()?;
            match children(db.get(id)) {
                Ok(members) => {
                    groups.insert(native_guid(id), members);
                }
                Err(e) => self.report.partial(id, &e),
            }
        }
        if let Some(&id) = db.ids("selection-group").first() {
            match Groups::from_source(&self.session.model, groups) {
                Ok(book) => {
                    if book.unresolved() != 0 {
                        self.report.partial(id, &format!("{} group references to generated or unavailable elements", book.unresolved()))
                    }
                    self.session.model_mut().project_layers.groups = book.into();
                }
                Err(why) => self.report.partial(id, &why),
            }
        }
        Ok(())
    }
}
