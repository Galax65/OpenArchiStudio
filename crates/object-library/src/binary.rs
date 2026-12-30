//! Little endian WW library parts. Read only the section directory and
//! metadata required for the index. Script and texture bodies stay on disk.
use super::*;

fn short(data: &[u8], pos: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(array(data, pos)?))
}
fn int(data: &[u8], pos: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(array(data, pos)?))
}

pub(super) fn guid(data: &[u8], at: usize) -> Result<String> {
    let a = int(data, at)?;
    let b = short(data, at + 4)?;
    let c = short(data, at + 6)?;
    let d = u16::from_be_bytes(array(data, at + 8)?);
    let e = u64::from_be_bytes(array(data, at + 8)?) & 0x0000_ffff_ffff_ffff;
    Ok(format!("{a:08x}-{b:04x}-{c:04x}-{d:04x}-{e:012x}"))
}

fn macros(data: &[u8], budget: &mut Budget) -> Result<Vec<Dependency>> {
    if short(data, 6)? != 2 || short(data, 16)? != 1 {
        return Err("unknown macro table version".into());
    }
    let count = int(data, 18)? as usize;
    if count > 16384 || count > data.len() / 38 {
        return Err("bad macro count".into());
    }
    budget.refs += count;
    budget.take(0)?;
    let mut at = 22;
    let mut refs = Vec::with_capacity(count);
    for _ in 0..count {
        if short(data, at)? != 1 {
            return Err("unknown macro reference".into());
        }
        let len = int(data, at + 2)? as usize;
        if len > 1024 || len * 2 + 38 > data.len().saturating_sub(at) {
            return Err("bad macro label".into());
        }
        at += 6;
        let words = data[at..at + len * 2].as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes([p[0], p[1]])).collect::<Vec<_>>();
        let name = String::from_utf16(&words).map_err(|_| "invalid macro name")?;
        at += len * 2;
        refs.push(Dependency { name, guid: guid(data, at)?, revision: guid(data, at + 16)? });
        at += 32;
    }
    Ok(refs)
}

// Offsets in records are relative to the beginning of the table, not
// the enclosing section. The 22, 25 and 26 headers also repeat the version after
// the count. Keep the two readers on the same validated slice.
fn parameter_layout(data: &[u8], length: usize) -> Result<(usize, usize)> {
    let version = short(data, 6)?;
    let start = match version {
        22 | 25 | 26 if short(data, 116)? == version => 112,
        27 => 65,
        _ => return Err("unknown parameter table version".into()),
    };
    let count = int(data, start)?;
    if count > 65536 {
        return Err("bad parameter table length".into());
    }
    let end = 16 + count as usize * 72;
    if start + end > length {
        return Err("bad parameter table length".into());
    }
    Ok((start, end))
}

fn parameter_block(data: &[u8]) -> Result<(&[u8], usize)> {
    let (start, end) = parameter_layout(data, data.len())?;
    Ok((&data[start..], end))
}

pub(super) fn parameters(data: &[u8], part: &mut Part) -> Result<()> {
    let (block, end) = parameter_block(data)?;
    let records = block[16..end].as_chunks::<72>().0;
    part.parameters = Some(records.len() as u32);
    for record in records {
        if short(record, 0)? != 2 || record[2] != 0 {
            continue;
        }
        let name = &record[24..56];
        let name = &name[..name.iter().position(|u| *u == 0).unwrap_or(name.len())];
        if let Some(key) = ["A", "B", "ZZYZX"].iter().find(|k| name.eq_ignore_ascii_case(k.as_bytes())) {
            let mm = f64::from_le_bytes(array(record, 16)?) * 1000.;
            if !mm.is_finite() {
                return Err("non-finite dimension".into());
            }
            part.sizes_mm.insert((*key).to_owned(), mm);
        }
    }
    Ok(())
}

pub(super) fn part(
    r: &mut (impl Read + Seek),
    offset: u64,
    length: u64,
    budget: &mut Budget,
    selection: Option<&BTreeSet<String>>,
) -> Result<Part> {
    if !(128..=u64::from(u32::MAX)).contains(&length) {
        return Err("bad GSM size".into());
    }
    let head = read_at(r, offset, 128)?;
    if !matches!(&head[..2], b"WW" | b"mm") || &head[48..52] != b"DAEH" {
        return Err("unsupported GSM header".into());
    }
    let n = int(&head, 36)? as usize;
    let table = u64::from(int(&head, 52)?);
    let bytes = int(&head, 56)? as usize;
    if n > 4096 || table < 128 || bytes != n * 16 || table + bytes as u64 > length {
        return Err("bad GSM section table".into());
    }
    budget.take(bytes + 128)?;
    let directory = read_at(r, offset + table, bytes)?;
    let mut part = Part {
        version: short(&head, 2)?,
        signature: head[40..44].iter().rev().map(|&b| char::from(b)).collect(),
        guid: guid(&head, 72)?,
        revision: guid(&head, 88)?,
        placeable: head[104] & 1 != 0,
        ..Default::default()
    };
    let mut intervals = Vec::new();
    for row in directory.as_chunks::<16>().0 {
        let start = u64::from(int(row, 4)?);
        let len = int(row, 8)? as usize;
        if start < table + bytes as u64 || len < 16 || start + len as u64 > length {
            return Err("GSM section out of range".into());
        }
        intervals.push((start, start + len as u64));
        let tag = String::from_utf8_lossy(&row[..4].iter().rev().copied().collect::<Vec<_>>()).into_owned();
        if tag.ends_with("SC") && part.scripts.insert(tag.clone(), (offset + start, len)).is_some() {
            part.warnings.push("duplicate script section".into());
        }
        if tag == "3DBN" && part.body_section.replace((offset + start, len)).is_some() {
            return Err("duplicate binary geometry".into());
        }
        if tag == "2DDR" && part.drawing_section.replace((offset + start, len)).is_some() {
            return Err("duplicate stored drawing".into());
        }
        if matches!(tag.as_str(), "GDLP" | "GIFF") {
            let id = int(row, 12)?;
            if (id == 0) == (tag == "GIFF") {
                part.pictures.entry(id).and_modify(|slot| *slot = None).or_insert(Some((offset + start, len)));
            }
        }
        part.sections.push(tag);
        if !matches!(&row[..4], b"SRCM" | b"DRAP") {
            continue;
        }
        if len > 16 << 20 {
            part.warnings.push("large metadata section".into());
            continue;
        }
        // Index every macro call and retain the validated parameter offsets.
        // For parts outside the requested set, the table header suffices for
        // the inventory. A call loads its own full defaults via binary_scripts.
        let deferred = &row[..4] == b"DRAP" && selection.is_some_and(|ids| !part.placeable || !ids.contains(&part.guid));
        let size = if deferred { len.min(128) } else { len };
        budget.take(size)?;
        let data = read_at(r, offset + start, size)?;
        if data[..4] != row[..4] || int(&data, 8)? as usize != len {
            return Err("inconsistent GSM section".into());
        }
        let status = if &row[..4] == b"SRCM" {
            macros(&data, budget).map(|deps| part.dependencies.extend(deps))
        } else {
            part.params = Some((offset + start, len));
            if deferred {
                parameter_layout(&data, len).map(|(_, end)| part.parameters = Some(((end - 16) / 72) as u32))
            } else {
                parameters(&data, &mut part)
            }
        };
        if let Err(e) = status {
            if budget.exhausted {
                return Err(e);
            }
            part.warnings.push(e);
        }
    }
    intervals.sort_unstable();
    if intervals.windows(2).any(|p| p[0].1 > p[1].0) {
        return Err("overlapping GSM sections".into());
    }
    Ok(part)
}

pub(super) fn inputs(bytes: &[u8], scripts: &mut source::Scripts) -> Result<()> {
    if bytes.get(..4) != Some(b"DRAP") || int(bytes, 8)? as usize != bytes.len() {
        return Err("unavailable parameter table".into());
    }
    let (bytes, end) = parameter_block(bytes)?;
    scripts.titles = titles(bytes, end).unwrap_or_default();
    values(bytes, end, scripts)
}

/// The titles of the parameters. After the values come two words of 1, a zero, the length and one text for each record in turn.
fn titles(bytes: &[u8], end: usize) -> Option<BTreeMap<String, source::Title>> {
    let records = bytes.get(16..end)?.as_chunks::<72>().0;
    let ends = records.iter().map(|record| Some(int(record, 56).ok()? as usize + int(record, 60).ok()? as usize));
    let start = ends.collect::<Option<Vec<_>>>()?.into_iter().max()?.max(end);
    let length = int(bytes, start.checked_add(8)?).ok()? as usize;
    let texts = bytes.get(start + 12..)?.get(..length)?;
    let units: Vec<_> = texts.as_chunks::<2>().0.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
    let texts: Vec<_> = units.split(|unit| *unit == 0).collect();
    if texts.len() < records.len() {
        return None;
    }
    let mut found = BTreeMap::new();
    // A row in bold heads those set in from it, and itself.
    let (mut heading, mut bold) = (String::new(), String::new());
    for (record, text) in records.iter().zip(texts) {
        let text = source::line(&String::from_utf16_lossy(text));
        let hidden = record[3] & 0x80 != 0;
        if short(record, 0).ok()? == HEADING {
            if !hidden {
                (heading, bold) = (text, String::new());
            }
            continue;
        }
        if !hidden {
            match record[3] & 3 {
                2 | 3 => bold.clone_from(&text),
                0 => bold.clear(),
                _ => {}
            }
        }
        let heading = if bold.is_empty() { &heading } else { &bold };
        let name = record[24..56].split(|unit| *unit == 0).next().and_then(|name| std::str::from_utf8(name).ok()).unwrap_or_default();
        if !name.is_empty() {
            found.insert(name.to_lowercase(), source::Title { text, heading: heading.clone(), hidden });
        }
    }
    Some(found)
}

/// The values a project stores for a part it places, over those of the part itself. The table is the part's own, without its header.
pub(super) fn placed(table: &[u8], part: &mut Part, scripts: &mut source::Scripts) -> Result<()> {
    let end = 16 + int(table, 0)? as usize * 72;
    if end > 16 + source::MAX_SOURCE_FIELDS * 72 || end > table.len() {
        return Err("bad parameter table length".into());
    }
    let mut own = source::Scripts::default();
    values(table, end, &mut own)?;
    let replaced: BTreeSet<_> = own.constants.keys().filter_map(|key| key.strip_prefix("array:")).collect();
    if !replaced.is_empty() {
        // A shorter placed array replaces all cells of the default, including
        // the unused tail. Visit the old cells once for the whole table.
        let keep = |key: &str| {
            let key = key.strip_prefix("string:").unwrap_or(key);
            key.split_once('[').is_none_or(|(name, _)| !replaced.contains(name))
        };
        scripts.constants.retain(|key, _| keep(key));
        scripts.named.retain(|key, _| keep(key));
    }
    for (size, key) in [("A", "a"), ("B", "b"), ("ZZYZX", "zzyzx")] {
        if let Some((_, mm)) = own.fields.get(key) {
            part.sizes_mm.insert(size.into(), *mm);
        }
    }
    scripts.constants.extend(own.constants);
    if scripts.constants.len() > source::MAX_SOURCE_FIELDS {
        let mut budget = ArrayBudget::default();
        for (key, value) in &scripts.constants {
            if key.contains('[') {
                budget.take(value)?;
            }
        }
    }
    scripts.fields.extend(own.fields);
    scripts.named.extend(own.named);
    scripts.pens.extend(own.pens);
    scripts.names.extend(own.names);
    Ok(())
}

/// Decode view-option tables with exactly the same PARD reader as placements.
/// The table order, parameter spelling and array dimensions belong to the
/// editor. Scalar lengths already use millimetres. Array cells use GDL units.
pub fn view_parameters<T>(
    table: &[u8],
    mut make: impl FnMut(&str, &'static str, bool, [u32; 2], Vec<serde_json::Value>) -> T,
) -> Result<Vec<T>> {
    use serde_json::Value;
    let count = int(table, 0)? as usize;
    if count > source::MAX_SOURCE_FIELDS {
        return Err("view parameter limit".into());
    }
    let mut scripts = source::Scripts::default();
    placed(table, &mut Part::default(), &mut scripts)?;
    let mut fields = Vec::new();
    for row in table[16..16 + count * 72].as_chunks::<72>().0 {
        let tag = short(row, 0)?;
        let kind = match tag {
            0 | 7 => "integer",
            2 => "length",
            3 => "angle",
            4 | 6 => "number",
            5 | 13 => "yesno",
            8 => "line_style",
            9 => "material",
            10 => "fill_pattern",
            11 => "pen",
            12 => "text",
            HEADING => continue,
            16 => "building_material",
            17 => "profile",
            _ => return Err("unsupported view parameter kind".into()),
        };
        let raw = row[24..56].split(|&x| x == 0).next().unwrap_or_default();
        let name = std::str::from_utf8(raw).map_err(|_| "invalid view parameter name")?;
        let key = name.to_lowercase();
        let shape = match row[2] {
            0 => [0, 0],
            1 if int(row, 4)? != 0 => [int(row, 4)?, int(row, 8)?],
            _ => return Err("invalid view parameter dimensions".into()),
        };
        let [rows, columns] = shape;
        let cells =
            rows.max(1).checked_mul(columns.max(1)).filter(|&n| n as usize <= source::MAX_ARRAY_CELLS).ok_or("view parameter size")?;
        let mut values = Vec::with_capacity(cells as usize);
        for i in 0..cells {
            let item = if rows == 0 {
                key.clone()
            } else if let Some(row) = i.checked_div(columns) {
                format!("{key}[{}][{}]", row + 1, i % columns + 1)
            } else {
                format!("{key}[{}]", i + 1)
            };
            let value = if tag == 12 {
                Value::String(scripts.constants.get(&format!("string:{item}")).ok_or("missing view parameter text")?.clone())
            } else if rows == 0
                && let Some(&(_, x)) = scripts.fields.get(&item)
            {
                match tag {
                    5 | 13 => Value::Bool(x != 0.),
                    0 | 7 => Value::from(x as i32),
                    _ => Value::from(x),
                }
            } else {
                let value = scripts.constants.get(&item).ok_or("missing view parameter value")?;
                if matches!(tag, 2..=4 | 6) {
                    let x = value.parse::<f64>().map_err(|_| "view parameter number")?;
                    let x = if tag == 2 { x * 1000. } else { x };
                    Value::Number(serde_json::Number::from_f64(x).ok_or("non-finite view parameter")?)
                } else {
                    let x = value.parse::<i32>().map_err(|_| "view parameter integer")?;
                    if matches!(tag, 5 | 13) { Value::Bool(x != 0) } else { Value::from(x) }
                }
            };
            values.push(value);
        }
        fields.push(make(name, kind, row[3] & 0x80 != 0, shape, values));
    }
    Ok(fields)
}

/// A row of the parameter list that holds no value and heads those after it.
const HEADING: u16 = 15;

/// Sharing a range in the source must not multiply a large text table in memory.
/// Preserve the old payload allowance even for a larger number of small cells.
#[derive(Default)]
struct ArrayBudget {
    cells: usize,
    bytes: usize,
}

impl ArrayBudget {
    fn take(&mut self, value: &str) -> Result<()> {
        self.cells += 1;
        self.bytes += value.len();
        if self.cells > source::MAX_ARRAY_CELLS || self.bytes > 32 << 20 {
            return Err("parameter array limit".into());
        }
        Ok(())
    }
}

fn values(bytes: &[u8], end: usize, scripts: &mut source::Scripts) -> Result<()> {
    let mut budget = ArrayBudget::default();
    for record in bytes[16..end].as_chunks::<72>().0 {
        let raw = record[24..56].split(|x| *x == 0).next().unwrap_or_default();
        let Ok(name) = std::str::from_utf8(raw) else { continue };
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        scripts.names.insert(name.to_lowercase());
        let tag = short(record, 0)?;
        if tag == 12 || record[2] != 0 {
            let offset = u64::from(int(record, 56)?);
            let size = u64::from(int(record, 60)?);
            if size == 0 {
                continue;
            }
            if offset < end as u64 || offset + size > bytes.len() as u64 {
                return Err("invalid parameter data range".into());
            }
            let data = &bytes[offset as usize..(offset + size) as usize];
            let name = name.to_lowercase();
            if tag == 12 && record[2] == 0 && size <= 8192 {
                let units = data.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p)).take_while(|&v| v != 0).collect::<Vec<_>>();
                if let Ok(value) = String::from_utf16(&units) {
                    scripts.constant(format!("string:{name}"), value)?;
                }
            } else if record[2] == 1 && matches!(tag, 0 | 2..=13 | 16 | 17) {
                let rows = int(record, 4)? as usize;
                let columns = int(record, 8)? as usize;
                if rows == 0 {
                    continue;
                }
                let count = rows.checked_mul(columns.max(1)).filter(|n| *n <= source::MAX_ARRAY_CELLS).ok_or("parameter array limit")?;
                // PARD aligns the entire value block, then appends the
                // parameter descriptions. Never interpret that tail as cells.
                let Some(len) = data.len().checked_sub(int(record, 64)? as usize) else {
                    return Err("invalid parameter array size".into());
                };
                let mut values = Vec::new();
                let mut push = |value: String| -> Result<()> {
                    budget.take(&value)?;
                    values.push(value);
                    Ok(())
                };
                match tag {
                    2..=4 | 6 if count * 8 == len => {
                        for cell in data[..len].as_chunks::<8>().0 {
                            let number = f64::from_le_bytes(*cell);
                            if !number.is_finite() {
                                return Err("invalid array parameter".into());
                            }
                            push(number.to_string())?;
                        }
                    }
                    12 if len <= count * 8194 + 8 => {
                        let mut cells = data[..len].as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p));
                        for _ in 0..count {
                            let mut units = Vec::new();
                            loop {
                                match cells.next() {
                                    Some(0) => break,
                                    Some(v) if units.len() < 4096 => units.push(v),
                                    _ => return Err("invalid text array parameter".into()),
                                }
                            }
                            push(String::from_utf16(&units).map_err(|_| "invalid text array encoding")?)?;
                        }
                        if cells.len() > 3 || !len.is_multiple_of(8) {
                            continue;
                        }
                    }
                    0 | 5 | 7..=11 | 13 | 16 | 17 if (count * 4).next_multiple_of(8) == len => {
                        for cell in data[..count * 4].as_chunks::<4>().0 {
                            let number = i32::from_le_bytes(*cell);
                            push(if tag == 13 { i32::from(number != 0) } else { number }.to_string())?;
                        }
                    }
                    _ => continue,
                }
                scripts.constant(format!("array:{name}"), if columns == 0 { rows.to_string() } else { format!("{rows},{columns}") })?;
                let name = if tag == 12 { format!("string:{name}") } else { name };
                for (i, value) in values.into_iter().enumerate() {
                    let key = match i.checked_div(columns) {
                        None => format!("{name}[{}]", i + 1),
                        Some(row) => format!("{name}[{}][{}]", row + 1, i % columns + 1),
                    };
                    if tag == 9 {
                        scripts.named.insert(key.clone(), source::MATERIAL);
                    }
                    scripts.constant(key, value)?;
                }
            }
            continue;
        }
        let (kind, value) = match short(record, 0)? {
            0 => ("integer", i32::from_le_bytes(array(record, 16)?) as f64),
            2 => ("length", f64::from_le_bytes(array(record, 16)?) * 1000.),
            3 => ("angle", f64::from_le_bytes(array(record, 16)?)),
            4 => ("number", f64::from_le_bytes(array(record, 16)?)),
            // PARD line type, surface, fill, pen, building material and profile indices belong to the source
            // project. Preserve their numeric values in expressions without
            // claiming to have found the corresponding target attributes.
            8..=11 | 16 | 17 => {
                scripts.constant(name.to_lowercase(), i32::from_le_bytes(array(record, 16)?).to_string())?;
                match tag {
                    8 => drop(scripts.named.insert(name.to_lowercase(), source::LINE_STYLE)),
                    9 => drop(scripts.named.insert(name.to_lowercase(), source::MATERIAL)),
                    10 => drop(scripts.named.insert(name.to_lowercase(), source::FILL_PATTERN)),
                    11 => drop(scripts.pens.insert(name.to_lowercase())),
                    _ => {}
                }
                continue;
            }
            // A light's switch, a part of its colour from 0 to 1, and its strength.
            5 | 13 => ("yesno", f64::from(int(record, 16)? != 0)),
            6 => ("number", f64::from_le_bytes(array(record, 16)?)),
            7 => ("integer", i32::from_le_bytes(array(record, 16)?) as f64),
            _ => continue,
        };
        scripts.scalar(name, kind, value)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_globals_keep_types_dimensions_visibility_and_native_units() {
        let start = 16 + 72 * 6;
        let mut table = vec![0; start];
        table[0] = 6;
        let records = table[16..].as_chunks_mut::<72>().0;
        for (row, (tag, name)) in
            records.iter_mut().zip([(2, "Width"), (13, "Show"), (12, "Comment"), (2, "Offsets"), (11, "BorderPen"), (15, "Style")])
        {
            row[0] = tag;
            row[24..24 + name.len()].copy_from_slice(name.as_bytes());
        }
        records[0][16..24].copy_from_slice(&0.625f64.to_le_bytes());
        records[1][16] = 1;
        records[1][3] = 0x80;
        records[2][56..60].copy_from_slice(&(start as u32).to_le_bytes());
        records[2][60] = 8;
        records[3][2] = 1;
        records[3][4] = 2;
        records[3][8] = 2;
        records[3][56..60].copy_from_slice(&(start as u32 + 8).to_le_bytes());
        records[3][60] = 40;
        records[3][64] = 8;
        records[4][16..20].copy_from_slice(&(-1i32).to_le_bytes());
        table.extend([b'B', 0, 0, 0, 0, 0, 0, 0]);
        for x in [0.125f64, -0.5, 1., 1.5, 9.] {
            table.extend(x.to_le_bytes());
        }
        let fields =
            view_parameters(&table, |name, kind, hidden, shape, values| serde_json::json!([name, kind, hidden, shape, values])).unwrap();
        assert_eq!(
            fields,
            [
                serde_json::json!(["Width", "length", false, [0, 0], [625.]]),
                serde_json::json!(["Show", "yesno", true, [0, 0], [true]]),
                serde_json::json!(["Comment", "text", false, [0, 0], ["B"]]),
                serde_json::json!(["Offsets", "length", false, [2, 2], [125., -500., 1000., 1500.]]),
                serde_json::json!(["BorderPen", "pen", false, [0, 0], [-1]]),
            ]
        );
        table.pop();
        assert!(view_parameters(&table, |_, _, _, _, _| ()).is_err());
    }

    /// A table of one length, `A`, as a version writes it: the header, the count and records of 72 bytes.
    fn table(version: u16, start: usize) -> Vec<u8> {
        let mut data = vec![0u8; start + 16 + 72];
        data[6..8].copy_from_slice(&version.to_le_bytes());
        data[start..start + 4].copy_from_slice(&1u32.to_le_bytes());
        if start == 112 {
            data[116..118].copy_from_slice(&version.to_le_bytes());
        }
        let record = &mut data[start + 16..];
        record[0] = 2;
        record[16..24].copy_from_slice(&1.25f64.to_le_bytes());
        record[24] = b'A';
        data
    }

    #[test]
    fn titles_and_headings_follow_the_values() {
        let mut data = vec![0u8; 16 + 72 * 6];
        let end = data.len();
        for (record, (tag, hidden, name)) in data[16..].as_chunks_mut::<72>().0.iter_mut().zip([
            (15u16, 0, ""),
            (2, 0, "Depth"),
            (0, 0x81, "style"),
            (2, 2, "gap"),
            (2, 1, "edge"),
            (2, 0, "end"),
        ]) {
            record[..2].copy_from_slice(&tag.to_le_bytes());
            record[3] = hidden;
            record[24..24 + name.len()].copy_from_slice(name.as_bytes());
        }
        // The values of the last record end where the titles start.
        data[16 + 72 * 5 + 56..][..8].copy_from_slice(&[end as u32, 8].map(u32::to_le_bytes).concat());
        let texts: Vec<u8> = "Доска\0Board\u{1}\n depth\0Style\0Gap\0Edge\0\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        data.extend([0; 8].into_iter().chain([1, 0, 1, 0, 0, 0, 0, 0]).chain((texts.len() as u32).to_le_bytes()).chain(texts));
        let all = titles(&data, end).unwrap();
        let title = |text: &str, heading: &str, hidden| source::Title { text: text.into(), heading: heading.into(), hidden };
        assert_eq!((&all["depth"], &all["style"]), (&title("Board depth", "Доска", false), &title("Style", "Доска", true)));
        assert_eq!(
            (&all["gap"], &all["edge"], &all["end"]),
            (&title("Gap", "Gap", false), &title("Edge", "Gap", false), &title("", "Доска", false))
        );
        data.truncate(data.len() - 4);
        assert!(titles(&data, end).is_none(), "titles outside the table");
    }

    #[test]
    fn part_material_placed_cells_replace_surface_indices_including_a_shorter_array() {
        let mut bytes = vec![0u8; 96];
        bytes[0] = 1;
        bytes[16] = 9;
        bytes[18] = 1;
        bytes[20] = 2;
        bytes[40..44].copy_from_slice(b"Face");
        bytes[72] = 88;
        bytes[76] = 8;
        bytes[88] = 11;
        bytes[92] = 29;
        let mut scripts = source::Scripts::default();
        scripts.named.insert("face[3]".into(), source::MATERIAL);
        scripts.constants.insert("face[3]".into(), "5".into());
        placed(&bytes, &mut Part::default(), &mut scripts).unwrap();
        assert_eq!(scripts.named.len(), 2);
        for (cell, index) in [("face[1]", "11"), ("face[2]", "29")] {
            assert_eq!(scripts.named[cell], source::MATERIAL);
            assert_eq!(scripts.constants[cell], index);
        }
    }

    #[test]
    fn a_parameter_table_of_each_version_gives_its_lengths() {
        for (version, start) in [(22, 112), (25, 112), (26, 112), (27, 65)] {
            let mut part = Part::default();
            parameters(&table(version, start), &mut part).unwrap();
            assert_eq!((part.parameters, part.sizes_mm["A"]), (Some(1), 1250.), "version {version}");
        }
        for (version, start) in [(21, 112), (28, 65)] {
            assert!(parameters(&table(version, start), &mut Part::default()).is_err(), "version {version}");
        }
        let mut other = table(22, 112);
        other[116] = 25;
        assert!(parameters(&other, &mut Part::default()).is_err(), "two versions in one header");
        let mut short = table(22, 112);
        short[112] = 2;
        assert!(parameters(&short, &mut Part::default()).is_err(), "a record outside the table");
    }
}
