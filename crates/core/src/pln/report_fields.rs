//! The column tree is independent of the schedule's filter dialect.
//! Keep property references and captions even for unsupported criteria.
use super::{Data, Id, Result, native_guid, require};
use crate::{browser::SourceColumn, schedule::MAX_FIELDS};

pub(super) struct Columns {
    pub title_at: usize,
    pub title: String,
    pub fields: Vec<(Id, SourceColumn)>,
}

fn record(b: Data<'_>, heading: usize) -> Result<(usize, usize, Id, SourceColumn)> {
    require(b.short(heading - 2)? == 1, "invalid schedule heading")?;
    let at = heading + 144 + 2 * b.int(heading)?;
    let len = b.int(at)?;
    let size = b.int(at - 20)?;
    require(b.short(at - 22)? == 0x204 && matches!(size.checked_sub(2 * len), Some(185 | 215 | 217)), "unsupported column layout")?;
    let end = at + size;
    b.bytes(at, size)?;
    let key = b.id(at + 115 + 2 * len)?;
    let field = SourceColumn {
        heading: b.text(heading)?,
        name: b.text(at)?,
        code: b.short(at - 14)? as i16,
        property: (key != 0).then(|| native_guid(key)),
        sorted: b.byte(at - 66)? == 1,
        total: b.byte(at - 62)? == 1,
        subtotal: b.byte(at - 27)? == 1,
    };
    Ok((at, end, key, field))
}

pub(super) fn read(b: Data<'_>) -> Result<Columns> {
    // The title's empty record contains the leaf count. Mixed sizes are
    // valid even in one table. A nested heading does not use a leaf slot.
    let marker =
        b.0.windows(6)
            .enumerate()
            .skip(124)
            .find_map(|(p, bytes)| {
                if matches!(bytes, [4, 2, 185 | 215 | 217, 0, 0, 0]) && b.int(p + 22).ok() == Some(0) && b.short(p + 8).ok() == Some(0) {
                    Some(p + 22)
                } else {
                    None
                }
            })
            .ok_or("missing column header")?;
    let title_at = (0..=1024)
        .map_while(|i| marker.checked_sub(144 + i * 2))
        .take_while(|&p| p >= 2)
        .find(|&p| b.short(p - 2).ok() == Some(1) && b.int(p).is_ok_and(|n| p + 144 + n * 2 == marker))
        .ok_or("missing schedule title")?;
    let (at, mut end, key, title) = record(b, title_at)?;
    require(at == marker && key == 0 && title.code == 0 && title.name.is_empty(), "invalid schedule title")?;
    let count = b.short(end + 43)?;
    require(count > 0 && count <= MAX_FIELDS, "invalid schedule column count")?;
    let mut fields = Vec::new();
    let mut leaves = 0;
    while leaves < count {
        require(fields.len() < MAX_FIELDS * 2, "too many nested headings")?;
        let (_, next, key, field) = record(b, end + 97)?;
        if key != 0 || !field.name.is_empty() || field.code != 0 {
            leaves += 1;
        }
        fields.push((key, field));
        end = next;
    }
    Ok(Columns { title_at, title: title.heading, fields })
}
