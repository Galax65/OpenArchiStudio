//! A stair ending on a riser. Its two sides are polylines. Each placed
//! riser's axis cuts those sides, also on the winders. The corners between
//! consecutive cuts belong to that tread, including a turning landing.
use super::super::{identify, native_guid};
use super::{Construction, Data, Id, Project, RISERS, Records, Result, StairType, TREADS, construct, fields, json, require};
use openarchistudio_core::geom::{self, P2};
use openarchistudio_core::model::SketchStep;

const TOL: f64 = 0.02; // mm

struct Plan {
    left: Vec<P2>,
    right: Vec<P2>,
    width: f64,
    height: f64,
    going: f64,
    offset: f64,
    linked: bool,
}

impl Plan {
    fn read(v: Data<'_>, count: usize) -> Result<Self> {
        require(matches!(v.short(51)?, 130 | 131) && v.short(53)? == 3 && v.id(57)? == v.id(0)? && v.short(73)? == 6, "stair version")?;
        v.text(110)?;
        let start = 115 + v.int(110)? * 2;
        // The baseline and walking line are followed by both side paths,
        // then the same sides subdivided at changes of flight. Each has
        // a versioned point table. The walking line can contain arcs.
        let fields: Vec<_> =
            v.0.get(start..)
                .unwrap_or_default()
                .windows(4)
                .take(256 * 1024)
                .enumerate()
                .filter(|(_, s)| *s == [3, 0, 61, 0])
                .map(|(i, _)| start + i)
                .take(10)
                .collect();
        require(fields.len() == 10 && fields[0] == start, "stair path directory")?;
        let at = fields[9].checked_sub(438).filter(|&x| x > fields[8] + 185).ok_or("short stair settings")?;
        let width = v.mm(at - 29)?;
        let height = v.mm(at - 21)?;
        let going = v.mm(at + 12)?;
        let [x, y, offset] = v.point(at + 33)?;
        let u = P2(v.number(at + 57)?, v.number(at + 65)?);
        let w = P2(v.number(at + 81)?, v.number(at + 89)?);
        require(
            v.short(at - 183)? == 3
                && v.int(at)? == count
                && width > 0.
                && height > 0.
                && going > 0.
                && (v.mm(at + 4)? * count as f64 - height).abs() < TOL
                && (u.length() - 1.).abs() < 1e-6
                && (w.length() - 1.).abs() < 1e-6
                && (u.cross(w) - 1.).abs() < 1e-6,
            "inconsistent stair dimensions or placement",
        )?;
        let side = |i: usize| -> Result<Vec<P2>> {
            let p = fields[i];
            let n = v.int(p + 36)?;
            require((2..=256).contains(&n), "stair side point count")?;
            let tail = p + 64 + 16 * n;
            require(
                v.int(p + 40)? == 0
                    && tail + 12 <= fields[i + 1]
                    && v.short(tail)? == 1
                    && v.int(tail + 2)? == n + 1
                    && v.short(tail + 6)? == 769
                    && v.int(tail + 8)? == 31,
                "unsupported stair side path",
            )?;
            (0..n)
                .map(|j| {
                    let [a, b] = v.point(p + 64 + 16 * j)?;
                    Ok(P2(x, y) + u * a + w * b)
                })
                .collect()
        };
        Ok(Self { left: side(5)?, right: side(6)?, width, height, going, offset, linked: v.int(at - 12)? == 1 })
    }
}

// Each list has a tag and a count. Prototype links precede it and the
// final riser can also occur separately. List order follows creation,
// whereas each component has its own one-based index in the stair.
struct Placed {
    id: Id,
    number: usize,
    at: P2,
    angle: f64,
    z: f64,
    thickness: f64,
}

fn components(db: &Records, owner: Id, tag: Id) -> Result<Vec<Placed>> {
    let v = db.get(owner);
    let i = v.0.windows(16).position(|s| s == tag.to_be_bytes()).ok_or("missing stair component list")?;
    let count = v.int(i + 16)?;
    require(i > 0 && v.byte(i - 1)? == 1 && (1..=256).contains(&count), "stair component list")?;
    let kind = if tag == TREADS { "tread" } else { "riser" };
    let mut list = Vec::with_capacity(count);
    for j in 0..count {
        let id = v.id(i + 20 + 16 * j)?;
        require(db.is(id, kind), "missing stair component")?;
        let part = db.get(id);
        let symbol = db.one(part, "object")?;
        require(db.link(part, "stair")? == owner && db.link(symbol, kind)? == id, "ambiguous stair component owner")?;
        let field = fields(part, false)?;
        let [x, y] = symbol.point(129)?;
        list.push(Placed {
            id,
            number: part.int(field + 1)?,
            at: P2(x, y),
            angle: symbol.number(145)?,
            z: symbol.mm(153)?,
            thickness: part.mm(field + if tag == TREADS { 13 } else { 17 })?,
        });
    }
    list.sort_by_key(|s| s.number);
    require(list.iter().enumerate().all(|(i, c)| c.number == i + 1), "stair component numbering")?;
    Ok(list)
}

#[derive(Clone, Copy)]
struct Hit {
    point: P2,
    along: f64,
}

// Each actual flight slab names its first and last treads. A landing
// slab spans a single tread and can have a different thickness.
fn monolithic(db: &Records, owner: Id, rises: &[Placed], treads: &[Placed]) -> Result<StairType> {
    let mut runs = Vec::new();
    let mut slabs = Vec::new();
    let mut covered = vec![false; treads.len()];
    let mut waist = None;
    for id in db.many(db.get(owner), "stair-slab") {
        let v = db.get(id);
        require(v.short(53)? == 130 && v.short(55)? == 3 && v.id(59)? == v.id(0)? && v.short(75)? == 9, "stair slab version")?;
        v.text(118)?;
        let at = 122 + 2 * v.int(118)?;
        if v.int(at + 5)? == 0 {
            continue; // prototype
        }
        require(db.link(v, "stair")? == owner && v.short(at + 13)? == 513 && v.int(at + 15)? == 20 && v.int(at + 19)? == 2, "stair slab")?;
        let index = |id| treads.iter().position(|t| t.id == id).ok_or("unplaced stair slab end");
        let (first, last) = match db.many(v, "tread").as_slice() {
            [a, b] => {
                let depth = v.mm(at + 23)?;
                require(depth > 0. && waist.is_none_or(|old| old == depth), "varying stair waist")?;
                waist = Some(depth);
                runs.push(id);
                (index(*a)?, index(*b)?)
            }
            [a] => {
                slabs.push(id);
                (index(*a)?, index(*a)?)
            }
            _ => return Err("unsupported stair slab span".into()),
        };
        require(first <= last && !covered[first..=last].contains(&true), "overlapping stair slab spans")?;
        covered[first..=last].fill(true);
    }
    require(covered.iter().all(|&ok| ok), "missing stair slab")?;
    super::relation(db.get(owner), 0xb44a14ad199cb342825706cf2a9e886f, &runs)?;
    if !slabs.is_empty() {
        super::relation(db.get(owner), 0xff27b8844e553f4fb57da0b173a7f489, &slabs)?;
    }
    let finish = |list: &[Placed]| {
        let first = list[0].thickness;
        if first > 0. && list.iter().all(|part| part.thickness == first) { first } else { 0. }
    };
    Ok(StairType {
        construction: Some(Construction::Monolithic),
        waist: waist.ok_or("missing flight slab")?,
        tread_cover: finish(treads),
        riser_cover: finish(rises),
        ..StairType::default()
    })
}

fn hit(at: P2, direction: P2, path: &[P2]) -> Result<Hit> {
    path.windows(2)
        .enumerate()
        .filter_map(|(i, ab)| {
            let (a, b) = (ab[0], ab[1]);
            let point = geom::line_intersection(at, at + direction, a, b)?;
            if (point - at).dot(direction) <= 0. || geom::dist_to_segment(point, a, b) > TOL {
                return None;
            }
            Some(Hit { point, along: i as f64 + geom::param_on_segment(point, a, b) })
        })
        .min_by(|a, b| a.point.dist(at).total_cmp(&b.point.dist(at)))
        .ok_or_else(|| "riser outside stair sides".into())
}

fn steps(plan: &Plan, risers: &[Placed]) -> Result<Vec<SketchStep>> {
    let mut sketch = Vec::with_capacity(risers.len());
    let mut previous: Option<(Hit, Hit)> = None;
    for s in risers {
        let across = P2(s.angle.cos(), s.angle.sin());
        let left = hit(s.at, across * -1., &plan.left)?;
        let right = hit(s.at, across, &plan.right)?;
        if let Some((a, b)) = previous {
            require(left.along > a.along && right.along > b.along, "stair sides run backwards")?;
            let between = |p: &P2, i: usize, first: Hit, last: Hit| {
                (first.along < i as f64 && (i as f64) < last.along && p.dist(first.point) > TOL && p.dist(last.point) > TOL).then_some(*p)
            };
            let mut ring = vec![a.point, b.point];
            ring.extend(plan.right.iter().enumerate().filter_map(|(i, p)| between(p, i, b, right)));
            ring.extend([right.point, left.point]);
            ring.extend(plan.left.iter().enumerate().rev().filter_map(|(i, p)| between(p, i, a, left)));
            require(
                ring.len() <= 64
                    && geom::area(&ring) > 1.
                    && !geom::ring_edges(&ring)
                        .any(|(a, b)| geom::ring_edges(&ring).any(|(c, d)| a != d && b != c && geom::crossing(a, b, c, d).is_some())),
                "invalid stair tread outline",
            )?;
            if ring.len() > 4 {
                let step: &mut SketchStep = sketch.last_mut().ok_or("missing previous stair riser")?;
                step.outline = ring;
            }
        } else {
            require(left.point.dist(plan.left[0]) < TOL && right.point.dist(plan.right[0]) < TOL, "unsupported stair start")?;
        }
        previous = Some((left, right));
        sketch.push(SketchStep { riser: [left.point, right.point], outline: Vec::new() });
    }
    let (a, b) = previous.ok_or("empty stair")?;
    require(
        plan.left.last().is_some_and(|p| p.dist(a.point) < TOL) && plan.right.last().is_some_and(|p| p.dist(b.point) < TOL),
        "unsupported stair end",
    )?;
    Ok(sketch)
}

pub(crate) fn import(project: &mut Project<'_>, owner: Id, floor: i32) -> Result<()> {
    let db = project.db;
    let rises = components(db, owner, RISERS)?;
    let treads = components(db, owner, TREADS)?;
    require(rises.len() == treads.len() + 1, "stair does not end on a riser")?;
    let plan = Plan::read(db.get(owner), rises.len())?;
    let level = &project.levels[&floor];
    let base = level.elevation + plan.offset;
    let each = plan.height / rises.len() as f64;
    for (i, s) in rises.iter().enumerate() {
        let z = base + (i + 1) as f64 * each;
        if let Some(t) = treads.get(i) {
            require(
                t.at.dist(s.at) < TOL
                    && (t.angle - s.angle).abs() < 1e-6
                    && (t.z - z).abs() < TOL
                    && db.many(db.get(s.id), "tread").contains(&t.id)
                    && db.many(db.get(t.id), "riser").contains(&s.id),
                "unconfirmed tread and riser pair",
            )?;
        }
        let above = treads.get(i).map_or(0., |t| t.thickness);
        require((s.z + above - z).abs() < TOL, "unexpected stair riser elevation")?;
    }
    let sketch = steps(&plan, &rises)?;
    let mut params = json!({
        "level":native_guid(level.source),"base_offset":-plan.offset,"height":plan.height,"width":plan.width,
        "riser":each,"tread":plan.going,"sketch":sketch,"railings":false
    });
    if plan.linked
        && let Some(top) = project.levels.get(&(floor + 1))
        && (base + plan.height - top.elevation).abs() < TOL
    {
        params["top_level"] = json!(native_guid(top.source));
    }
    let reason = if let Ok(t) = monolithic(db, owner, &rises, &treads)
        && project.session.model.check_stair_type("monolithic stair", &t).is_ok()
    {
        params["type"] = json!(super::insert(&mut project.session, &t)?);
        "placed risers, stair sides and flight slab thickness; simplified landing soffit, nosing and finishes"
    } else {
        "placed risers and stair sides; simplified support, nosing and finishes"
    };
    let reply = construct(&mut project.session, "stair", &params)?;
    identify(&mut project.session, &reply, owner)?;
    project.report.partial(owner, reason);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

    fn turn() -> Plan {
        Plan {
            left: vec![P2(0., 0.), P2(0., 1600.), P2(1800., 1600.)],
            right: vec![P2(800., 0.), P2(800., 800.), P2(1800., 800.)],
            width: 800.,
            height: 900.,
            going: 250.,
            offset: 0.,
            linked: false,
        }
    }

    #[test]
    fn stair_sides_keep_the_landing_corners_and_the_oblique_riser() {
        use openarchistudio_core::{
            model::{Element, Model},
            stairs,
        };

        let plan = turn();
        let row = |x, y, angle| Placed { id: 0, number: 0, at: P2(x, y), angle, z: 0., thickness: 0. };
        let mut placed = [
            row(400., 0., 0.),
            row(400., 400., 0.),
            row(500., 1000., -FRAC_PI_4),
            row(1200., 1200., -FRAC_PI_2),
            row(1800., 1200., -FRAC_PI_2),
        ];
        let sketch = steps(&plan, &placed).unwrap();
        assert_eq!(sketch.len(), 5);
        assert!(sketch[2].riser[0].dist(P2(0., 1500.)) < TOL);
        assert!(sketch[2].riser[1].dist(P2(800., 700.)) < TOL);
        assert_eq!(sketch[2].outline.len(), 6);
        assert!(sketch[2].outline.contains(&P2(0., 1600.)));
        assert!(sketch[2].outline.contains(&P2(800., 800.)));
        assert!(sketch[3].outline.is_empty());
        let mut s = crate::Session::new();
        let t = StairType {
            construction: Some(Construction::Monolithic),
            waist: 145.,
            tread_cover: 18.,
            riser_cover: 8.,
            ..StairType::default()
        };
        let name = super::super::insert(&mut s, &t).unwrap();
        let reply = construct(
            &mut s,
            "stair",
            &json!({
                "type":name, "sketch":sketch, "width":plan.width, "height":plan.height, "riser":180., "tread":plan.going, "railings":false
            }),
        )
        .unwrap();
        let source = 0x9fafcbd7aef74e14a3ef57ccb6b1f841;
        identify(&mut s, &reply, source).unwrap();
        s.model_mut().resolve();
        crate::sync_attributes(s.model_mut());
        s.model.check().unwrap();
        let (m, omitted) = Model::read(&s.model.to_json().unwrap()).unwrap();
        assert!(omitted.is_empty());
        assert_eq!(m.types.stair[&name], t);
        let Some(Element::Stair(st)) = m.elements.get(native_guid(source)) else { panic!("missing sketched stair") };
        assert_eq!(stairs::stair(&m, st).pads.len(), 4);
        assert!(!stairs::parts(&m, st).unwrap().is_empty());
        s.execute("type", &json!({"category":"stair","name":name,"waist":170.})).unwrap();
        assert_eq!(s.model.types.stair[&name].waist, 170.);
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(s.model.types.stair[&name], t);
        assert!(steps(&plan, &placed[..4]).is_err());
        placed.swap(1, 2);
        assert!(steps(&plan, &placed).is_err());
    }

    #[test]
    fn stair_sides_follow_the_placement_and_require_the_counted_straight_edges() {
        let mut v = vec![0_u8; 2900];
        let short = |v: &mut [u8], i: usize, x: u16| v[i..i + 2].copy_from_slice(&x.to_le_bytes());
        let real = |v: &mut [u8], i: usize, x: f64| v[i..i + 8].copy_from_slice(&x.to_le_bytes());
        short(&mut v, 51, 130);
        short(&mut v, 53, 3);
        short(&mut v, 73, 6);
        let path = |i: usize| 115 + i * 200 + if i == 9 { 800 } else { 0 };
        let plan = turn();
        for i in 0..10 {
            let p = path(i);
            short(&mut v, p, 3);
            short(&mut v, p + 2, 61);
            let side = if i == 6 { &plan.right } else { &plan.left };
            short(&mut v, p + 36, 3);
            for (j, point) in side.iter().enumerate() {
                real(&mut v, p + 64 + 16 * j, point.0 / 1000.);
                real(&mut v, p + 72 + 16 * j, point.1 / 1000.);
            }
            short(&mut v, p + 112, 1);
            short(&mut v, p + 114, 4);
            short(&mut v, p + 118, 769);
            short(&mut v, p + 120, 31);
        }
        let at = path(9) - 438;
        short(&mut v, at - 183, 3);
        real(&mut v, at - 29, 0.8);
        real(&mut v, at - 21, 0.9);
        short(&mut v, at, 5);
        for (i, x) in [(4, 0.18), (12, 0.25), (33, 2.), (41, -1.), (49, -0.05), (65, 1.), (81, -1.)] {
            real(&mut v, at + i, x);
        }
        let loaded = Plan::read(Data(&v), 5).unwrap();
        assert_eq!(loaded.offset, -50.);
        assert_eq!(loaded.right[0], P2(2000., -200.));
        assert_eq!(loaded.left[2], P2(400., 800.));
        assert!(Plan::read(Data(&v), 4).is_err());
        short(&mut v, path(5) + 40, 1);
        assert!(Plan::read(Data(&v), 5).is_err());
    }
}
