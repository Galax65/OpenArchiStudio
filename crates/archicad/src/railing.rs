//! A path can have a prototype and one or more real railing segments.
//! The segment ID precedes its height (see the Rodeo PLN field notes).
//! Read only the two observed layouts and keep unsupported railings editable.
use super::{Data, Id, Result, Session, construct, json, require};

mod components;
pub(super) use components::{component_type, panels};

pub(super) const NODES: Id = 0x00b2cffacf79a7419b7a77fc2893d38c;
pub(super) const LIST: Id = 0x0d60448f1720d848aa573802cf7e9cc0;

// Relations can precede their prototype, with other relations in between.
// Keep only the one contiguous list in the declared order. The other link
// belongs to the prototype and must not enter the path.
pub(super) fn placements<'a>(owner: Data<'_>, tag: Id, ids: &'a [Id]) -> Result<&'a [Id]> {
    let count = ids.len().checked_sub(1).filter(|n| *n > 0).ok_or("missing railing members")?;
    let mut positions = owner.0.windows(16).enumerate().filter(|(_, s)| *s == tag.to_be_bytes());
    let (at, _) = positions.next().ok_or("missing railing relation")?;
    require(at > 0 && positions.next().is_none(), "ambiguous railing relation")?;
    let start = match owner.byte(at - 1)? {
        0x11 if count == 1 => at + 16,
        1 if owner.int(at + 16)? == count => at + 20,
        _ => return Err("inconsistent railing member count".into()),
    };
    let first = owner.id(start)?;
    let skip = usize::from(ids[0] != first);
    let list = &ids[skip..skip + count];
    for (i, &id) in list.iter().enumerate() {
        require(owner.id(start + i * 16)? == id, "unordered railing members")?;
    }
    Ok(list)
}

fn segment_fields(v: Data<'_>) -> Result<usize> {
    require(v.short(55)? == 3 && v.id(59)? == v.id(0)? && v.short(75)? == 7, "railing segment version table")?;
    // The optional component has its own directory. An unfamiliar revision
    // should leave the owner and its node elevations available.
    let name = match v.short(53)? {
        130 => 125,
        131 if v.int(107)? == 98 => 125 + 7 * 4 + 98,
        _ => return Err("unknown railing segment layout".into()),
    };
    v.text(name)?;
    let end = name + 4 + v.int(name)? * 2;
    require(v.bytes(end, 5)? == [0; 5], "unknown segment fields")?;
    Ok(end + 5)
}

fn height(v: Data<'_>) -> Result<f64> {
    let height = v.mm(segment_fields(v)?)?;
    require(height > 0. && height <= openarchistudio_core::model::MAX_COORD, "railing height")?;
    Ok(height)
}

pub(super) fn uniform_height<'a>(owner: Data<'_>, nodes: usize, ids: &[Id], record: impl Fn(Id) -> Data<'a>) -> Result<f64> {
    require(nodes >= 2 && ids.len() == nodes, "inconsistent railing segment count")?;
    let mut common = None;
    for &id in placements(owner, LIST, ids)? {
        let value = height(record(id))?;
        require(common.is_none_or(|h| h == value), "varying segment heights")?;
        common = Some(value);
    }
    common.ok_or_else(|| "empty railing segment list".into())
}

pub(super) fn type_for(s: &mut Session, height: f64) -> Result<String> {
    let types = &s.model.types.railing;
    let default = s.model.default_type("railing").ok_or("missing default railing type")?;
    let base = &types[default];
    let spacing = base.spacing;
    if base.height == height && base.rails.is_empty() {
        return Ok(default.to_owned());
    }
    let stem = format!("Railing {height} mm");
    let mut name = stem.clone();
    let mut i = 1;
    while let Some(t) = types.get(&name) {
        if t.height == height && t.spacing == spacing && t.rails.is_empty() && t.posts.is_empty() && t.panel.is_none() {
            return Ok(name);
        }
        i += 1;
        name = format!("{stem} ({i})");
    }
    construct(s, "type", &json!({"category":"railing","name":name,"height":height,"spacing":spacing}))?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(revision: u16, text: &str, metres: f64) -> Vec<u8> {
        let mut v = vec![0; if revision == 131 { 251 } else { 125 }];
        v[53..55].copy_from_slice(&revision.to_le_bytes());
        v[55] = 3;
        v[75] = 7;
        if revision == 131 {
            v[107] = 98;
        }
        v.extend((text.encode_utf16().count() as u32).to_le_bytes());
        v.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        v.extend([0; 5]);
        v.extend(metres.to_le_bytes());
        v
    }

    fn owner(ids: &[Id]) -> Vec<u8> {
        let mut bytes = ids[0].to_be_bytes().to_vec();
        bytes.push(if ids.len() == 2 { 0x11 } else { 1 });
        bytes.extend(LIST.to_be_bytes());
        if ids.len() > 2 {
            bytes.extend(((ids.len() - 1) as u32).to_le_bytes());
        }
        bytes.extend(ids[1..].iter().flat_map(|id| id.to_be_bytes()));
        bytes
    }

    #[test]
    fn railing_segment_skips_the_prototype_and_tracks_the_real_chain() {
        let a = segment(130, "Сегмент 🏠", 0.9);
        let b = segment(131, "S-123", 1.2);
        let rows = |id| if id == 1 { Data(&a) } else { Data(&b) };
        let single = owner(&[0, 1]);
        let chain = owner(&[1, 2, 3]);
        assert_eq!(uniform_height(Data(&single), 2, &[0, 1], rows).unwrap(), 900.);
        assert_eq!(uniform_height(Data(&chain), 3, &[1, 2, 3], rows).unwrap(), 1200.);
        assert!(uniform_height(Data(&chain), 3, &[1, 3, 2], rows).is_err());
        assert!(uniform_height(Data(&chain), 2, &[1, 2, 3], rows).is_err());
        assert!(uniform_height(Data(&owner(&[0, 1, 2])), 3, &[0, 1, 2], rows).is_err());
    }

    #[test]
    fn railing_segment_links_are_independent_of_prototype_order() {
        let mut bytes = owner(&[90, 8, 3]);
        bytes.splice(16..16, [0x99; 33]);
        assert_eq!(placements(Data(&bytes), LIST, &[90, 8, 3]).unwrap(), &[8, 3]);
        let mut reversed = bytes.split_off(16);
        reversed.extend(bytes);
        assert_eq!(placements(Data(&reversed), LIST, &[8, 3, 90]).unwrap(), &[8, 3]);
        assert!(placements(Data(&reversed), LIST, &[3, 8, 90]).is_err());
        let mut repeated = reversed.clone();
        repeated.extend(reversed);
        assert!(placements(Data(&repeated), LIST, &[8, 3, 90]).is_err());
    }

    #[test]
    fn railing_segment_checks_the_directory_name_and_height() {
        let mut v = segment(131, "A", 1.2);
        v[107] = 0;
        assert!(height(Data(&v)).is_err());
        v[107] = 98;
        v[255..257].copy_from_slice(&0xd800u16.to_le_bytes());
        assert!(height(Data(&v)).is_err());
        for h in [f64::NAN, -0.5, 0.] {
            assert!(height(Data(&segment(130, "", h))).is_err());
        }
        assert!(height(Data(&segment(130, "", 1.)[..135])).is_err());
    }

    #[test]
    fn railing_segment_keeps_heights_in_reusable_editable_types() {
        let mut s = Session::new();
        let initial = s.model.types.railing.len();
        let original = type_for(&mut s, 1000.).unwrap();
        let other = type_for(&mut s, 1234.5).unwrap();
        assert_ne!(other, original);
        assert_eq!(type_for(&mut s, 1234.5).unwrap(), other);
        assert_eq!(s.model.types.railing.len(), initial + 1);
        let reply = construct(&mut s, "railing", &json!({"type":other, "path":[[0,0],[1500,0]]})).unwrap();
        let source = 0x78563412bc9af0de9123456789abcdef;
        super::super::identify(&mut s, &reply, source).unwrap();
        s.model_mut().resolve();
        super::super::sync_attributes(s.model_mut());
        let key = super::super::native_guid(source);
        let Some(openarchistudio_core::model::Element::Railing(r)) = s.model.elements.get(key) else { panic!("missing railing") };
        assert_eq!(s.model.types.railing[&r.type_name].height, 1234.5);
        assert_eq!(s.model.types.railing[&original].height, 1000.);
        s.model.check().unwrap();
        s.execute("type", &json!({"category":"railing","name":other,"height":1175.})).unwrap();
        let Some(openarchistudio_core::model::Element::Railing(r)) = s.model.elements.get(key) else { panic!("missing railing") };
        assert_eq!(s.model.types.railing[&r.type_name].height, 1175.);
        assert_eq!(s.model.types.railing[&original].height, 1000.);
        s.model.check().unwrap();
    }
}
