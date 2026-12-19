//! Read the criterion tree and the element property columns of a scheme.
//! A schedule's cached rows can be from a different scheme after a copy.
//! Build a live table only for predicates we can evaluate completely.
use super::{Data, Id, Records, Result, marks::ELEMENT_ID, native_guid, require};
use crate::{
    browser::SourceReport,
    model::{Element, Model, Schedule},
    schedule::{Field, Filter, Op, Sort},
};
use std::collections::BTreeMap;

pub(super) fn schemes(db: &Records) -> BTreeMap<Id, Data<'_>> {
    ["schedule-scheme", "component-scheme", "surface-scheme"]
        .into_iter()
        .flat_map(|role| db.ids(role))
        .filter_map(|&id| {
            let b = db.get(id);
            let code = 87 + 2 * b.int(81).ok()?;
            let key = b.id(49).ok()?;
            (b.id(code + 4 + 2 * b.int(code).ok()?).ok()? == key).then_some((key, b))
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

fn read(m: &Model, item: &SourceReport, b: Data<'_>, columns: &super::report_fields::Columns) -> Result<Element> {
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
    require(title == columns.title_at, "inconsistent schedule title")?;
    let mut sc = Schedule {
        name: item.name.clone(),
        of: of.into(),
        filters: vec![Filter { field: ELEMENT_ID.into(), op: Op::Contains, value: value.into() }],
        ..Default::default()
    };
    for (key, field) in &columns.fields {
        let name = column(*key)?;
        let total = field.total && !matches!(name, ELEMENT_ID | "All Surfaces");
        let precision = match name {
            ELEMENT_ID | "All Surfaces" => None,
            "Gross Volume" | "Net Volume" => Some(4),
            _ => Some(2),
        };
        let subtotal = field.subtotal;
        sc.fields.push(Field {
            name: name.into(),
            heading: Some(if field.heading.is_empty() { &field.name } else { &field.heading }.clone()),
            total,
            subtotal,
            precision,
            ..Default::default()
        });
        if field.sorted {
            sc.sort.push(Sort { field: name.into(), descending: false });
        }
    }
    crate::schedule::check(m, &sc)?;
    Ok(Element::Schedule(sc))
}

/// A component scheme addresses the construction layers, not a library
/// object. Blank records in the field tree are spanning column headings.
fn materials(m: &Model, item: &SourceReport, b: Data<'_>, columns: &super::report_fields::Columns) -> Result<Element> {
    let mut sc = Schedule { name: item.name.clone(), of: "buildingmaterial".into(), ..Default::default() };
    let offset = 2 * b.int(81)?;
    let count = b.int(140 + offset)?;
    if count != 0 {
        require(count == 7, "unsupported material filter")?;
        for (i, kind) in [1., 2., 3., 8., 9., 71., 70.].into_iter().enumerate() {
            let at = offset + 153 + i * 254;
            require(
                b.id(at)? == 0x7e33bfe0c240c44386e5fb8f2186d7f1 && b.number(at + 24)? == kind && b.byte(at + 50)? == usize::from(i >= 4),
                "unsupported material criterion",
            )?;
        }
        // Wall, column, beam, slab and roof. The last two exclusions are
        // non-physical items, absent from a material breakdown.
        for value in ["ceiling", "footing"] {
            sc.filters.push(Filter { field: "Category".into(), op: Op::NotEquals, value: value.into() });
        }
    }
    require(columns.title_at == offset + 1327 + count * 254, "unsupported material header")?;
    for (key, f) in &columns.fields {
        let name = match *key {
            0 if f.code == 0 && f.name.is_empty() => continue,
            0x6f8fa5693bdd8d47b5ef09a16bd0c548 => "Mark",
            0x53628225f226304dbe1b0ffbb1314903 => "Layer",
            0xce6c902e429a494eae45193d0d709cc4 => "Cut Pattern",
            0xa0562790d1712b40b639640ba5837a95 => "ID",
            0xcbc536a926513541bd87d2a46aef5a07 => "Material",
            0x3403ff88b9fa104b936133d4b6903b91 => "Thickness",
            0xfa71a3b532fd8746adad6dde020cce0a => "Volume",
            0xd219a7a603c31d4e8c29c33b6d03e2a5 => "Area",
            _ => return Err("unsupported construction field".into()),
        };
        let label = if f.heading.is_empty() { &f.name } else { &f.heading };
        let heading = if name == "Thickness" {
            // Thickness is a length in the project's display units.
            label.split('[').next().unwrap_or(label).trim_end().to_owned()
        } else {
            label.clone()
        };
        sc.fields.push(Field {
            name: name.into(),
            heading: Some(heading),
            total: f.total,
            precision: match name { "Volume" => Some(4), "Area" => Some(2), _ => None },
            ..Default::default()
        });
        if f.sorted { sc.sort.push(Sort { field: name.into(), descending: false }); }
    }
    crate::schedule::check(m, &sc)?;
    Ok(Element::Schedule(sc))
}

pub(super) fn definition(
    db: &Records,
    id: Id,
    schemes: &BTreeMap<Id, Data<'_>>,
    item: &mut SourceReport,
    m: &Model,
    levels: &BTreeMap<i32, super::Level>,
) -> Result<(Id, Element)> {
    let key = db.link(db.get(id), "sheet-index")?;
    let scheme = schemes.get(&db.get(key).id(56)?).ok_or("no schedule scheme")?;
    require(native_guid(key) == item.definition, "schedule identity")?;
    let table = super::report_fields::read(*scheme)?;
    item.title = table.title.clone();
    item.columns = table.fields.iter().map(|(_, f)| f.clone()).collect();
    if item.subject == crate::browser::ReportSubject::Components {
        return Ok((key, materials(m, item, *scheme, &table)?));
    }
    require(item.subject == crate::browser::ReportSubject::Elements, "unsupported surface schedule")?;
    let result = if scheme.number(177 + 2 * scheme.int(81)?)? == 0. && scheme.int(140 + 2 * scheme.int(81)?)? == 3 {
        read(m, item, *scheme, &table)?
    } else {
        super::catalogues::read(db, m, item, *scheme, levels, &table)?
    };
    Ok((key, result))
}
