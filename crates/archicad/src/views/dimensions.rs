//! Dimension standards linked to the saved view or working plan.
//! Names may be localized, renamed or repeated. Follow the association.

use super::{Data, Id, Records, Result, require};
use openarchistudio_core::{dims::DimensionFormat, units::Units};

const STANDARD: Id = 0xd8bc931c56d42a4ba06292c3133b5afa;
const OWNER: Id = 0xd590d08f4fb9ad4a8b5de5409c90bf4f;

pub(super) fn format(db: &Records, options: Data<'_>) -> Result<Option<DimensionFormat>> {
    let ids = db.many(options, "view-dimensions");
    if ids.is_empty() {
        return Ok(None);
    }
    let &[id] = ids.as_slice() else { return Err("ambiguous dimension settings".into()) };
    let row = db.get(id);
    let (parent, standard) = links(row)?;
    require(db.is(parent, "view-options") && std::ptr::eq(db.get(parent).0, options.0), "mismatched dimension settings owner")?;
    let Some(standard) = standard else { return Ok(None) };
    require(db.is(standard, "dimension-standard"), "missing dimension standard")?;
    let record = db.get(standard);
    require(row.text(53)? == record.text(49)?, "stale dimension standard link")?;
    read(record).map(Some)
}

/// A named setting without a standard link is only source metadata.
fn links(v: Data<'_>) -> Result<(Id, Option<Id>)> {
    let n = v.int(53)?;
    require(
        n <= 65536
            && v.int(35)? == 18 + 2 * n
            && v.short(39)? == 1
            && matches!(v.short(41)?, 130 | 131)
            && v.int(43)? == 3
            && v.short(51)? == 1,
        "dimension settings record",
    )?;
    let at = 57 + 2 * n;
    let size = v.int(at)?;
    require(
        matches!(size, 36 | 69) && v.0.len() == at + 4 + size && v.short(at + 4)? == 1 && v.byte(at + 3 + size)? == 0,
        "dimension settings links",
    )?;
    let (mut owner, mut standard) = (None, None);
    for link in v.bytes(at + 6, size - 3)?.as_chunks::<33>().0 {
        let link = Data(link);
        require(link.byte(0)? == 0x12, "dimension settings relation")?;
        let key = link.id(17)?;
        match link.id(1)? {
            OWNER if owner.is_none() => owner = Some(key),
            STANDARD if standard.is_none() => standard = Some(key),
            _ => return Err("ambiguous dimension settings link".into()),
        }
    }
    Ok((owner.ok_or("missing dimension settings owner")?, standard))
}

fn read(v: Data<'_>) -> Result<DimensionFormat> {
    let n = v.int(49)?;
    require(
        n <= 65536
            && v.int(35)? == 122 + 2 * n
            && matches!(v.short(39)?, 130 | 131)
            && v.int(41)? == 3
            && v.short(45)? == 1
            && v.short(47)? == 1,
        "dimension standard header",
    )?;
    let base = 53 + 2 * n;
    require(v.short(base)? > 0 && v.short(base + 2)? == 1, "dimension standard index")?;
    v.bytes(base, 108)?;
    // The first three fields are linear, angular and radial preferences.
    // The view currently uses one format for both kinds of length.
    let at = base + 4;
    require(v.bytes(at, 12)? == v.bytes(at + 24, 12)?, "separate linear and radial dimension formats")?;
    let units = match v.short(at)? {
        1 => Units::Metres,
        3 => Units::Millimetres,
        _ => return Err("unsupported dimension length unit".into()),
    };
    let places = v.short(at + 4)?;
    require(
        places <= 4 && v.short(at + 6)? == 1 && v.byte(at + 8)? == 0 && v.byte(at + 9)? <= 1 && v.short(at + 10)? == 1,
        "unsupported dimension precision or zero settings",
    )?;
    let format = DimensionFormat { units, decimals: Some(places as u8), trim_zeros: v.byte(at + 9)? != 0 };
    format.check()?;
    Ok(format)
}

#[test]
fn view_dimension_format_uses_the_linked_record_and_declines_mixed_precision() {
    let mut row = vec![0u8; 57];
    row[35] = 18;
    row[39] = 1;
    row[41] = 130;
    row[43] = 3;
    row[51] = 1;
    row.extend(69u32.to_le_bytes());
    row.extend(1u16.to_le_bytes());
    for (role, key) in [(OWNER, 17u128), (STANDARD, 24u128)] {
        row.push(0x12);
        row.extend(role.to_be_bytes());
        row.extend(key.to_be_bytes());
    }
    row.push(0);
    assert_eq!(links(Data(&row)).unwrap(), (17, Some(24)));
    row[97..113].copy_from_slice(&OWNER.to_be_bytes());
    assert!(links(Data(&row)).is_err());

    let mut bytes = vec![0u8; 163];
    bytes[35] = 124;
    bytes[39] = 131;
    bytes[41] = 3;
    bytes[45] = 1;
    bytes[47] = 1;
    bytes[49] = 1;
    bytes[53] = b'F';
    bytes[55] = 5;
    bytes[57] = 1;
    for at in [59, 83] {
        bytes[at] = 1;
        bytes[at + 2] = 8;
        bytes[at + 4] = 3;
        bytes[at + 6] = 1;
        bytes[at + 9] = 1;
        bytes[at + 10] = 1;
    }
    let format = read(Data(&bytes)).unwrap();
    assert_eq!(format.units, Units::Metres);
    assert_eq!(format.decimals, Some(3));
    assert!(format.trim_zeros);
    assert_eq!(format.length(&Default::default(), 1250.), "1.25");
    assert!(read(Data(&bytes[..100])).is_err());
    bytes[63] = 0;
    assert!(read(Data(&bytes)).is_err());
    bytes[87] = 0;
    bytes[59] = 3;
    bytes[83] = 3;
    assert_eq!(read(Data(&bytes)).unwrap().units, Units::Millimetres);
    bytes[67] = 1;
    bytes[91] = 1;
    assert!(read(Data(&bytes)).is_err());
}
