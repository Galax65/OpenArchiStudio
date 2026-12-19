//! Read the criterion tree and the element property columns of a scheme.
//! A schedule's cached rows can be from a different scheme after a copy.
//! Build a live table only for predicates we can evaluate completely.
use super::{Data, Id, Records, Result, marks::ELEMENT_ID, native_guid, require};
use crate::{
    browser::SourceReport,
    model::{Element, Model, Schedule},
    schedule::{Field, Filter, MAX_FIELDS, Op, Sort},
};
use std::collections::BTreeMap;

pub(super) fn schemes(db: &Records) -> BTreeMap<Id, Data<'_>> {
    db.ids("schedule-scheme")
        .iter()
        .filter_map(|&id| {
            let b = db.get(id);
            Some((b.id(91 + 2 * b.int(81).ok()?).ok()?, b))
        })
        .collect()
}

fn column(key: Id) -> Result<&'static str> {
    Ok(match key {
        0x331f227e9b82bc4fa670e74dabce6289 => ELEMENT_ID,
        0xb8ec9411c505a24e9cc68096849840c8 => "All Surfaces",
        0x48341ba2507e6146b57a39841dd2fa1f => "Top Surface Area",
        0xa72176f2dacf74468d144184eb3d210f => "Bottom Surface Area",
        0x768db2deb6c9904d8260857cd91ffa0d => "Edge Surface Area",
        0x98158bfc3b3e4f4abbce277f83bc8598 => "Net Volume",
        0xee8efb3cbb22fc449b501c73ed16ac42 => "Gross Top Surface Area",
        0x2134b6fa2ce3c04092382ece1bb1f499 => "Gross Bottom Surface Area",
        0x3b9a6cb004d3ab45a581e6b42d104950 => "Gross Edge Surface Area",
        0xb7473adb2397eb47b8bf224761379150 => "Gross Volume",
        0x8aa5a46a2fd3ab4abd84e881f55d4122 => "Surface Area",
        _ => return Err("unknown schedule property".into()),
    })
}

pub(super) fn read(m: &Model, item: &SourceReport, b: Data<'_>) -> Result<Element> {
    const TYPE: Id = 0x7e33bfe0c240c44386e5fb8f2186d7f1;
    const CODE: Id = 0x4f5a48b0a8f79847a06a8efa6ec97e59;
    let p = 433 + 2 * b.int(81)?;
    require(
        b.int(p - 293)? == 3
            && b.id(p - 280)? == TYPE
            && b.number(p - 256)? == 0.
            && b.id(p - 26)? == CODE
            && b.bytes(p - 10, 10)? == [2, 0, 2, 0, 0, 0, 0, 0, 1, 0],
        "unsupported schedule conditions",
    )?;
    let value = b.text(p)?;
    let op = p + 2 * b.int(p)?;
    require(!value.is_empty() && b.bytes(op + 4, 10)? == [0, 0, 1, 0, 0, 0, 0, 0, 1, 0], "unsupported element ID operator")?;
    let q = op + 2 * b.int(op + 14)?;
    require(b.id(q + 226)? == TYPE, "unsupported element constraint")?;
    let of = match b.number(q + 250)? {
        8. => "floor",
        6. => "component",
        _ => return Err("unsupported schedule category".into()),
    };
    let title = q + 1714;
    let mut at = title + 144 + 2 * b.int(title)?;
    let count = b.short(at + 228)?;
    require(count > 0 && count <= MAX_FIELDS, "invalid schedule field count")?;
    let mut sc = Schedule {
        name: item.name.clone(),
        of: of.into(),
        filters: vec![Filter { field: ELEMENT_ID.into(), op: Op::Contains, value: value.into() }],
        ..Default::default()
    };
    for _ in 0..count {
        let heading = at + 282 + 2 * b.int(at)?;
        at = heading + 144 + 2 * b.int(heading)?;
        require(b.short(at - 22)? == 0x204 && b.int(at - 20)? == 185 + 2 * b.int(at)?, "unsupported schedule field encoding")?;
        let name = column(b.id(at + 115 + 2 * b.int(at)?)?)?;
        let total = b.byte(at - 62)? == 1 && !matches!(name, ELEMENT_ID | "All Surfaces");
        let heading = b.text(heading)?;
        let precision = match name {
            ELEMENT_ID | "All Surfaces" => None,
            "Gross Volume" | "Net Volume" => Some(4),
            _ => Some(2),
        };
        let subtotal = b.byte(at - 27)? == 1;
        sc.fields.push(Field {
            name: name.into(), heading: Some(if heading.is_empty() { b.text(at)? } else { heading }),
            total, subtotal, precision, ..Default::default()
        });
        if b.byte(at - 66)? == 1 {
            sc.sort.push(Sort { field: name.into(), descending: false });
        }
    }
    crate::schedule::check(m, &sc)?;
    Ok(Element::Schedule(sc))
}

pub(super) fn definition(
    db: &Records, id: Id, schemes: &BTreeMap<Id, Data<'_>>, item: &SourceReport, m: &Model, levels: &BTreeMap<i32, super::Level>,
) -> Result<(Id, Element)> {
    let key = db.link(db.get(id), "sheet-index")?;
    let scheme = schemes.get(&db.get(key).id(56)?).ok_or("no schedule scheme")?;
    require(native_guid(key) == item.definition, "schedule identity")?;
    let table = if scheme.number(177 + 2 * scheme.int(81)?)? == 0. && scheme.int(140 + 2 * scheme.int(81)?)? == 3 {
        read(m, item, *scheme)?
    } else {
        super::catalogues::read(db, m, item, *scheme, levels)?
    };
    Ok((key, table))
}
