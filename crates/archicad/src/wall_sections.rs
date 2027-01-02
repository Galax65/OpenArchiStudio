//! Cross-section settings of profiled walls and beams. Match the per-instance outline
//! records by skin GUID. The order can differ from the attribute's skin list.
use super::{Data, Records, Result, require};
use openarchistudio_core::{
    curves::Curve,
    geom::{self, P2},
    wall_section::{Section, Skin},
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A level turn stores an angle in radians and the developed length
/// immediately after the repeated axis. The vertical rise belongs to
/// a different mode and may be nonzero even on a level member.
pub(super) fn round_beam_turn(v: Data<'_>, diameter: f64) -> Result<f64> {
    match v.short(821)? {
        0 => return Ok(0.),
        1 => {}
        _ => return Err("unsupported circular beam curvature".into()),
    }
    let [x, y, z, u, w, h] = v.point(123)?;
    let sweep = v.number(219)?;
    let turn = super::round(sweep.to_degrees());
    require(z == h && (1e-6..=180.).contains(&turn.abs()), "invalid circular beam turn")?;
    let radius = (u - x).hypot(w - y) / (2. * (sweep / 2.).sin().abs());
    require(diameter > 0. && radius > diameter / 2. && (v.mm(227)? - radius * sweep.abs()).abs() < 0.001, "invalid circular beam axis")?;
    Ok(turn)
}

fn attribute(db: &Records, index: usize) -> Option<String> {
    db.ids("section-attribute").iter().find_map(|&id| {
        let attr = db.get(id);
        let len = attr.int(59).ok()?;
        (len <= 1024 && attr.int(65 + len * 2).ok()? == index).then(|| attr.text(59).ok()).flatten()
    })
}

pub(super) fn read(db: &Records, wall: Data<'_>, materials: &HashMap<usize, String>) -> Result<Section> {
    let v = db.one(wall, "wall-section")?;
    let name = attribute(db, v.int(51)?).ok_or("missing wall section attribute")?;
    let skins = outlines(v, 527, SectionUse::Wall)?
        .into_iter()
        .map(|(index, mut skin)| {
            skin.material = materials.get(&index).cloned();
            skin
        })
        .collect();
    let section = Section { name, skins };
    section.check()?;
    Ok(section)
}

/// Native profiles span the wall's two faces and start at its base. Retain the
/// source profile's actual registration relative to its insertion point. When
/// modifiers have changed the span, their anchor is not known.
pub(super) fn placement(profile: &Section, thickness: f64, height: f64) -> (&'static str, P2) {
    let (lo, hi) = profile.bounds();
    let (line, x) = if lo.0.abs() < 0.001 {
        ("interior-finish", lo.0)
    } else if hi.0.abs() < 0.001 {
        ("exterior-finish", hi.0)
    } else {
        ("centre", (lo.0 + hi.0) / 2.)
    };
    let matches = (hi.0 - lo.0 - thickness).abs() < 0.001 && (hi.1 - lo.1 - height).abs() < 0.001;
    (line, if matches { P2(x, lo.1) } else { P2(0., 0.) })
}

pub(super) struct BeamSection {
    pub name: Option<String>,
    pub material: usize,
    pub outline: Vec<P2>,
    pub centre: P2,
    pub size: [f64; 2],
}

pub(super) fn beam(db: &Records, owner: Data<'_>, segment: super::Id) -> Result<BeamSection> {
    let link = db.get(segment).id(240)?;
    require(db.is(link, "beam-section"), "missing beam section")?;
    let instance = db.get(link);
    let data = instance.id(94)?;
    require(instance.id(127)? == segment && db.is(data, "beam-section-data"), "invalid beam section references")?;
    let v = db.get(data);
    let mut section = beam_outline(v, owner.byte(775)?)?;
    section.name = attribute(db, v.int(49)?);
    Ok(section)
}

fn beam_outline(v: Data<'_>, mirror: usize) -> Result<BeamSection> {
    let mut skins = outlines(v, 525, SectionUse::Beam)?;
    require(skins.len() == 1, "multiple beam section skins")?;
    let (material, Skin { mut outline, .. }) = skins.remove(0);
    // The source's transverse axis points right looking along the beam.
    // The native axis points left, and passes through the section's centre.
    require(mirror <= 1, "invalid beam section reflection")?;
    if mirror == 0 {
        for p in &mut outline {
            p.0 = -p.0;
        }
    }
    let [x, y, a, b] = geom::ring_box(&outline, 0.);
    let centre = P2((a + x) * 0.5, (b + y) * 0.5);
    for p in &mut outline {
        *p = *p - centre;
    }
    Ok(BeamSection { name: None, material, outline, centre, size: [a - x, b - y] })
}

/// The edge table describes the unsampled contour. In particular two
/// semicircles can be its top and bottom, with no side at all. A chord
/// subdivision must not make new exterior strips in that case.
fn exterior_flags(v: Data<'_>, last: usize, limit: usize, n: usize, arcs: &BTreeMap<usize, f64>) -> Option<Vec<bool>> {
    if arcs.is_empty() || last + 225 + 16 * n != limit {
        return None;
    }
    (0..n - 2)
        .map(|i| {
            let at = last + 230 + 16 * i;
            let flags = v.int(at).ok()?;
            if v.int(at - 4).ok()? != 1 || flags > 0x1ff || (flags & 2 != 0) != arcs.contains_key(&(i + 1)) {
                return None;
            }
            match flags & 0x1e0 {
                0x40 => Some(true),
                0x20 | 0x80 | 0x100 => Some(false),
                _ => None,
            }
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum SectionUse {
    Wall,
    Beam,
}

/// Small round wall skins made from two semicircles have six facets per
/// half in the solid. Restrict that approximation to axis-aligned diameters
/// (preserving the type bounds) and a chord error of at most one millimetre.
fn round_skin(diameter: P2, arcs: &BTreeMap<usize, f64>) -> bool {
    let Some(&first) = arcs.get(&1) else { return false };
    (first.abs() - std::f64::consts::PI).abs() < 1e-8
        && arcs.get(&2).is_some_and(|other| (first - other).abs() < 1e-8)
        && diameter.0.abs().min(diameter.1.abs()) < 1e-6
        && diameter.length() * 0.5 * (1. - 15_f64.to_radians().cos()) <= 1.
}

fn outlines(v: Data<'_>, mut pos: usize, usage: SectionUse) -> Result<Vec<(usize, Skin)>> {
    require(v.0.len() <= 16_777_216, "section size")?;
    let mut skins = Vec::new();
    let mut ids = BTreeSet::new();
    while v.int(pos + 1)? == 32 && v.byte(pos)? == 6 && v.short(pos + 7)? == 1 {
        require(ids.insert(v.id(pos + 9)?) && ids.len() <= 128, "invalid section skin")?;
        pos += 25;
    }
    require(!ids.is_empty(), "empty wall section")?;
    let mut remaining = 2048;
    for (pos, header) in v.0.windows(18).enumerate().skip(pos) {
        if header[16..] != [3, 1] || !ids.remove(&v.id(pos)?) {
            continue;
        }
        let p = pos + 91;
        let size = v.int(pos + 18)?;
        require(size >= 100 && size <= v.0.len() - pos - 22 && v.short(p - 22)? == 1, "section skin header")?;
        let n = v.int(p - 20)?;
        require((4..=2049).contains(&n), "section outline")?;
        let end = p + 16 * (n - 1);
        let arcs = v.int(end + 2)?;
        require(arcs < n && end + 20 + 16 * arcs <= pos + 22 + size, "section arc count")?;
        let last = end + 6 + 16 * arcs;
        require(v.short(last)? == 1 && v.int(last + 2)? == 2 && v.int(last + 10)? == n - 1, "multiple section contours")?;
        let mut sweeps = BTreeMap::new();
        for j in 0..arcs {
            let at = end + 6 + 16 * j;
            let a = v.int(at)?;
            let angle = v.number(at + 8)?;
            require(
                a > 0 && a + 1 < n && v.int(at + 4)? == a + 1 && angle.abs() < std::f64::consts::TAU && sweeps.insert(a, angle).is_none(),
                "invalid section arc",
            )?;
        }
        let pt = |i: usize| -> Result<P2> {
            let [x, y] = v.point(p + 16 * i)?;
            Ok(P2(x, y))
        };
        require((pt(0)? - pt(n - 2)?).length() < 0.001, "open section outline")?;
        let mut outline = Vec::new();
        let flags = exterior_flags(v, last, pos + 22 + size, n, &sweeps);
        let faceted = usage == SectionUse::Wall && n == 4 && flags.is_some() && round_skin(pt(1)? - pt(0)?, &sweeps);
        let mut exterior_edges = BTreeSet::new();
        for i in 0..n - 2 {
            let a = pt(i)?;
            let first = outline.len() + 1;
            if let Some(&angle) = sweeps.get(&(i + 1)) {
                let arc = Curve::arc(a, pt(i + 1)?, angle.to_degrees());
                if faceted {
                    outline.extend((0..6).map(|k| arc.at(k as f64 / 6.)));
                } else {
                    let samples = arc.samples();
                    outline.extend(samples.iter().take(samples.len().saturating_sub(1)).map(|&(_, p)| p));
                }
            } else {
                outline.push(a);
            }
            require(outline.len() <= remaining, "section complexity")?;
            if flags.as_ref().is_some_and(|s| s[i]) {
                exterior_edges.extend(first..=outline.len());
            }
        }
        remaining -= outline.len();
        let mut skin = Skin { outline, material: None, exterior_edges: None };
        if flags.is_some() && exterior_edges != skin.automatic_exterior() {
            skin.exterior_edges = Some(exterior_edges);
        }
        skins.push((v.int(p - 57)?, skin));
        if ids.is_empty() {
            break;
        }
    }
    require(ids.is_empty(), "missing section contours")?;
    Ok(skins)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Model, Session, construct};
    use openarchistudio_core::runs;
    use serde_json::json;

    #[test]
    fn wall_reference_offset_uses_the_unmodified_sections_insertion_point() {
        let outline = vec![P2(-130., -40.), P2(50., -40.), P2(50., 80.), P2(-100., 80.), P2(-130., 25.)];
        let section = Section { name: "Cornice".into(), skins: vec![Skin { outline, material: None, exterior_edges: None }] };
        let (location, shift) = placement(&section, 180., 120.);
        assert_eq!((location, shift), ("centre", P2(-40., -40.)));
        assert_eq!(placement(&section, 190., 120.).1, P2(0., 0.));
        let mut s = Session::new();
        construct(&mut s, "type", &json!({"category":"wall","name":"Cornice","thickness":180.,"wall_section":section})).unwrap();
        let reply = construct(
            &mut s,
            "wall",
            &json!({
                "type":"Cornice","points":[[0,0],[2300,0]],"location":location,
                "height":120.,"reference_offset":shift.0,"base_offset":300.+shift.1
            }),
        )
        .unwrap();
        let wall = s.model.wall(reply["ids"][0].as_u64().unwrap()).unwrap();
        assert_eq!(openarchistudio_core::walls::faces(&s.model, wall), (50., -130.));
        assert_eq!((s.model.own_base(wall), s.model.own_top(wall)), (260., 380.));
    }

    #[test]
    fn wall_reference_offset_keeps_a_facing_outside_a_mitred_corner() {
        use openarchistudio_core::walls::{cap_heights, joined, outline_at};
        let mut s = Session::new();
        let [first, second] = [[[0, 0], [2000, 0]], [[2000, 0], [2000, 1800]]].map(|points| {
            let wall =
                s.execute("wall", &json!({"points":points,"height":2800,"location":"interior-finish","takeoff_order":[2,1]})).unwrap();
            wall["ids"][0].as_u64().unwrap()
        });
        let corner = outline_at(&s.model, first, 600.);
        let outline = vec![P2(90., 0.), P2(130., 0.), P2(130., 200.), P2(90., 200.)];
        let section = Section { name: "Band".into(), skins: vec![Skin { outline, material: None, exterior_edges: None }] };
        let (location, origin) = placement(&section, 40., 200.);
        s.execute("type", &json!({"category":"wall","name":"Band","thickness":40.,"wall_section":section})).unwrap();
        let result = s
            .execute(
                "wall",
                &json!({"type":"Band","points":[[1000,-130],[2300,-130]],"height":200,
            "location":location,"reference_offset":origin.0,"base_offset":500,"takeoff_order":[3,1]}),
            )
            .unwrap();
        let strip = result["ids"][0].as_u64().unwrap();
        assert_eq!(joined(&s.model, first, true), (vec![second], false));
        assert_eq!(joined(&s.model, second, false), (vec![first], false));
        assert!(cap_heights(&s.model, first, None).is_empty());
        assert!(cap_heights(&s.model, second, None).is_empty());
        assert_eq!(outline_at(&s.model, first, 600.), corner);
        assert!(cap_heights(&s.model, first, Some(&s.model.wall_index())).is_empty());
        // A genuine intersection still divides both walls vertically.
        s.execute("move", &json!({"ids":[strip],"by":[0,10]})).unwrap();
        assert_eq!(cap_heights(&s.model, first, None), [500., 700.]);
        assert_eq!(cap_heights(&s.model, second, None), [500., 700.]);
        s.execute("undo", &json!({})).unwrap();
        assert!(cap_heights(&s.model, second, None).is_empty());
    }

    #[test]
    fn wall_section_short_reference_keeps_its_axis_until_extended() {
        use openarchistudio_core::walls::{plan_cut, prisms};
        let mut s = Session::new();
        s.execute(
            "type",
            &json!({"category":"wall","name":"Trim","thickness":60.,
            "wall_section":{"name":"Trim","skins":[{"outline":[[0,0],[60,0],[60,80],[0,80]]}]}}),
        )
        .unwrap();
        let mut p = json!({"points":[[0,0],[0.25,0]],"height":80,"room_bounding":false});
        assert!(s.execute("wall", &p).is_err());
        p["type"] = json!("Trim");
        p["points"][1] = json!([0, 0]);
        assert!(s.execute("wall", &p).is_err());
        p["points"][1] = json!([0.25, 0]);
        let id = s.execute("wall", &p).unwrap()["ids"][0].as_u64().unwrap();
        let key = s.model.guid(id);
        assert!(s.model.wall(id).unwrap().axis_only());
        assert!(prisms(&s.model, id, true).is_empty());
        assert!(plan_cut(&s.model, id, None, 40.).is_empty());
        let file = openarchistudio_core::ifc::export(&s.model);
        assert!(file.contains("=IFCWALL(") && file.contains("'Axis','Curve2D'"));
        assert!(!file.contains("'Body','SweptSolid'"));
        s.execute("modify", &json!({"id":id,"end":[800,0]})).unwrap();
        assert!(!prisms(&s.model, id, true).is_empty());
        assert!(!plan_cut(&s.model, id, None, 40.).is_empty());
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(s.model.guid(id), key);
        assert!(s.model.wall(id).unwrap().axis_only());
        assert!(prisms(&s.model, id, true).is_empty());
    }

    #[test]
    fn wall_section_returns_join_each_rectangle_at_the_live_opening() {
        use openarchistudio_core::walls::{outline, plan_cut, prisms};
        let mut s = Session::new();
        s.execute(
            "type",
            &json!({"category":"wall","name":"Ledge","thickness":120.,
            "wall_section":{"name":"Ledge","skins":[
                {"outline":[[0,0],[120,0],[120,180],[90,180],[30,180],[0,180]]},
                {"outline":[[30,180],[90,180],[90,900],[30,900]]}
            ]}}),
        )
        .unwrap();
        let mut add = |points: [[i32; 2]; 2], rank: u32| {
            let mut props = json!({"points":points,"height":3000,"location":"exterior-finish"});
            if rank != 0 {
                props["type"] = json!("Ledge");
                props["takeoff_order"] = json!([4, rank]);
                props["height"] = json!(900);
            }
            s.execute("wall", &props).unwrap()["ids"][0].as_u64().unwrap()
        };
        let left = add([[20, 3000], [20, -3000]], 0);
        let right = add([[1580, -3000], [1580, 3000]], 0);
        let a = add([[0, 1400], [0, 0]], 3);
        let b = add([[0, 0], [1600, 0]], 2);
        let c = add([[1600, 0], [1600, 1400]], 1);
        for (wall, id) in [(left, a), (right, c)] {
            s.execute("door", &json!({"wall":wall,"offset":3000})).unwrap();
            s.execute("modify", &json!({"id":id,"solid_cuts":[wall]})).unwrap();
        }
        let m = &s.model;
        let index = m.wall_index();
        let range = |rings: Vec<Vec<P2>>| openarchistudio_core::geom::ring_box(&rings.concat(), 0.);
        let cut = |id, z| range(plan_cut(m, id, Some(&index), z));
        assert_eq!(cut(a, 30.)[1], 0.);
        assert_eq!(cut(a, 500.)[1], -30.);
        assert_eq!(cut(b, 30.)[0], -120.);
        assert_eq!(cut(b, 500.)[0], -90.);
        assert_eq!(cut(b, 500.)[2], 1580.);
        assert_eq!(cut(c, 500.)[1], -90.);
        let section = m.types.wall["Ledge"].wall_section.as_ref().unwrap();
        let top = section.projected(m, a, None, vec![outline(m, a)]);
        assert_eq!(top.len(), 1);
        assert!((openarchistudio_core::geom::area(&top[0]).abs() - (120. * 1400. + 60. * 30.)).abs() < 1e-6);
        for (i, x) in [(0, -120.), (1, -90.)] {
            let parts = prisms(m, b, false).into_iter().filter(|p| p.section_skin == Some(i)).map(|p| p.ring).collect();
            assert_eq!(range(parts)[0], x);
        }
        let q = m.quantities(b).unwrap();
        assert!((q.volume - (120. * 180. * 1700. + 60. * 720. * 1670.)).abs() < 1e-3);
        assert!((q.areas.net - (180. * 1700. + 720. * 1670.)).abs() < 1e-3);
        assert_eq!(m.wall(b).unwrap().start, P2(0., 0.));
        s.execute("modify", &json!({"id":a,"solid_cuts":[]})).unwrap();
        assert!(range(plan_cut(&s.model, b, None, 500.))[0] > -90.);
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(range(plan_cut(&s.model, b, None, 500.))[0], -90.);

        // A separate rail meets its return on the bisector, even where
        // the rectangular board below it stops at the host wall.
        let circle = Curve::Circle { centre: P2(15., 680.), radius: 10. };
        let outline = (0..12).map(|i| circle.at(i as f64 * 30.)).collect();
        let ty = s.model_mut().types.wall.get_mut("Ledge").unwrap();
        ty.wall_section.as_mut().unwrap().skins.push(Skin { outline, material: None, exterior_edges: Some(BTreeSet::new()) });
        s.model_mut().resolve();
        let rail = |id| {
            let parts = prisms(&s.model, id, false).into_iter().filter(|p| p.section_skin == Some(2)).map(|p| p.ring).collect();
            range(parts)
        };
        let bounds = rail(b);
        assert!((bounds[0] + 115.).abs() < 1e-6 && (bounds[2] - 1715.).abs() < 1e-6);
        assert!((rail(c)[1] + 115.).abs() < 1e-6);
        let plan = range(plan_cut(&s.model, b, None, 680.));
        assert!((plan[0] - bounds[0]).abs() < 1e-6 && (plan[2] - bounds[2]).abs() < 1e-6);
    }

    fn shelf() -> Vec<u8> {
        let mut bytes = vec![0u8; 1000];
        bytes[525] = 6;
        bytes[526] = 32;
        bytes[532] = 1;
        bytes[534] = 7;
        bytes[570] = 7;
        bytes[586..588].copy_from_slice(&[3, 1]);
        bytes[588..592].copy_from_slice(&400u32.to_le_bytes());
        bytes[604] = 12;
        bytes[639] = 1;
        bytes[641] = 8;
        let corners = [[10., -20.], [410., -20.], [410., 60.], [170., 60.], [170., 180.], [10., 180.], [10., -20.]];
        for (i, x) in corners.into_iter().flatten().enumerate() {
            bytes[661 + 8 * i..669 + 8 * i].copy_from_slice(&(x / 1000f64).to_le_bytes());
        }
        bytes[779] = 1;
        bytes[781] = 2;
        bytes[789] = 7;
        bytes
    }

    #[test]
    fn section_arc_faces_keep_their_source_role_and_an_explicit_empty_selection() {
        let mut bytes = shelf();
        let base = 570;
        let p = base + 91;
        bytes.truncate(p);
        let n = 4;
        let end = p + 16 * (n - 1);
        let last = end + 6 + 2 * 16;
        let limit = last + 225 + 16 * n;
        bytes.resize(limit, 0);
        let put = |bytes: &mut [u8], at: usize, x: usize| bytes[at..at + 4].copy_from_slice(&(x as u32).to_le_bytes());
        put(&mut bytes, base + 18, limit - base - 22);
        put(&mut bytes, p - 20, n);
        for (i, x) in [-0.06, 0., 0.06, 0., -0.06, 0.].into_iter().enumerate() {
            bytes[p + 8 * i..p + 8 * i + 8].copy_from_slice(&f64::to_le_bytes(x));
        }
        put(&mut bytes, end + 2, 2);
        for (i, role) in [0x80, 0x20].into_iter().enumerate() {
            let pos = end + 6 + 16 * i;
            put(&mut bytes, pos, i + 1);
            put(&mut bytes, pos + 4, i + 2);
            bytes[pos + 8..pos + 16].copy_from_slice(&std::f64::consts::PI.to_le_bytes());
            put(&mut bytes, last + 226 + 16 * i, 1);
            put(&mut bytes, last + 230 + 16 * i, role | 2);
        }
        bytes[last] = 1;
        put(&mut bytes, last + 2, 2);
        put(&mut bytes, last + 10, n - 1);
        let read = |b: &[u8]| outlines(Data(b), 525, SectionUse::Wall).unwrap().remove(0).1;
        let mut small = bytes.clone();
        for (i, x) in [-0.02_f64, 0.02, -0.02].into_iter().enumerate() {
            small[p + 16 * i..p + 16 * i + 8].copy_from_slice(&x.to_le_bytes());
        }
        let rail = read(&small);
        assert_eq!(rail.outline.len(), 12);
        assert!((geom::area(&rail.outline).abs() - 1200.).abs() < 1e-6);
        assert_eq!(rail.exterior_edges, Some(BTreeSet::new()));
        assert!(outlines(Data(&small), 525, SectionUse::Beam).unwrap()[0].1.outline.len() > 12);
        let skin = read(&bytes);
        assert!(skin.outline.len() > 12 && !skin.automatic_exterior().is_empty());
        assert_eq!(skin.exterior_edges, Some(BTreeSet::new()));
        let mut section = Section { name: "Tubular".into(), skins: vec![skin] };
        let check = |section: &Section| {
            let saved = json!(section);
            let mut s = Session::new();
            s.execute("type", &json!({"category":"wall","name":"Panel","thickness":120.,"wall_section":saved})).unwrap();
            let id =
                s.execute("wall", &json!({"type":"Panel","height":120,"points":[[0,0],[1500,0]]})).unwrap()["ids"][0].as_u64().unwrap();
            let (reopened, omitted) = Model::read(&s.model.to_json().unwrap()).unwrap();
            assert!(omitted.is_empty());
            let saved_skin = &reopened.types.wall.get("Panel").unwrap().wall_section.as_ref().unwrap().skins[0];
            assert_eq!(saved_skin.exterior_edges, section.skins[0].exterior_edges);
            assert_eq!(saved_skin.outline.len(), section.skins[0].outline.len());
            reopened.quantities(id).unwrap()
        };
        let explicit = check(&section);
        assert_eq!(explicit.areas.net, 0.);
        assert!(explicit.volume > 0.);
        section.skins[0].exterior_edges = None;
        assert!(json!(section)["skins"][0].get("exterior_edges").is_none());
        let auto = check(&section);
        assert!(auto.areas.net > 0.);
        assert_eq!(explicit.volume, auto.volume);
        put(&mut bytes, last + 230, 0x42);
        let selected = read(&bytes);
        assert_eq!(selected.exterior_edges, Some((1..=selected.outline.len() / 2).collect()));
        put(&mut bytes, last + 230, 0x62);
        assert_eq!(read(&bytes).exterior_edges, None);
        // Clockwise numbering still refers to the original first side.
        section.skins[0].outline = vec![P2(0., 0.), P2(0., 60.), P2(120., 120.), P2(120., 0.)];
        section.skins[0].exterior_edges = Some(BTreeSet::from([1]));
        assert!((check(&section).areas.net - 60. * 1500.).abs() < 0.01);
        section.skins[0].exterior_edges = Some(BTreeSet::from([0]));
        assert!(section.check().is_err());
    }

    #[test]
    fn beam_section_reads_the_skin_material_origin_and_reflection() {
        let mut bytes = shelf();
        let a = beam_outline(Data(&bytes), 0).unwrap();
        let b = beam_outline(Data(&bytes), 1).unwrap();
        assert_eq!((a.material, a.size), (12, [400., 200.]));
        assert_eq!(a.centre, P2(-210., 80.));
        assert_eq!(b.centre, P2(210., 80.));
        assert_eq!(a.outline[3], P2(40., -20.));
        assert_eq!(b.outline[3], P2(-40., -20.));
        bytes[789] = 6;
        assert!(beam_outline(Data(&bytes), 0).is_err());
    }

    #[test]
    fn beam_in_plan_reads_a_level_turn_and_preserves_a_round_sweep_on_edit() {
        let mut bytes = vec![0u8; 840];
        let angle = 120_f64.to_radians();
        let chord = 1.2 * (angle / 2.).sin();
        for (i, value) in [(147, chord), (219, angle), (227, 0.6 * angle), (823, 0.3)] {
            bytes[i..i + 8].copy_from_slice(&value.to_le_bytes());
        }
        assert_eq!(round_beam_turn(Data(&bytes), 80.).unwrap(), 0.);
        bytes[821] = 1;
        let turn = round_beam_turn(Data(&bytes), 80.).unwrap();
        assert_eq!(turn, 120.);
        assert!(round_beam_turn(Data(&bytes), 1300.).is_err());
        bytes[163..171].copy_from_slice(&0.5_f64.to_le_bytes());
        assert!(round_beam_turn(Data(&bytes), 80.).is_err());
        bytes[163..171].fill(0);
        bytes[227..235].copy_from_slice(&chord.to_le_bytes());
        assert!(round_beam_turn(Data(&bytes), 80.).is_err());

        let mut s = Session::new();
        let name = "Canopy return";
        construct(&mut s, "type", &json!({"category":"beam","name":name,"round":true,"width":80.,"depth":80.})).unwrap();
        let reply = construct(
            &mut s,
            "beam",
            &json!({
                "type":name, "points":[[0.,0.],[chord*1000.,0.]], "offset":1800., "justify":"centre", "plan_arc":turn
            }),
        )
        .unwrap();
        let source = 0x71e5ee5001ef4e739257262b519ddd34;
        crate::identify(&mut s, &reply, source).unwrap();
        s.model_mut().resolve();
        crate::sync_attributes(s.model_mut());
        s.model.check().unwrap();
        let (m, left_out) = Model::read(&s.model.to_json().unwrap()).unwrap();
        assert!(left_out.is_empty());
        let id = m.elements.id(crate::native_guid(source)).unwrap();
        let e = m.elements.get(id).unwrap();
        let g = m.run_geom(e).unwrap();
        assert!(g.round && g.in_plan);
        assert!((g.length() - angle * 600.).abs() < 1e-5);
        assert_eq!(g.z_span(), (1760., 1840.));
        assert!((m.anchor(id).unwrap().1 + 300.).abs() < 1e-5);
        let outline = runs::outline(&m, id);
        assert!((geom::ring_box(&outline, 0.)[1] + 340.).abs() < 1e-5);
        let solids = openarchistudio_core::view3d::solids_in(&m, &[(id, e)], None);
        assert!(solids.iter().flat_map(|s| s.triangles()).flatten().any(|p| (p[1] + 340.).abs() < 1e-5));
        let file = openarchistudio_core::ifc::export(&m);
        assert_eq!(file.matches("=IFCBEAM(").count(), 1);
        assert!(file.contains("IFCREVOLVEDAREASOLID("));
        assert!(s.execute("modify", &json!({"id":id, "rise":60.})).is_err());
        assert!(s.execute("modify", &json!({"id":id, "plan_arc":230.})).is_err());
        s.execute("modify", &json!({"id":id, "plan_arc":-turn})).unwrap();
        assert!((s.model.anchor(id).unwrap().1 - 300.).abs() < 1e-5);
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(s.model.run_of(id).unwrap().plan_arc, turn);
        s.execute("mirror", &json!({"ids":[id], "axis":[[0,0],[1000,0]]})).unwrap();
        assert_eq!(s.model.run_of(id).unwrap().plan_arc, -turn);
        assert_eq!(s.model.guid(id), crate::native_guid(source));
    }

    #[test]
    fn beam_section_keeps_the_plan_cut_and_editable_type_after_reload() {
        let beam = beam_outline(Data(&shelf()), 0).unwrap();
        let mut s = Session::new();
        let name = "Shelf beam";
        construct(&mut s, "type", &json!({"category":"beam","name":name,"shape":"outline","outline":beam.outline})).unwrap();
        let reply = construct(
            &mut s,
            "beam",
            &json!({"type":name,"points":[[0.,beam.centre.0],[3200.,beam.centre.0]],"offset":1000.+beam.centre.1,"justify":"centre"}),
        )
        .unwrap();
        let source = 0x5d1f6c00829f42649411234143d18587;
        crate::identify(&mut s, &reply, source).unwrap();
        s.model_mut().resolve();
        crate::sync_attributes(s.model_mut());
        s.model.check().unwrap();
        let (m, left_out) = Model::read(&s.model.to_json().unwrap()).unwrap();
        assert!(left_out.is_empty());
        let id = m.elements.id(crate::native_guid(source)).unwrap();
        let e = m.elements.get(id).unwrap();
        let t = m.run_type(e).unwrap();
        assert_eq!((t.width, t.depth), (400., 200.));
        assert_eq!(geom::ring_box(&runs::outline(&m, id), 0.), [0., -410., 3200., -10.]);
        let p = t.profile.as_ref().unwrap();
        assert_eq!(p.area(t.width, t.depth), 51_200.);
        let pieces = p.pieces(t.width, t.depth);
        let section_area: f64 = pieces.iter().map(|piece| geom::area(&piece.ring())).sum();
        assert_eq!(section_area, 51_200.);
        let cut = m.run_geom(e).unwrap().swept(&pieces, [None, None]);
        assert!(cut.iter().any(|piece| matches!(piece, runs::Swept::Mesh(tris,_) if tris.iter().flatten().any(|q|*q == [0.,-170.,1060.]))));
        let change = |outline| json!({"category":"beam","name":name,"outline":outline});
        assert!(s.execute("type", &change(json!([[0, 0], [100, 100], [100, 0], [0, 100]]))).is_err());
        s.execute("type", &json!({"category":"beam","name":name,"width":800.})).unwrap();
        let resized = &s.model.types.runs["beam"][name];
        assert_eq!(resized.width, 800.);
        assert_eq!(resized.profile.as_ref().unwrap().area(800., 200.), 102_400.);
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(&s.model.types.runs["beam"][name], t);
        s.execute("redo", &json!({})).unwrap();
        assert_eq!(s.model.types.runs["beam"][name].width, 800.);
        s.execute("type", &change(json!([[0, 0], [800, 0], [0, 200]]))).unwrap();
        let changed = s.model.types.runs["beam"][name].profile.as_ref().unwrap();
        assert_eq!(changed.area(800., 200.), 80_000.);
        assert_ne!(changed.geometry_key(), p.geometry_key());
    }
}
