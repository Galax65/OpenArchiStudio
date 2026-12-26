//! Typed project properties and the classification rows which make them
//! available. An empty value is distinct from an unavailable property.
use super::{Data, Project, Records, Result, native_guid, require};
use openarchistudio_core::library::{Entry, Kind};
use openarchistudio_core::model::{MAX_PROJECT_PARAMETERS, MAX_TEXT, Model, PARAMETER_CATEGORIES, ParameterKind, ProjectParameter};

fn read(db: &Records, m: &Model, data: Data<'_>) -> Result<(String, ProjectParameter)> {
    let name = data.text(59)?;
    let desc = 65 + 2 * data.int(59)?;
    let description = data.text(desc)?;
    let at = desc + 4 + 2 * data.int(desc)?;
    require(
        openarchistudio_core::parameters::property_name(&name) && description.chars().count() <= MAX_TEXT,
        "invalid property name or description",
    )?;
    let kind = match (data.int(at + 18)?, data.id(at + 28)?) {
        (1, 0x23c3a7befbace44d83fa22f8439fb713) => ParameterKind::Integer,
        (2, 0x7e33bfe0c240c44386e5fb8f2186d7f1) => ParameterKind::Number,
        (3, 0x4f5a48b0a8f79847a06a8efa6ec97e59) => ParameterKind::Text,
        _ => return Err("unsupported property type".into()),
    };
    let (value, offset) = match data.int(at + 48)? {
        3 => (None, at + 53),
        0 if kind == ParameterKind::Text => {
            let text = data.text(at + 54)?;
            require(text.chars().count() <= MAX_TEXT, "property default too long")?;
            (Some(serde_json::Value::String(text)), at + 59 + 2 * data.int(at + 54)?)
        }
        _ => return Err("unsupported property default".into()),
    };
    require(data.id(offset + 7)? == 0x7f3db1b0e9534e4481aaa11e9b3227fd, "unknown property availability")?;
    let count = data.int(offset + 23)?;
    let first = offset + 27;
    require(count > 0 && count <= openarchistudio_core::classification::MAX_ITEMS, "unsupported property availability count")?;
    let mut available_for = Vec::new();
    for i in 0..count {
        let key = native_guid(data.id(first + i * 16)?);
        require(m.classification.tables.values().any(|t| t.item_ids.values().any(|&v| v == key)), "missing property classification")?;
        available_for.push(key);
    }
    let group = data.id(first + 16 * count + 17)?;
    require(db.is(group, "property-group"), "missing property group")?;
    let title = db.get(group).text(63)?;
    require(!title.trim().is_empty() && title.chars().count() <= MAX_TEXT, "invalid property group")?;
    let parameter = ProjectParameter {
        kind,
        categories: PARAMETER_CATEGORIES.iter().map(|cat| cat.to_string()).collect(),
        group: Some(openarchistudio_core::object::Under::Own(title)),
        description,
        available_for,
        default_value: value,
        ..Default::default()
    };
    Ok((name, parameter))
}

impl Project<'_> {
    pub(super) fn project_properties(&mut self) -> Result<()> {
        let db = self.db;
        let m = self.session.model_mut();
        for &id in db.ids("project-property") {
            self.progress.check()?;
            let guid = native_guid(id);
            let (name, p) = match read(db, m, db.get(id)) {
                Ok(pair) => pair,
                Err(why) => {
                    self.report.partial(id, &why);
                    continue;
                }
            };
            if m.parameters.len() >= MAX_PROJECT_PARAMETERS
                || m.parameters.contains_key(&name)
                || m.library.by_guid(guid).is_some()
                || m.elements.contains_key(guid)
                || openarchistudio_core::paint::reserved(&name)
                || openarchistudio_core::phasing::reserved(&name)
                || openarchistudio_core::massing::reserved(&name)
            {
                self.report.partial(id, "property name or identity conflict");
                continue;
            }
            let key = m.fresh_library_id();
            m.library.insert(key, Entry { kind: Kind::Parameter, name: name.clone(), guid })?;
            m.parameters.insert(name, p);
        }
        Ok(())
    }
}
