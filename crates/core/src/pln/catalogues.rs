//! Scheme variants with typed columns and a single category, optionally
//! restricted to one home storey. Never copy cached table cell contents.
use super::{Data, Id, Level, Result, require};
use crate::{
    browser::SourceReport,
    model::{Element, Model, Schedule},
    schedule::{Field, Filter, MAX_FIELDS, Op, Sort},
};
use std::collections::BTreeMap;

fn property(b: Data<'_>, at: usize, category: &str) -> Result<&'static str> {
    let code = b.short(at - 14)? as i16;
    Ok(match (b.id(at + 115 + b.int(at)? * 2)?, code) {
        (0x807936775a3d2b459900d88c53e82176, _) => "Number",
        (0xebd1f8caad0bde48aea49932eca3d913, _) => "Name",
        (0xfa3d8b9fd7392d47a258b988427c7ef9, _) => "Area",
        (0x6f8fa5693bdd8d47b5ef09a16bd0c548, _) if matches!(category, "door" | "window") => "Mark",
        (0x6f8fa5693bdd8d47b5ef09a16bd0c548, _) => super::marks::ELEMENT_ID,
        (0x90c5cfb8a358cf43a1591b23bd3e8596, _) => "Library Part Name",
        (0x424b7c5604497248bdfd8bab914989bc, _) => "Length A",
        (0x78769a12d552a84581f15d860585ceef, _) => "Width B",
        (0x1ee6e916d3e84e4f8c559192febde605, _) => "Height Z",
        (0x0e28c5fdd8898f48a9cb0f1aeafb2c31, _) => "From Room Number",
        (0x59fa184e6edcf449ba59eaaabb3245bf, _) => "To Room Number",
        (0xc80fcac0efe1e841a8c56b1e1ca6b865, _) => "Nominal Size",
        (0xc46b5e3ce9e8344baac4637532d440eb, _) => "Handing",
        (0x40b310f155cf3446ade1352093207c7a, _) => "Sill",
        (0x3ed95c94c4f41d4fb97af50c23b101f9, _) => "Head Height",
        (0x6cdc35f14b61894099ff2bde127af250, _) if category == "wall" => "Material",
        (0x0bb1b630edb0ea468ba004230bf038d0, _) if category == "wall" => "Net Volume",
        (0x521bc0db19b14e4e91f04721ec8b6920, _) if category == "wall" => "Thickness",
        (0x1676c4c1dd2bbf4992fbcac1206bf171, _) if category == "wall" => "Height",
        (0x9bffdc3a07ff11418540d2f733aa9a84, _) if category == "wall" => "Plan Area",
        (0x32a839d84778f24fa0e01063d358a953, _) if category == "wall" => "Perimeter",
        (0xde233605d509544a854d19a083c1c58f, _) if category == "toposolid" => "Top Surface Area",
        (0, -1003) => "Count",
        (0, -1599) => "Plan Symbol",
        (0, -1046) => "Axonometric Preview",
        (0, -1032) => "Front Preview",
        _ => return Err("unsupported catalogue property".into()),
    })
}

pub(super) fn read(m: &Model, item: &SourceReport, b: Data<'_>, levels: &BTreeMap<i32, Level>) -> Result<Element> {
    const TYPE: Id = 0x7e33bfe0c240c44386e5fb8f2186d7f1;
    let offset = 2 * b.int(81)?;
    let count = b.int(offset + 140)?;
    let first = offset + 153;
    require(b.id(first)? == TYPE && matches!(count, 3 | 4), "unsupported catalogue predicate")?;
    let category = match b.number(first + 24)? {
        1. => "wall",
        10. => "toposolid",
        17. => "room",
        6. => "component",
        4. => "window",
        5. => "door",
        _ => return Err("unsupported catalogue category".into()),
    };
    let mut sc = Schedule { name: item.name.clone(), of: category.into(), ..Default::default() };
    if category == "component" {
        // Imported shells, voids and free-form bodies are also components.
        // They are not placed library parts.
        sc.filters.push(Filter { field: "Library Part Name".into(), op: Op::HasValue, value: serde_json::Value::Null });
    }
    if count == 4 {
        let at = first + 254;
        require(
            b.id(at)? == 0x4f5a48b0a8f79847a06a8efa6ec97e59 && b.short(at + 24)? == 1 && b.byte(at + 46)? == 0,
            "unsupported storey predicate",
        )?;
        let floor = b.text(at + 26)?.parse::<i32>().map_err(|_| "invalid storey number")?;
        let name = &levels.get(&floor).ok_or("missing catalogue storey")?.name;
        sc.filters.push(Filter { field: "Level".into(), op: Op::Equals, value: name.clone().into() });
    }
    let exclude = first + (count - 2) * 254;
    for (p, value) in [(exclude, 71.), (exclude + 254, 70.)] {
        require(b.id(p)? == TYPE && b.number(p + 24)? == value, "unsupported catalogue exclusions")?;
    }
    let title = offset + 2089 + (count - 3) * 254 + if category == "door" { 234 } else { 0 };
    require(b.text(title)? == b.text(81)?, "inconsistent catalogue title")?;
    let mut at = title + 144 + 2 * b.int(title)?;
    // The empty field preceding the column table declares the record size.
    // Short fields occur in both surface-area and region schedules.
    let size = b.int(at - 20)?;
    require(b.short(at - 22)? == 0x204 && b.int(at)? == 0 && matches!(size, 185 | 215), "unsupported catalogue layout")?;
    let columns = b.short(at + size + 43)?;
    require(columns > 0 && columns <= MAX_FIELDS, "invalid catalogue field count")?;
    for _ in 0..columns {
        let heading = at + size + 97 + 2 * b.int(at)?;
        at = heading + 144 + 2 * b.int(heading)?;
        require(b.short(at - 22)? == 0x204 && b.int(at - 20)? == size + 2 * b.int(at)?, "unsupported catalogue field")?;
        let name = property(b, at, category)?;
        let caption = b.text(heading)?;
        let preview = crate::schedule::is_preview(name);
        sc.fields.push(Field {
            name: name.into(),
            heading: Some(if caption.is_empty() { b.text(at)? } else { caption }),
            total: b.byte(at - 62)? == 1,
            precision: match name {
                "Area" | "Plan Area" | "Top Surface Area" => Some(2),
                "Net Volume" => Some(4),
                "Thickness" | "Height" | "Perimeter" => Some(0),
                _ => None,
            },
            ..Default::default()
        });
        if !preview && b.byte(at - 66)? == 1 {
            sc.sort.push(Sort { field: name.into(), descending: false });
        }
    }
    crate::schedule::check(m, &sc)?;
    Ok(Element::Schedule(sc))
}
