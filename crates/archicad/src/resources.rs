//! Source report definitions and project information. The navigator entry
//! is not a calculated table. Never substitute arbitrary default columns.
use super::*;
use openarchistudio_core::{
    browser::{ReportSubject, SourceReport},
    project_info::ProjectInfo,
};

fn report(db: &Records, id: Id, list: bool) -> Result<SourceReport> {
    use ReportSubject::*;
    let definition = db.link(db.get(id), if list { "list-definition" } else { "sheet-index" })?;
    let b = db.get(definition);
    let mut entry = SourceReport {
        id: native_guid(id),
        definition: native_guid(definition),
        code: String::new(),
        name: String::new(),
        library: String::new(),
        subject: Elements,
        title: String::new(),
        columns: Vec::new(),
        list,
        text: false,
    };
    if list {
        entry.library = b.text(58)?;
        let p = 62 + 2 * b.int(58)?;
        entry.subject = match b.int(p)? {
            0 => Elements,
            1 => Components,
            2 => Zones,
            _ => return Err("unknown list group".into()),
        };
        entry.name = b.text(p + 6)?;
        let q = p + 10 + 2 * b.int(p + 6)?;
        entry.text = match b.byte(q)? {
            0 => true,
            1 => false,
            _ => return Err("unknown list style".into()),
        };
    } else {
        entry.subject = match b.bytes(72, 4)? {
            b"ELED" => Elements,
            b"MOCD" => Components,
            b"RUSD" => Surfaces,
            b"COTD" => ProjectIndex,
            _ => return Err("unknown report subject".into()),
        };
        entry.name = b.text(83)?;
        entry.code = b.text(89 + 2 * b.int(83)?)?;
    }
    require(!entry.name.trim().is_empty(), "empty report name")?;
    Ok(entry)
}

fn fields(v: Data<'_>, pos: &mut usize) -> Result<Vec<(String, String)>> {
    let n = v.int(*pos)?;
    require(n <= 4096, "project field count")?;
    *pos += 4;
    let mut text = || -> Result<String> {
        let s = v.text(*pos + 2)?;
        *pos += 6 + 2 * v.int(*pos + 2)?;
        Ok(s)
    };
    (0..n).map(|_| Ok((text()?, text()?))).collect()
}

// AC30 groups project fields by section. A field can own other fields,
// e.g. component lines of an address. Read the preorder stream without
// recursing into project-controlled nesting.
fn grouped_fields(data: Data<'_>) -> Result<Vec<(String, String)>> {
    let sections = data.int(108)?;
    require(sections <= 4096, "project field sections")?;
    let mut pos = 112;
    let mut values = Vec::new();
    for _ in 0..sections {
        require(data.short(pos)? == 2, "project field section")?;
        let _title = data.text(pos + 22)?;
        pos += 26 + 2 * data.int(pos + 22)?;
        let mut pending = data.int(pos + 2)?;
        pos += 6;
        while pending != 0 {
            require(pending <= 4096 - values.len() && data.short(pos)? == 1, "project field count")?;
            let key = data.text(pos + 4)?;
            pos += 8 + 2 * data.int(pos + 4)?;
            let value = data.text(pos + 2)?;
            pos += 6 + 2 * data.int(pos + 2)?;
            values.push((key, value));
            pending = (pending - 1).checked_add(data.int(pos + 10)?).ok_or("project field overflow")?;
            pos += 14;
        }
    }
    Ok(values)
}

impl Project<'_> {
    pub(super) fn project_resources(&mut self, schedule_layers: &HashMap<Id, u32>) -> Result<()> {
        let schemes = super::schedules::schemes(self.db);
        for (role, list) in [("schedule-item", false), ("list-item", true)] {
            for &id in self.db.ids(role) {
                self.progress.check()?;
                match report(self.db, id, list) {
                    Ok(mut item) => {
                        let m = &self.session.model;
                        let live = m.browser.sources.iter().any(|s| {
                            s.source == item.definition
                                && matches!(m.elements.get(s.id), Some(openarchistudio_core::model::Element::Schedule(_)))
                        });
                        let scheme = (!list && item.subject != ReportSubject::ProjectIndex)
                            .then(|| super::schedules::definition(self.db, id, &schemes, &mut item, m, &self.levels));
                        if !live {
                            let installed = scheme.and_then(Result::ok).is_some_and(|(key, mut e)| {
                                if let openarchistudio_core::model::Element::Schedule(sc) = &mut e
                                    && let Ok(scheme) = self.db.get(key).id(56)
                                {
                                    sc.layer_combination = schedule_layers.get(&scheme).copied();
                                }
                                self.add_paper_element(key, e).is_ok()
                            });
                            self.report.partial(
                                id,
                                if installed {
                                    "live schedule, source page formatting incomplete"
                                } else {
                                    if item.columns.is_empty() {
                                        "source report index without calculated fields or criteria"
                                    } else {
                                        "source columns preserved, calculation unavailable"
                                    }
                                },
                            );
                        }
                        self.session.model_mut().browser.source_reports.push(item);
                    }
                    Err(reason) => self.report.partial(id, &reason),
                }
            }
        }
        for &id in self.db.ids("project-fields") {
            if let Err(why) = self.project_fields(self.db.get(id)) {
                self.report.partial(id, &why);
            }
        }
        if let [source] = self.db.ids("project-fields")
            && let Some((key, _)) = self.session.model.project_info()
        {
            identify(&mut self.session, &json!({"id":key}), *source)?;
        }
        Ok(())
    }

    fn project_fields(&mut self, data: Data<'_>) -> Result<()> {
        let (names, values) = if data.short(39)? == 7 {
            (Vec::new(), grouped_fields(data)?)
        } else {
            let mut p = 116;
            let names = fields(data, &mut p)?;
            p += 2;
            (names, fields(data, &mut p)?)
        };
        let labels: BTreeMap<_, _> = names.into_iter().map(|(name, key)| (key, name)).collect();
        let m = self.session.model_mut();
        let mut native = ProjectInfo::default();
        for (key, value) in values {
            let field = match key.as_str() {
                "PROJECTNAME" if !value.trim().is_empty() && value.chars().count() <= 255 && !value.contains(['\n', '\r']) => {
                    m.name = value;
                    continue;
                }
                "PROJECTNUMBER" => "number",
                "PROJECTSTATUS" => "status",
                "CONTACTCOMPANY" => "organization",
                "CLIENTCOMPANY" => "client",
                "SITEFULLADDRESS" => "address",
                "CONTACTFULLNAME" => "author",
                _ => "",
            };
            if !field.is_empty()
                && let Some(slot) = native.get_mut(field)
            {
                *slot = value.clone();
                if native.check("project information").is_ok() {
                    if !value.is_empty() {
                        m.set_info(field, value);
                    }
                    continue;
                }
                if let Some(slot) = native.get_mut(field) {
                    slot.clear();
                }
            }
            if !key.is_empty() {
                let label = labels.get(&key).cloned().unwrap_or_default();
                m.browser.source_fields.insert(key, [label, value]);
            }
        }
        Ok(())
    }
}
