//! Read the values attached to the placement, independently of any
//! library default. This is data only. Never evaluate text from a table.
use super::*;
use openarchistudio_core::object::source::{Field, Origin, Source};

fn strings(bytes: &[u8], count: usize) -> Result<Vec<String>> {
    require(bytes.len().is_multiple_of(2) && count <= bytes.len() / 2, "text array bounds")?;
    let mut units = bytes.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p));
    let mut out = Vec::new();
    for _ in 0..count {
        let mut cell = Vec::new();
        loop {
            let code = units.next().ok_or("truncated text cell")?;
            if code == 0 {
                break;
            }
            cell.push(code);
        }
        out.push(String::from_utf16(&cell).map_err(|_| "invalid table text")?);
    }
    Ok(out)
}

pub(super) fn field(v: Data<'_>, at: usize, end: usize) -> Result<Field> {
    let bytes = v.bytes(at + 24, 32)?.split(|&c| c == 0).next().unwrap_or_default();
    let name = std::str::from_utf8(bytes).map_err(|_| "parameter name encoding")?.to_owned();
    require(!name.is_empty(), "empty parameter name")?;
    let code = v.short(at)?;
    let kind = match code {
        0 => "integer",
        2 => "length_mm",
        3 => "angle_deg",
        4 => "number",
        8 => "line",
        9 => "surface",
        10 => "fill",
        11 => "pen",
        12 => "text",
        13 => "boolean",
        15 => "heading",
        16 => "building_material",
        _ => return Err(format!("parameter type {code}")),
    };
    let shape = match v.byte(at + 2)? {
        0 => None,
        1 => Some([v.int(at + 4)?, v.int(at + 8)?]),
        _ => return Err("unknown parameter rank".into()),
    };
    let offset = 57usize.checked_add(v.int(at + 56)?).ok_or("parameter offset")?;
    let size = v.int(at + 60)?;
    require(size == 0 || offset >= end, "parameter extent")?;
    let data = if size == 0 { &[][..] } else { v.bytes(offset, size)? };
    let (cells, tail) = data.split_at(size.checked_sub(v.int(at + 64)?).ok_or("parameter description bounds")?);
    let [rows, cols] = shape.unwrap_or([1, 1]);
    let count = rows.checked_mul(cols.max(1)).filter(|n| *n > 0).ok_or("parameter shape")?;
    let mut descriptions = if tail.is_empty() { vec![] } else { strings(tail, count)? };
    if descriptions.iter().all(String::is_empty) {
        descriptions.clear();
    }
    let mut values = if code == 12 {
        strings(cells, count)?.into_iter().map(Value::String).collect()
    } else if code == 15 {
        require(shape.is_none(), "array heading")?;
        vec![json!(descriptions.first().cloned().unwrap_or_default())]
    } else {
        let width = if matches!(code, 2..=4) { 8 } else { 4 };
        let raw = if shape.is_some() { cells } else { v.bytes(at + 16, width)? };
        require(count <= raw.len() / width, "array extent")?;
        let mut numbers = Vec::new();
        for i in 0..count {
            let value = if width == 8 {
                let x = Data(raw).real(width * i)?;
                let x = if code == 2 { x * 1000. } else { x };
                require(x.is_finite(), "non-finite object input")?;
                json!(x)
            } else {
                let n = Data(raw).int(width * i)? as u32 as i32;
                if code == 13 && matches!(n, 0 | 1) { json!(n == 1) } else { json!(n) }
            };
            numbers.push(value);
        }
        numbers
    };
    let value = if shape.is_some() { Value::Array(values) } else { values.pop().ok_or("missing value")? };
    Ok(Field { name, kind: kind.into(), shape, flags: v.byte(at + 3)? as u8, value, descriptions })
}

impl Project<'_> {
    pub(super) fn source_parameters(&mut self) -> Result<()> {
        let mut book = Source::default();
        let mut mapped = HashMap::new();
        for kind in ["object", "door", "window", "skylight"] {
            for &id in self.db.ids(kind) {
                self.progress.check()?;
                let key = native_guid(id);
                if self.session.model.elements.get(key).is_none() {
                    continue;
                }
                let mut read = || -> Result<Origin> {
                    let part = self.db.one(self.db.get(id), "part")?;
                    let mut read_table = |record: Id,
                                          known: Option<&openarchistudio_core::object::source::TableRef>|
                     -> Result<openarchistudio_core::object::source::TableRef> {
                        let source = native_guid(record);
                        if let Some(&key) = mapped.get(&source) {
                            return Ok(openarchistudio_core::object::source::TableRef { source, data: key });
                        }
                        let data = self.db.get(record);
                        let count = data.int(57)?;
                        require(count <= data.0.len().saturating_sub(73) / 72, "object input count")?;
                        let end = 73 + 72 * count;
                        let mut fields = Vec::with_capacity(count);
                        for i in 0..count {
                            match field(data, 73 + i * 72, end) {
                                Ok(row) => fields.push(row),
                                Err(e) => self.report.partial(record, &format!("parameter {}: {e}", i + 1)),
                            }
                        }
                        let key = if let Some(reference) = known
                            && book.tables.get(&reference.data) == Some(&fields)
                        {
                            reference.data
                        } else {
                            book.tables.insert(source, fields);
                            source
                        };
                        mapped.insert(source, key);
                        Ok(openarchistudio_core::object::source::TableRef { source, data: key })
                    };
                    let user = read_table(self.db.link(part, "params")?, None)?;
                    let mut optional = |role,
                                        known: &openarchistudio_core::object::source::TableRef|
                     -> Result<Option<openarchistudio_core::object::source::TableRef>> {
                        match self.db.many(part, role).as_slice() {
                            [] => Ok(None),
                            [record] => read_table(*record, Some(known)).map(Some),
                            _ => Err(format!("ambiguous {role}")),
                        }
                    };
                    let current = optional("current-inputs", &user);
                    let program = optional("program-inputs", current.as_ref().ok().and_then(|v| v.as_ref()).unwrap_or(&user));
                    let mut valid = |r: Result<Option<_>>| match r {
                        Ok(v) => v,
                        Err(why) => {
                            self.report.partial(id, &why);
                            None
                        }
                    };
                    let object = part.id(51)?;
                    let revision = native_guid(part.id(67)?);
                    let label = |record: Data<'_>, file| -> Option<String> {
                        let name = record.text(file + 6 + 2 * record.int(file).ok()?).ok()?;
                        (!name.is_empty()
                            && !name.chars().any(char::is_control)
                            && name.chars().count() <= openarchistudio_core::model::MAX_TEXT)
                            .then_some(name)
                    };
                    let original_name = label(part, 85).unwrap_or_default();
                    let marker = library::loaded_marker(self.db, self.db.get(id), part);
                    let name = marker.and_then(|r| label(r, 80)).unwrap_or_else(|| original_name.clone());
                    let resolved_revision = marker.and_then(|r| r.id(62).ok()).map(native_guid).unwrap_or(revision);
                    Ok(Origin {
                        original_name,
                        name,
                        resolved_revision,
                        object: native_guid(object),
                        revision,
                        user,
                        current: valid(current),
                        program: valid(program),
                    })
                };
                match read() {
                    Ok(entry) => {
                        book.placements.insert(key, entry);
                    }
                    Err(e) => self.report.partial(id, &e),
                }
            }
        }
        self.session.model_mut().source_inputs = Arc::new(book);
        Ok(())
    }
}
