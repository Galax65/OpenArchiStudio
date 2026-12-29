//! The column tree is independent of the schedule's filter dialect.
//! Keep property references and captions even for unsupported criteria.
use super::{Data, Id, Result, native_guid, require};
use openarchistudio_core::{browser::SourceColumn, schedule::MAX_FIELDS};

pub(super) struct Columns {
    pub title_at: usize,
    pub title: String,
    pub fields: Vec<(Id, SourceColumn)>,
    /// Positions for page-format attributes and the section after the column tree.
    pub headings: Vec<usize>,
    pub end: usize,
}

#[derive(Clone, Copy)]
struct Layout {
    tag: usize,
    header: usize,
    count: usize,
    next: usize,
    sort: usize,
    total: usize,
}

impl Layout {
    fn new(b: Data<'_>) -> Result<Self> {
        match b.short(43)? {
            130 => Ok(Self { tag: 0x204, header: 144, count: 43, next: 97, sort: 66, total: 62 }),
            131 => Ok(Self { tag: 0x304, header: 160, count: 98, next: 152, sort: 82, total: 74 }),
            _ => Err("unsupported column format".into()),
        }
    }
}

fn record(b: Data<'_>, heading: usize, layout: Layout) -> Result<(usize, usize, Id, SourceColumn)> {
    require(b.short(heading - 2)? == 1, "invalid schedule heading")?;
    let at = heading + layout.header + 2 * b.int(heading)?;
    let len = b.int(at)?;
    let size = b.int(at - 20)?;
    require(b.short(at - 22)? == layout.tag && matches!(size.checked_sub(2 * len), Some(185 | 215 | 217)), "unsupported column layout")?;
    let end = at + size;
    b.bytes(at, size)?;
    let key = b.id(at + 115 + 2 * len)?;
    let field = SourceColumn {
        heading: b.text(heading)?,
        name: b.text(at)?,
        code: b.short(at - 14)? as i16,
        property: (key != 0).then(|| native_guid(key)),
        sorted: b.byte(at - layout.sort)? == 1,
        total: b.byte(at - layout.total)? == 1,
        subtotal: b.byte(at - 27)? == 1,
    };
    Ok((at, end, key, field))
}

pub(super) fn read(b: Data<'_>) -> Result<Columns> {
    // The title's empty record contains the leaf count. Mixed sizes are
    // valid even in one table. A nested heading does not use a leaf slot.
    let layout = Layout::new(b)?;
    let marker =
        b.0.windows(6)
            .enumerate()
            .skip(124)
            .find_map(|(p, bytes)| {
                if matches!(bytes, [4, _, 185 | 215 | 217, 0, 0, 0])
                    && b.short(p).ok() == Some(layout.tag)
                    && b.int(p + 22).ok() == Some(0)
                    && b.short(p + 8).ok() == Some(0)
                {
                    Some(p + 22)
                } else {
                    None
                }
            })
            .ok_or("missing column header")?;
    let title_at = (0..=1024)
        .map_while(|i| marker.checked_sub(layout.header + i * 2))
        .take_while(|&p| p >= 2)
        .find(|&p| b.short(p - 2).ok() == Some(1) && b.int(p).is_ok_and(|n| p + layout.header + n * 2 == marker))
        .ok_or("missing schedule title")?;
    let (at, mut end, key, title) = record(b, title_at, layout)?;
    require(at == marker && key == 0 && title.code == 0 && title.name.is_empty(), "invalid schedule title")?;
    let count = b.short(end + layout.count)?;
    require(count > 0 && count <= MAX_FIELDS, "invalid schedule column count")?;
    let mut fields = Vec::new();
    let mut headings = Vec::new();
    let mut leaves = 0;
    while leaves < count {
        require(fields.len() < MAX_FIELDS * 2, "too many nested headings")?;
        let heading = end + layout.next;
        let (_, next, key, field) = record(b, heading, layout)?;
        if key != 0 || !field.name.is_empty() || field.code != 0 {
            leaves += 1;
        }
        fields.push((key, field));
        headings.push(heading);
        end = next;
    }
    Ok(Columns { title_at, title: title.heading, fields, headings, end })
}
