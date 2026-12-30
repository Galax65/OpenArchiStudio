//! Placed stair components. Prototypes have real
//! dimensions too: only use placed components which agree with the flight.
use super::{Data, Id, Params, Project, Records, Result, Session, construct, json, require};
use openarchistudio_core::model::{Construction, StairType};

pub(super) mod sketch;

const TREADS: Id = 0x4f505257f29fb34bbbd8e819208d5716;
const RISERS: Id = 0x69132d601918044db1f2e80a6719fe3a;
const LEFT: Id = 0xb97fb8de268bd241b2edc11111781d1d;
const RIGHT: Id = 0xc6a1a6a50eddfa4f9ac92822c246b387;

pub(super) struct Flight {
    pub count: usize,
    pub width: f64,
    pub going: f64,
    pub each: f64,
    pub start: [f64; 3],
    pub axis: [f64; 2],
}

fn relation(v: Data<'_>, tag: Id, ids: &[Id]) -> Result<()> {
    let first = ids.first().ok_or("missing stair component")?;
    let i = v.0.windows(16).position(|w| w == first.to_be_bytes()).ok_or("unknown stair component")?;
    if ids.len() == 1 {
        return require(i >= 17 && v.byte(i - 17)? == 0x11 && v.id(i - 16)? == tag, "unconfirmed stair side");
    }
    require(i >= 21 && v.byte(i - 21)? == 1 && v.id(i - 20)? == tag && v.int(i - 4)? == ids.len(), "unconfirmed stair list")?;
    for (j, &id) in ids.iter().enumerate() {
        require(v.id(i + 16 * j)? == id, "inconsistent stair order")?;
    }
    Ok(())
}

// The version directory is already normalised by rof::element_fields.
fn fields(v: Data<'_>, member: bool) -> Result<usize> {
    let (at, words, name) = if member { (55, 8, 118) } else { (53, 7, 114) };
    require(
        matches!(v.short(at)?, 130 | 131) && v.short(at + 2)? == 3 && v.id(at + 6)? == v.id(0)? && v.short(at + 22)? == words,
        "stair component version",
    )?;
    v.text(name)?;
    Ok(name + 4 + 2 * v.int(name)?)
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Section {
    width: f64,
    depth: f64,
}

fn stringer(v: Data<'_>, side: f64, value: impl Fn(&str) -> Option<f64>) -> Result<Section> {
    let at = fields(v, true)?;
    // Nonzero placement number, side support record, matching section
    // and fixed reveal above the nosing line used by the native solver.
    require(
        v.int(at + 5)? > 0
            && v.int(at + 9)? == 1
            && v.byte(at + 13)? == 1
            && v.byte(at + 14)? == 2
            && v.int(at + 15)? == 20
            && v.int(at + 19)? == 2
            && v.mm(at + 47)? == 50.,
        "unsupported stair member",
    )?;
    let (width, depth) = (v.mm(at + 39)?, v.mm(at + 23)?);
    require(
        value("ac_beamplacement") == Some(side)
            && width > 0.
            && depth > 0.
            && value("ac_stairstructurethickness") == Some(depth)
            && ["ac_stairstructurewidth", "wbeamtop", "wbeambottom"].iter().all(|key| value(key) == Some(width)),
        "unconfirmed stair stringer dimensions",
    )?;
    Ok(Section { width, depth })
}

// Slabs have their own version table. Unlike tread and riser records,
// they have not been shortened by element_fields.
fn slab_fields(v: Data<'_>) -> Result<usize> {
    require(v.short(55)? == 3 && v.id(59)? == v.id(0)? && v.short(75)? == 9, "stair slab version")?;
    let text = match v.short(53)? {
        130 => 118,
        131 if v.int(111)? == 98 => 118 + 9 * 4 + 98,
        _ => return Err("unsupported stair slab version".into()),
    };
    v.text(text)?;
    Ok(text + 4 + 2 * v.int(text)?)
}

// A straight span with the same vertical cut settings at both ends.
// Do not guess which setback to use for unequal return profiles.
fn free_slab(v: Data<'_>, at: usize) -> Result<(f64, f64)> {
    require(
        v.int(at + 5)? > 0 && v.int(at + 9)? == 0 && v.short(at + 13)? == 513 && v.int(at + 15)? == 20 && v.int(at + 19)? == 2,
        "stair slab",
    )?;
    let waist = v.mm(at + 23)?;
    let setback = v.mm(at + 146)?;
    require(waist > 0. && setback > 0., "empty flight slab")?;
    for end in [at + 123, at + 171] {
        require(
            v.int(end)? == 1
                && v.short(end + 4)? == 2
                && v.byte(end + 6)? == 0
                && v.mm(end + 15)? == 0.
                && v.mm(end + 23)? == setback
                && v.mm(end + 31)? == setback
                && v.short(end + 39)? == 3
                && v.byte(end + 41)? == 0
                && v.int(end + 42)? == 1,
            "unsupported flight end",
        )?;
    }
    Ok((waist, setback))
}

fn flight_slab(db: &Records, owner: Id, edges: [Id; 2]) -> Result<(f64, f64)> {
    let stair = db.get(owner);
    let mut placed = None;
    for id in db.many(stair, "stair-slab") {
        let v = db.get(id);
        let at = slab_fields(v)?;
        if v.int(at + 5)? == 0 {
            continue;
        }
        require(
            placed.is_none()
                && db.link(v, "stair")? == owner
                && db.many(v, "tread") == edges
                && edges.iter().all(|&end| db.link(db.get(end), "stair-slab") == Ok(id)),
            "ambiguous flight slab",
        )?;
        relation(stair, 0xb44a14ad199cb342825706cf2a9e886f, &[id])?;
        placed = Some(free_slab(v, at)?);
    }
    placed.ok_or_else(|| "no placed flight slab".into())
}

impl Flight {
    fn placement(&self, symbol: Data<'_>, k: usize, below: f64) -> Result<()> {
        let [x, y] = symbol.point(129)?;
        let z = symbol.mm(153)?;
        let angle = symbol.number(145)?;
        let [ux, uy] = self.axis;
        let run = self.going * k as f64;
        require(
            (x - self.start[0] - ux * run).hypot(y - self.start[1] - uy * run) < 0.01
                && (z + below - self.start[2] - self.each * (k + 1) as f64).abs() < 0.01
                && (angle.cos() - uy).hypot(angle.sin() + ux) < 1e-6,
            "stair component not on the straight flight",
        )
    }

    fn read(&self, db: &Records, owner: Id) -> Result<StairType> {
        let v = db.get(owner);
        require((2..=256).contains(&self.count) && db.many(v, "stair-plate").is_empty(), "unsupported flight structure")?;
        let steps = db.many(v, "tread");
        let faces = db.many(v, "riser");
        let members = db.many(v, "stair-member");
        let ([_, _, steps @ ..], [_, _, faces @ ..], [_, _, _, _, left, right]) = (steps.as_slice(), faces.as_slice(), members.as_slice())
        else {
            return Err("unsupported stair prototypes".into());
        };
        require(steps.len() == self.count && faces.len() == self.count, "missing final tread or extra components")?;
        relation(v, TREADS, steps)?;
        relation(v, RISERS, faces)?;
        let symbol = |id, kind: &str| -> Result<Data<'_>> {
            let part = db.get(id);
            let placed = db.one(part, "object")?;
            require(db.link(part, "stair")? == owner && db.link(placed, kind)? == id, "ambiguous stair component owner")?;
            Ok(placed)
        };
        let edges = [steps[0], steps[self.count - 1]];
        let side = |tag, id, code| {
            relation(v, tag, &[id])?;
            let span = db.get(id);
            require(
                db.many(span, "tread") == edges && edges.iter().all(|&end| db.many(db.get(end), "stair-member").contains(&id)),
                "stringer does not span the flight",
            )?;
            let placed = symbol(id, "stair-member")?;
            self.placement(placed, 0, 0.)?;
            let params = Params::load(db, db.link(placed, "part")?, "part")?;
            stringer(span, code, |key| params.has(key).then(|| params.get(key)))
        };
        let section = side(LEFT, *left, 0.)?;
        require(side(RIGHT, *right, 1.)? == section && 2. * section.width < self.width, "unequal or overlapping stringers")?;
        let mut sizes = None;
        for (k, (&step, &face)) in steps.iter().zip(faces).enumerate() {
            let (a, b) = (db.get(step), db.get(face));
            let (at, bt) = (fields(a, false)?, fields(b, false)?);
            let (thickness, riser) = (a.mm(at + 13)?, b.mm(bt + 17)?);
            require(
                db.many(a, "riser").contains(&face)
                    && db.many(b, "tread").contains(&step)
                    && thickness > 0.
                    && thickness < self.each
                    && riser > 0.
                    && riser < self.going
                    && a.mm(at + 21)? >= 0.
                    && b.mm(bt + 25)? >= 0.,
                "unsupported tread or riser",
            )?;
            self.placement(symbol(step, "tread")?, k, 0.)?;
            self.placement(symbol(face, "riser")?, k, thickness)?;
            let current = (thickness, riser, a.mm(at + 29)?, a.mm(at + 21)?, b.mm(bt + 25)?);
            require(sizes.is_none_or(|old| old == current), "varying stair steps")?;
            sizes = Some(current);
        }
        let (tread_thickness, riser_thickness, nosing, tread_gap, riser_gap) = sizes.ok_or("empty flight")?;
        require(nosing >= 0. && nosing + riser_thickness < self.going, "overlapping stair nosing")?;
        // Both side records can remain attached to a monolithic flight.
        // Its own span and both terminal treads must identify the same slab.
        if let Ok((waist, waist_start)) = flight_slab(db, owner, edges)
            && waist_start >= nosing + riser_thickness
            && waist_start < self.going
            && nosing + riser_thickness + riser_gap < self.going
            && tread_thickness + tread_gap < self.each
        {
            return Ok(StairType {
                construction: Some(Construction::Monolithic),
                end_tread: true,
                free_waist: true,
                waist,
                waist_start,
                tread_cover: tread_thickness,
                riser_cover: riser_thickness,
                cover_nosing: nosing,
                tread_gap,
                riser_gap,
                ..StairType::default()
            });
        }
        require(tread_gap == riser_thickness && riser_gap == riser_thickness, "unsupported stringer finish")?;
        Ok(StairType {
            construction: Some(Construction::Stringers),
            end_tread: true,
            stringer_width: section.width,
            stringer_depth: section.depth,
            tread_thickness,
            riser_thickness,
            nosing,
            ..StairType::default()
        })
    }
}

fn insert(s: &mut Session, t: &StairType) -> Result<String> {
    let stem = if t.monolithic() {
        format!("Monolithic stair {} mm", t.waist)
    } else {
        format!("Side stringers {} x {} mm", t.stringer_width, t.stringer_depth)
    };
    let mut name = stem.clone();
    let mut i = 1;
    while let Some(old) = s.model.types.stair.get(&name) {
        if old == t {
            return Ok(name);
        }
        i += 1;
        name = format!("{stem} ({i})");
    }
    construct(
        s,
        "type",
        &json!({
            "category":"stair","name":name,"construction":t.construction,"end_tread":t.end_tread,
            "waist":t.waist,"tread_cover":t.tread_cover,"riser_cover":t.riser_cover,"cover_nosing":t.cover_nosing,
            "free_waist":t.free_waist,"waist_start":t.waist_start,"tread_gap":t.tread_gap,"riser_gap":t.riser_gap,
            "stringer_width":t.stringer_width,"stringer_depth":t.stringer_depth,
            "tread_thickness":t.tread_thickness,"riser_thickness":t.riser_thickness,"nosing":t.nosing
        }),
    )?;
    Ok(name)
}

pub(super) fn type_for(project: &mut Project<'_>, owner: Id, flight: Flight) -> Result<Option<String>> {
    let Ok(t) = flight.read(project.db, owner) else { return Ok(None) };
    if project.session.model.check_stair_type("straight flight", &t).is_err() {
        return Ok(None);
    }
    insert(&mut project.session, &t).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openarchistudio_core::{
        geom::P2,
        model::{Element, Model},
        stairs,
    };

    #[test]
    fn straight_stair_components_distinguish_placed_stringers_and_variable_labels() {
        let value = |key: &str| match key {
            "ac_beamplacement" => Some(0.),
            "ac_stairstructurethickness" => Some(230.),
            "ac_stairstructurewidth" | "wbeamtop" | "wbeambottom" => Some(74.),
            _ => None,
        };
        for (revision, label) in [(130u16, "Support"), (131, "Левая сторона")] {
            let mut data = vec![0; 118];
            data[55..57].copy_from_slice(&revision.to_le_bytes());
            data[57] = 3;
            data[77] = 8;
            data.extend((label.encode_utf16().count() as u32).to_le_bytes());
            data.extend(label.encode_utf16().flat_map(u16::to_le_bytes));
            let at = data.len();
            data.resize(at + 55, 0);
            for (i, n) in [(5, 28), (9, 1), (13, 1), (14, 2), (15, 20), (19, 2)] {
                data[at + i] = n;
            }
            for (i, n) in [(23, 0.230_f64), (39, 0.074), (47, 0.050)] {
                data[at + i..at + i + 8].copy_from_slice(&n.to_le_bytes());
            }
            assert_eq!(stringer(Data(&data), 0., value).unwrap(), Section { width: 74., depth: 230. });
            assert!(stringer(Data(&data), 1., value).is_err());
            assert!(stringer(Data(&data), 0., |k| if k == "wbeamtop" { Some(25.) } else { value(k) }).is_err());
            data[at + 5] = 0;
            assert!(stringer(Data(&data), 0., value).is_err());
        }
    }

    #[test]
    fn straight_stair_components_verify_order_rotation_and_surface_height() {
        let ids = [45_u128, 77, 99];
        let mut v = vec![1];
        v.extend(TREADS.to_be_bytes());
        v.extend(3u32.to_le_bytes());
        v.extend(ids.iter().flat_map(|x| x.to_be_bytes()));
        relation(Data(&v), TREADS, &ids).unwrap();
        assert!(relation(Data(&v), RISERS, &ids).is_err());
        assert!(relation(Data(&v), TREADS, &[45, 99, 77]).is_err());
        assert!(relation(Data(&v), TREADS, &ids[..2]).is_err());
        let flight = Flight { count: 3, width: 1200., going: 290., each: 165., start: [1000., 2000., 900.], axis: [-1., 0.] };
        let mut placement = vec![0; 129];
        placement.extend([0.420, 2., std::f64::consts::FRAC_PI_2, 1.365].into_iter().flat_map(f64::to_le_bytes));
        flight.placement(Data(&placement), 2, 30.).unwrap();
        assert!(flight.placement(Data(&placement), 1, 30.).is_err());
        assert!(flight.placement(Data(&placement), 2, 0.).is_err());
        placement[145..153].fill(0);
        assert!(flight.placement(Data(&placement), 2, 30.).is_err());
    }

    #[test]
    fn straight_stair_components_verify_placement_directory_and_both_end_cuts() {
        for revision in [130u16, 131] {
            let mut data = vec![0; 118];
            data[53..55].copy_from_slice(&revision.to_le_bytes());
            data[55] = 3;
            data[75] = 9;
            if revision == 131 {
                data[111] = 98;
                data.resize(252, 0);
            }
            let label = "Span Ω";
            data.extend((label.encode_utf16().count() as u32).to_le_bytes());
            data.extend(label.encode_utf16().flat_map(u16::to_le_bytes));
            let at = data.len();
            data.resize(at + 222, 0);
            data[at + 5] = 3;
            data[at + 13] = 1;
            data[at + 14] = 2;
            data[at + 15] = 20;
            data[at + 19] = 2;
            data[at + 23..at + 31].copy_from_slice(&0.16f64.to_le_bytes());
            for end in [at + 123, at + 171] {
                for (i, n) in [(0, 1), (4, 2), (39, 3), (42, 1)] {
                    data[end + i] = n;
                }
                for i in [23, 31] {
                    data[end + i..end + i + 8].copy_from_slice(&0.048f64.to_le_bytes());
                }
            }
            assert_eq!(slab_fields(Data(&data)).unwrap(), at);
            assert_eq!(free_slab(Data(&data), at).unwrap(), (160., 48.));
            data[at + 5] = 0;
            assert!(free_slab(Data(&data), at).is_err());
            data[at + 5] = 3;
            data[at + 202..at + 210].copy_from_slice(&0.061f64.to_le_bytes());
            assert!(free_slab(Data(&data), at).is_err());
            assert!(slab_fields(Data(&data[..115])).is_err());
        }
    }

    #[test]
    fn straight_stair_components_keep_the_waist_and_its_facing_after_reload_and_undo() {
        let t = StairType {
            construction: Some(Construction::Monolithic),
            waist: 160.,
            waist_start: 48.,
            free_waist: true,
            end_tread: true,
            tread_cover: 28.,
            riser_cover: 14.,
            cover_nosing: 12.,
            tread_gap: 7.,
            riser_gap: 9.,
            ..StairType::default()
        };
        let mut s = Session::new();
        let name = insert(&mut s, &t).unwrap();
        assert_eq!(insert(&mut s, &t).unwrap(), name);
        let reply = construct(
            &mut s,
            "stair",
            &json!({"type":name,"start":[0.,0.],"angle":0.,"height":900.,"width":1100.,"riser":180.,"tread":240.,"railings":false}),
        )
        .unwrap();
        let source = 0x9f505087e4104dddb9e4f76236661dee;
        crate::identify(&mut s, &reply, source).unwrap();
        s.model_mut().resolve();
        crate::sync_attributes(s.model_mut());
        s.model.check().unwrap();
        let (m, left) = Model::read(&s.model.to_json().unwrap()).unwrap();
        assert!(left.is_empty());
        assert_eq!(m.types.stair[&name], t);
        let id = crate::native_guid(source);
        let profile = |m: &Model| {
            let Some(Element::Stair(st)) = m.elements.get(id) else { panic!("missing flight") };
            let parts = stairs::parts(m, st).unwrap();
            let base = m.stair_span(st).0;
            let (ring, lo, hi) = &parts[0];
            (parts.len(), ring[0].0, ring[1].0, lo.at(ring[0]) - base, hi.z - base)
        };
        assert_eq!(profile(&m), (5, 48., 275., -225.25, 145.));
        let Some(Element::Stair(st)) = m.elements.get(id) else { panic!("missing flight") };
        let covers = stairs::covers(&m, st);
        assert_eq!(covers.len(), 10);
        assert_eq!((covers[0].0[0].0, covers[0].0[1].0), (0., 266.));
        assert_eq!((covers[1].0[0].0, covers[1].0[1].0), (12., 26.));
        assert_eq!((covers[8].0[0].0, covers[8].0[1].0), (960., 1200.));
        // Independent section integral: five steps over a single inclined
        // underside and five separate pairs of facing boards.
        let volume: f64 = stairs::parts(&m, st)
            .unwrap()
            .into_iter()
            .chain(covers)
            .map(|(ring, lo, hi)| {
                let mid = (ring[0] + ring[2]) * 0.5;
                (ring[1] - ring[0]).cross(ring[3] - ring[0]) * (hi.at(mid) - lo.at(mid))
            })
            .sum();
        assert!((volume - 421_097_600.).abs() < 1e-5);
        s.execute("type", &json!({"category":"stair","name":name,"waist":180.,"waist_start":60.})).unwrap();
        assert_eq!(profile(&s.model), (5, 60., 275., -241.25, 145.));
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(profile(&s.model), profile(&m));
        s.execute("redo", &json!({})).unwrap();
        assert_eq!(profile(&s.model).1, 60.);
    }

    #[test]
    fn straight_stair_components_keep_the_last_tread_and_editable_supports_after_reload() {
        let t = StairType {
            construction: Some(Construction::Stringers),
            end_tread: true,
            stringer_width: 74.,
            stringer_depth: 230.,
            tread_thickness: 30.,
            riser_thickness: 14.,
            nosing: 18.,
            ..StairType::default()
        };
        let mut s = Session::new();
        let name = insert(&mut s, &t).unwrap();
        assert_eq!(insert(&mut s, &t).unwrap(), name);
        let reply = construct(
            &mut s,
            "stair",
            &json!({
                "type":name,"start":[0.,0.],"angle":0.,"height":1200.,"width":1200.,"riser":150.,"tread":300.,"railings":false
            }),
        )
        .unwrap();
        let source = 0x3754048d9f294c7097cf4501ae031f89;
        crate::identify(&mut s, &reply, source).unwrap();
        s.model_mut().resolve();
        crate::sync_attributes(s.model_mut());
        s.model.check().unwrap();
        let (m, left_out) = Model::read(&s.model.to_json().unwrap()).unwrap();
        assert!(left_out.is_empty());
        assert_eq!(m.types.stair[&name], t);
        let Some(Element::Stair(st)) = m.elements.get(crate::native_guid(source)) else { panic!("missing flight") };
        let layout = stairs::stair(&m, st);
        assert_eq!(layout.walk.last(), Some(&(P2(2400., 0.), m.stair_span(st).1)));
        assert_eq!(layout.pads.iter().filter(|p| p.tread).count(), 1);
        let parts = stairs::parts(&m, st).unwrap();
        let uprights = parts.iter().filter(|(_, bottom, top)| (top.z - bottom.z - 120.).abs() < 1e-6);
        assert_eq!(uprights.count(), 8);
        let beams = parts.iter().filter(|(_, bottom, top)| top.g == bottom.g && top.g.0 > 0. && (top.z - bottom.z - 230.).abs() < 1e-6);
        assert_eq!(beams.count(), 2);
        s.execute("type", &json!({"category":"stair","name":name,"stringer_width":90.})).unwrap();
        assert_eq!(s.model.types.stair[&name].stringer_width, 90.);
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(s.model.types.stair[&name], t);
        s.execute("redo", &json!({})).unwrap();
        assert_eq!(s.model.types.stair[&name].stringer_width, 90.);
    }
}
