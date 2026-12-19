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

/// Surface schemes carry a second, independent condition block for the
/// elements which cover the measured finish.
fn surfaces(m: &Model, item: &SourceReport, b: Data<'_>, columns: &super::report_fields::Columns) -> Result<Element> {
    let mut sc = Schedule { name: item.name.clone(), of: "finish".into(), ..Default::default() };
    let offset = 2 * b.int(81)?;
    let count = b.int(140 + offset)?;
    let start = 153 + offset;
    let category = |pos, value: f64, end: bool| -> Result<()> {
        require(
            b.id(pos)? == 0x7e33bfe0c240c44386e5fb8f2186d7f1 && b.number(pos + 24)? == value && b.byte(pos + 50)? == usize::from(end),
            "unsupported finish category",
        )
    };
    let last = match count {
        3 => {
            category(start, 0., true)?;
            start + 254
        }
        7 => {
            // Window, door, skylight or corner window. The following
            // predicate excludes a substring in the finish name.
            for (i, n) in [4., 5., 44., 4.].into_iter().enumerate() {
                category(start + 254 * i, n, i == 3)?;
            }
            let p = start + 4 * 254;
            require(b.id(p)? == 0x4f5a48b0a8f79847a06a8efa6ec97e59 && b.byte(p + 24)? == 1, "unsupported finish predicate")?;
            let text = b.text(p + 26)?;
            require(!text.is_empty(), "empty finish condition")?;
            sc.filters.push(Filter { field: "Opening".into(), op: Op::Equals, value: true.into() });
            sc.filters.push(Filter { field: "Surface".into(), op: Op::NotContains, value: text.into() });
            p + 252 + 2 * b.int(p + 26)?
        }
        9 => {
            for (i, n) in [1., 2., 3., 8., 9.].into_iter().enumerate() {
                category(start + 254 * i, n, false)?;
            }
            let p = start + 5 * 254;
            require(b.id(p)? == 0xb925cea2602c52488ac062fefe90d34f && b.byte(p + 27)? == 1, "unsupported stair predicate")?;
            category(p + 247, 43., true)?;
            sc.filters.push(Filter { field: "Construction".into(), op: Op::Equals, value: true.into() });
            p + 247 + 254
        }
        _ => return Err("unsupported surface criteria".into()),
    };
    category(last, 71., true)?;
    category(last + 254, 70., true)?;
    require(columns.title_at == last + 2 * 254 + 1174, "unsupported surface header")?;
    if let Some(at) = b.0.len().checked_sub(4676)
        && b.id(at)? == 0x992035b625bdba45bfbebcb486224a5d
    {
        require(b.int(at - 13)? == 18, "unsupported contact group")?;
        let key = b.int(at + 26)?.checked_add(5).ok_or("invalid contact layer combination")?;
        sc.contact_layers = Some(u32::try_from(key).map_err(|_| "invalid contact layers")?);
    }
    for (key, f) in &columns.fields {
        let name = match (*key, f.code) {
            (0x00a26ba1c1271a4d9c7f4f2f9c5c6e21, _) => "Category",
            (0x6f8fa5693bdd8d47b5ef09a16bd0c548, _) => "Mark",
            (0xc98b270d5c6cc848a339ee710606e848, _) => "Surface",
            (0x5ebe1845efaa034ab77f64d95f7ac219, _) => "Surface Override",
            (0x9f74e505e2a8a845bc4dcef89b76b079, _) => "RGB",
            (0x42f22a8fb9a6bf468b3aa9ae5a9d0eac, _) => "Surface Pattern",
            (0, -1600) => "Axonometric Preview",
            (0, -1596) => "Color",
            (0, -1592) => "Area",
            _ => return Err("unsupported finish field".into()),
        };
        let label = if f.heading.is_empty() { &f.name } else { &f.heading };
        sc.fields.push(Field {
            name: name.into(),
            heading: Some(label.clone()),
            total: f.total && name == "Area",
            precision: (name == "Area").then_some(2),
            ..Default::default()
        });
        if f.sorted && !crate::schedule::is_preview(name) {
            sc.sort.push(Sort { field: name.into(), descending: false });
        }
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
    if item.subject == crate::browser::ReportSubject::Surfaces {
        return Ok((key, surfaces(m, item, *scheme, &table)?));
    }
    require(item.subject == crate::browser::ReportSubject::Elements, "unsupported schedule type")?;
    let result = if scheme.number(177 + 2 * scheme.int(81)?)? == 0. && scheme.int(140 + 2 * scheme.int(81)?)? == 3 {
        read(m, item, *scheme, &table)?
    } else {
        super::catalogues::read(db, m, item, *scheme, levels, &table)?
    };
    Ok((key, result))
}
