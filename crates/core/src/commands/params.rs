//! What commands read their parameters with, and how an element is written in a reply.

use super::*;

/// `[x, y]` in mm, finite and within the model's limits.
pub(super) fn point(v: &Value) -> Option<P2> {
    let p = match v.as_array()?.as_slice() {
        [x, y] => P2(x.as_f64()?, y.as_f64()?),
        _ => return None,
    };
    (p.is_finite() && p.0.abs() <= MAX_COORD && p.1.abs() <= MAX_COORD).then_some(p)
}

pub(crate) fn point_opt(c: &str, p: &Value, key: &str) -> Result<Option<P2>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => point(v).map(Some).ok_or_else(|| bad(c, format!("`{key}` must be a point [x, y] in mm, got {v}"))),
        None => Ok(None),
    }
}

pub(super) fn point_req(c: &str, p: &Value, key: &str) -> Result<P2, String> {
    point_opt(c, p, key)?.ok_or_else(|| bad(c, format!("`{key}` [x, y] is required")))
}

pub(crate) fn points(c: &str, p: &Value, key: &str) -> Result<Vec<P2>, String> {
    let a = p.get(key).and_then(Value::as_array).ok_or_else(|| bad(c, format!("`{key}` [[x, y], …] is required")))?;
    if a.len() > MAX_POINTS {
        return Err(bad(c, format!("`{key}` has more than {MAX_POINTS} points")));
    }
    a.iter().map(|v| point(v).ok_or_else(|| bad(c, format!("`{key}`: {v} is not a point [x, y] in mm")))).collect()
}

/// `[x, y, z]` in mm, finite and within the model's limits.
pub(super) fn point3(v: &Value) -> Option<[f64; 3]> {
    let [x, y, z] = v.as_array()?.as_slice() else { return None };
    let p = [x.as_f64()?, y.as_f64()?, z.as_f64()?];
    p.iter().all(|c| c.is_finite() && c.abs() <= MAX_COORD).then_some(p)
}

pub(super) fn points3(c: &str, p: &Value, key: &str) -> Result<Vec<[f64; 3]>, String> {
    let a = p.get(key).and_then(Value::as_array).ok_or_else(|| bad(c, format!("`{key}` [[x, y, z], …] is required")))?;
    if a.len() > MAX_POINTS {
        return Err(bad(c, format!("`{key}` has more than {MAX_POINTS} points")));
    }
    a.iter().map(|v| point3(v).ok_or_else(|| bad(c, format!("`{key}`: {v} is not a point [x, y, z] in mm")))).collect()
}

pub(crate) fn num(c: &str, p: &Value, key: &str) -> Result<Option<f64>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|x| x.is_finite() && x.abs() <= MAX_COORD)
            .map(Some)
            .ok_or_else(|| bad(c, format!("`{key}` must be a number in mm, got {v}"))),
        None => Ok(None),
    }
}

/// `key` as an angle in degrees, finite and within [`MAX_COORD`]; none when absent.
pub(super) fn angle_param(c: &str, p: &Value, key: &str) -> Result<Option<f64>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|x| x.is_finite() && x.abs() <= MAX_COORD)
            .map(Some)
            .ok_or_else(|| bad(c, format!("`{key}` must be an angle in degrees, got {v}"))),
        None => Ok(None),
    }
}

pub(crate) fn flag(c: &str, p: &Value, key: &str) -> Result<bool, String> {
    Ok(optional_flag(c, p, key)?.unwrap_or(false))
}

/// [`flag`], or `None` where it isn't given.
pub(crate) fn optional_flag(c: &str, p: &Value, key: &str) -> Result<Option<bool>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(v) => Err(bad(c, format!("`{key}` must be true or false, got {v}"))),
        None => Ok(None),
    }
}

/// [`flag`], `or` where it isn't given.
pub(super) fn flag_or(c: &str, p: &Value, key: &str, or: bool) -> Result<bool, String> {
    if absent(p.get(key)) { Ok(or) } else { flag(c, p, key) }
}

/// How a door or a window opens, by its name; blank, not said.
pub(super) fn operation(c: &str, name: &str) -> Result<Option<crate::model::Operation>, String> {
    if name.trim().is_empty() {
        return Ok(None);
    }
    crate::model::Operation::parse(name).map(Some).ok_or_else(|| {
        let names: Vec<&str> = crate::model::Operation::ALL.iter().map(|o| o.name()).collect();
        bad(c, format!("`operation` is one of {}, not `{name}`", names.join(", ")))
    })
}

/// An element of `m` by its id, or its GUID.
pub(crate) fn element_id(c: &str, m: &Model, v: &Value) -> Result<Id, String> {
    let g = serde_json::from_value::<Guid>(v.clone()).map_err(|_| bad(c, format!("{v} is not an element id or GUID")))?;
    m.elements.id(g).ok_or_else(|| bad(c, format!("no element {g}")))
}

/// `ids` [id, …], or one `id`: elements of the model, by id or GUID, each once, in the order given.
pub(crate) fn ids_param(c: &str, m: &Model, p: &Value) -> Result<Vec<Id>, String> {
    ids_param_with_limit(c, m, p, MAX_POINTS)
}

/// Queries may name an entire large project's selection rather than a drawing's points.
pub(super) fn ids_param_with_limit(c: &str, m: &Model, p: &Value, limit: usize) -> Result<Vec<Id>, String> {
    let as_id = |v: &Value| element_id(c, m, v);
    let ids: Vec<Id> = match (p.get("ids"), p.get("id")) {
        (Some(Value::Array(a)), _) if a.len() <= limit => a.iter().map(as_id).collect::<Result<_, _>>()?,
        (Some(Value::Array(_)), _) => return Err(bad(c, format!("`ids` lists more than {limit} elements"))),
        (v, Some(one)) if absent(v) => vec![as_id(one)?],
        _ => return Err(bad(c, "`ids` [id, …] is required")),
    };
    if let Some(missing) = ids.iter().find(|id| !m.elements.contains_key(id)) {
        return Err(bad(c, format!("no element {missing}")));
    }
    let mut seen = BTreeSet::new();
    Ok(ids.into_iter().filter(|id| seen.insert(*id)).collect())
}

/// `key`, an element by its id or its GUID, if given: as its GUID, or as the id given until the model resolves it.
pub(crate) fn id_opt(c: &str, p: &Value, key: &str) -> Result<Option<Guid>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => {
            serde_json::from_value(v.clone()).map(Some).map_err(|_| bad(c, format!("`{key}` must be an element id or GUID, got {v}")))
        }
        None => Ok(None),
    }
}

pub(super) fn count_opt(c: &str, p: &Value, key: &str, default: usize) -> Result<usize, String> {
    match p.get(key) {
        v if absent(v) => Ok(default),
        Some(v) => {
            v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| bad(c, format!("`{key}` must be a whole number, got {v}")))
        }
        None => Ok(default),
    }
}

/// `level` by name, id or GUID, as its GUID; the lowest level when not given. A plan view of a level names the level too.
pub(crate) fn level_param(c: &str, m: &Model, p: &Value, key: &str) -> Result<Guid, String> {
    plan_param(c, m, p, key).map(|(level, _)| level)
}

/// The plan `key` names, by name, id or GUID: a level's own plan (the lowest level's when not given), or a plan view of one. It
/// gives the level's GUID, and the plan view's when it is one: what an annotation says it is in.
pub(super) fn plan_param(c: &str, m: &Model, p: &Value, key: &str) -> Result<(Guid, Option<Guid>), String> {
    let id = match p.get(key) {
        v if absent(v) => m.levels().first().map(|(id, _)| *id).ok_or_else(|| bad(c, "the model has no levels"))?,
        Some(Value::String(n)) if Guid::parse(n).is_none() => {
            let levels = m.levels();
            levels
                .iter()
                .find(|(_, l)| l.name == *n)
                .map(|(id, _)| *id)
                .or_else(|| m.elements.iter().find_map(|(id, e)| matches!(e, Element::PlanView(v) if v.name == *n).then_some(*id)))
                .ok_or_else(|| {
                    let names: Vec<&str> = levels.iter().map(|(_, l)| l.name.as_str()).collect();
                    bad(c, format!("no level or plan view named `{n}` (the levels are: {})", names.join(", ")))
                })?
        }
        Some(v) => serde_json::from_value::<Guid>(v.clone())
            .ok()
            .and_then(|g| m.elements.id(g))
            .filter(|&id| m.plan_level(id).is_some())
            .ok_or_else(|| bad(c, format!("`{key}`: {v} is not a level or a plan view")))?,
        None => return Err(bad(c, "the model has no levels")),
    };
    let level = m.plan_level(id).map(|l| m.guid(l)).unwrap_or_default();
    Ok((level, m.plan_view(id).map(|_| m.guid(id))))
}

/// [`plan_param`] for a tag or a dimension, which may be in a detail (callout) of a plan too: that detail, not its level's plan.
pub(super) fn annotation_plan_param(c: &str, m: &Model, p: &Value, key: &str) -> Result<(Guid, Option<Guid>), String> {
    let (level, view) = plan_param(c, m, p, key)?;
    let detail = match p.get(key) {
        Some(v) if !absent(Some(v)) => serde_json::from_value::<Guid>(v.clone())
            .ok()
            .and_then(|g| m.elements.id(g))
            .filter(|id| matches!(m.elements.get(*id), Some(Element::DetailView(_))) && m.plan_level(*id).is_some())
            .map(|id| m.guid(id)),
        _ => None,
    };
    Ok((level, detail.or(view)))
}

/// `ceiling`: whether the annotation a command makes in view `view` goes in its reflected ceiling plan rather than its floor
/// plan. A level's plan and a plan view have one; a section, an elevation, a detail and a sheet don't.
pub(super) fn ceiling_param(c: &str, m: &Model, p: &Value, view: impl Key) -> Result<bool, String> {
    let up = flag(c, p, "ceiling")?;
    if up && !matches!(m.elements.get(view), Some(Element::Level(_) | Element::PlanView(_))) {
        return Err(bad(c, "`ceiling`: only a level's plan or a plan view has a ceiling plan to put it in"));
    }
    Ok(up)
}

/// `view` by name, id or GUID: a level's plan, a section, an elevation, a schedule or a 3D view, or with `sheets` a sheet
/// by its number; when not given, the plan of `level` (the lowest by default).
pub(crate) fn view_param(c: &str, m: &Model, p: &Value, sheets: bool) -> Result<Id, String> {
    let plan = || plan_param(c, m, p, "level").map(|(level, view)| m.elements.id(view.unwrap_or(level)).unwrap_or_default());
    match p.get("view") {
        v if absent(v) => plan(),
        Some(Value::String(n)) if Guid::parse(n).is_none() => {
            let sheet = || m.sheet_numbered(n).filter(|id| m.sheet(*id).is_some_and(|sh| sh.number == *n));
            // The first by id, a view or (with `sheets`) a sheet.
            let found = match (m.view_named(n), if sheets { sheet() } else { None }) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            found.ok_or_else(|| bad(c, format!("no view named `{n}`")))
        }
        Some(v) => serde_json::from_value::<Guid>(v.clone())
            .ok()
            .and_then(|g| m.elements.id(g))
            .ok_or_else(|| bad(c, format!("`view`: {v} is not a view"))),
        None => plan(),
    }
}

/// `type`, or the category's default ([`Model::default_type`]) when not given. [`Model::check`]
/// reports a name that doesn't exist, listing the ones that do.
pub(super) fn type_param(c: &str, p: &Value, m: &Model, category: &str) -> Result<String, String> {
    match string(c, p, "type")? {
        Some(n) => Ok(n),
        None => m.default_type(category).map(String::from).ok_or_else(|| bad(c, "the model has no types for this")),
    }
}

pub(super) fn level_name(m: &Model, id: impl Key) -> String {
    m.level(id).map_or_else(|| format!("level {}", m.shown(id)), |l| l.name.clone())
}

/// An insert's signed offset, including the continuation of the location line.
pub(super) fn along(w: &Wall, p: P2) -> f64 {
    w.axis().station(p).0
}

/// How far `p` is from a wall's centre line.
pub(super) fn off_centre(m: &Model, w: &Wall, p: P2) -> f64 {
    w.axis().distance(p, walls::centre(m, w))
}

/// The nearest wall at `at` on any level, with the heights it spans: what a level that does not cut it should be told about.
pub(super) fn wall_elsewhere(m: &Model, at: P2) -> Option<(Id, Guid, f64, f64)> {
    m.elements
        .iter()
        .filter_map(|(id, e)| match e {
            Element::Wall(w) => Some((id, w, off_centre(m, w, at))),
            _ => None,
        })
        .filter(|(_, w, d)| *d <= m.thickness(w) / 2.0 + 100.0)
        .min_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(id, w, _)| (*id, w.level, m.base_z(w), m.top_z(w)))
}

/// Keep the nearby wall's span and the relevant plan cut in both explicit and inferred-level failures.
pub(super) fn opening_host_error(c: &str, m: &Model, at: P2, level: Option<Guid>) -> String {
    let where_on = level.map_or_else(|| "any level".into(), |level| level_name(m, level));
    let none = format!("no wall at [{}, {}] on {where_on}", at.0, at.1);
    let fix = if level.is_some() {
        "give the wall that level, or a view range that cuts it"
    } else {
        "give `wall` with `offset`, or a view range that cuts it"
    };
    match wall_elsewhere(m, at) {
        Some((id, host_level, bottom, top)) => {
            let level = level.unwrap_or(host_level);
            bad(
                c,
                format!(
                    "{none}; wall {id} stands there but spans {bottom} to {top} mm and {} cuts at {} mm: {fix}",
                    level_name(m, level),
                    m.plan_range(level).cut
                ),
            )
        }
        None => bad(c, if level.is_some() { none } else { format!("{none}; {fix}") }),
    }
}

/// The wall a plan of `level` cuts nearest `at`, within its half thickness plus 100 mm of its centre
/// line, and how far along it `at` lies.
pub(super) fn wall_at(m: &Model, level: impl Key, at: P2) -> Option<(Guid, f64)> {
    m.elements
        .with_guids()
        .filter_map(|(_, id, e)| match e {
            Element::Wall(w) if m.cut_by(w, level) => Some((id, w, off_centre(m, w, at))),
            _ => None,
        })
        .filter(|(_, w, d)| *d <= m.thickness(w) / 2.0 + 100.0)
        .min_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(id, w, _)| (id, along(w, at)))
}

/// The same plan-cut lookup as an explicit level, ordered from ground upwards, then downwards below ground.
pub(super) fn wall_on_any_level(m: &Model, at: P2) -> Option<(Guid, f64)> {
    let levels = m.levels();
    let ground = levels.partition_point(|(_, level)| level.elevation < 0.0);
    levels[ground..].iter().chain(levels[..ground].iter().rev()).find_map(|(id, _)| wall_at(m, *id, at))
}

/// The outline `floor` gives a floor on `level` by default, along the centre lines of the walls
/// that bound its rooms: the outer outline of the largest piece they make, counter-clockwise; and
/// its courtyards, clockwise from their south-west corners: the loops of those walls standing free
/// inside it, joined to none of the outer walls, with no room in them and in no other loop. A loop
/// joined to the outer walls, or with a room in it, is rooms.
pub fn floor_outline(m: &Model, level: impl Key) -> Option<(Vec<P2>, Vec<Vec<P2>>)> {
    floor_outline_only(m, level, None)
}

/// [`floor_outline`] along the walls in `only` (none: every wall of the level), so Walls' Outline can follow just the
/// walls picked in the view.
pub fn floor_outline_only(m: &Model, level: impl Key, only: Option<&BTreeSet<Id>>) -> Option<(Vec<P2>, Vec<Vec<P2>>)> {
    let level = m.guid(level);
    // Each piece's outline, clockwise, the largest first.
    let mut pieces: Vec<Vec<P2>> =
        geom::faces(&outline_lines(m, &level, only), TOL).into_iter().filter(|f| geom::area(f) < -TOL * TOL).collect();
    pieces.sort_by(|a, b| geom::area(a).total_cmp(&geom::area(b)));
    let (outer, inner) = pieces.split_first()?;
    // The loops standing free inside the outline: the other pieces, inside it. Whether loop `a`
    // stands inside another; the innermost loop round a point, and so the loops rooms are in.
    let loops: Vec<&Vec<P2>> = inner.iter().filter(|f| f.iter().all(|q| geom::contains(outer, *q))).collect();
    let nested = |a: usize| (0..loops.len()).any(|b| b != a && loops[a].iter().all(|q| geom::contains(loops[b], *q)));
    let around = |p: P2| {
        (0..loops.len()).filter(|&a| geom::contains(loops[a], p)).max_by(|&a, &b| geom::area(loops[a]).total_cmp(&geom::area(loops[b])))
    };
    let indoors: Vec<usize> = m
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Room(r) if r.level == level => around(r.point),
            _ => None,
        })
        .collect();
    // Courtyards: the outermost loops, outdoors.
    let courtyards = (0..loops.len()).filter(|&a| !nested(a) && !indoors.contains(&a)).map(|a| tidy(loops[a])).collect();
    Some((outer.iter().rev().copied().collect(), courtyards))
}

/// The centre lines of the walls of `level` in `only` (none: all of them), as segments, as [`floor_outline`] reads them.
pub(super) fn outline_lines(m: &Model, level: &Guid, only: Option<&BTreeSet<Id>>) -> Vec<(P2, P2)> {
    let Some(only) = only else { return m.wall_lines(*level) };
    let mut lines = Vec::new();
    for id in m.bounding_walls(level, false) {
        if only.contains(&id) {
            lines.extend(geom::ring_edges(&walls::centre_line(m, id)));
        }
    }
    lines
}

/// The outline `floor` gives a floor on `level` along a face of the walls around it, out `offset` mm from that face,
/// and its courtyards: the face of each wall that the floor lies on. `Interior...` is the side the floor is on, and
/// `Exterior...` the other, so a core outline is a slab to the core faces, inside the finish. A positive offset moves
/// the line away from the wall, as the Options Bar's Offset does. A wall with no structural layer is an error when a
/// core face is asked for, naming it; a centre outline with no offset is [`floor_outline`].
pub fn floor_outline_faces(m: &Model, level: impl Key, face: WallFace, offset: f64) -> Result<(Vec<P2>, Vec<Vec<P2>>), String> {
    floor_outline_faces_of(m, level, face, offset, None, false)
}

/// [`floor_outline_faces`] along the walls in `only` (none: every wall of the level), so Walls' Outline can follow just
/// the walls picked in the view.
pub fn floor_outline_faces_of(
    m: &Model,
    level: impl Key,
    face: WallFace,
    offset: f64,
    only: Option<&BTreeSet<Id>>,
    centre_outward: bool,
) -> Result<(Vec<P2>, Vec<Vec<P2>>), String> {
    let level = m.guid(level);
    if face == WallFace::Centre && offset == 0.0 {
        return floor_outline_only(m, level, only)
            .ok_or_else(|| format!("no walls enclose an area on {}; give `boundary`", level_name(m, level)));
    }
    // The centre-line outline says which side of each wall the floor is on.
    let mut pieces: Vec<Vec<P2>> =
        geom::faces(&outline_lines(m, &level, only), TOL).into_iter().filter(|f| geom::area(f) < -TOL * TOL).collect();
    pieces.sort_by(|a, b| geom::area(a).total_cmp(&geom::area(b)));
    let (outer, inner) = match pieces.split_first() {
        Some((outer, inner)) => (outer, inner),
        None => return Err(format!("no walls enclose an area on {}; give `boundary`", level_name(m, level))),
    };
    let loops: Vec<&Vec<P2>> = inner.iter().filter(|f| f.iter().all(|q| geom::contains(outer, *q))).collect();
    let nested = |a: usize| (0..loops.len()).any(|b| b != a && loops[a].iter().all(|q| geom::contains(loops[b], *q)));
    let around = |p: P2| {
        (0..loops.len()).filter(|&a| geom::contains(loops[a], p)).max_by(|&a, &b| geom::area(loops[a]).total_cmp(&geom::area(loops[b])))
    };
    let indoors: Vec<usize> = m
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Room(r) if r.level == level => around(r.point),
            _ => None,
        })
        .collect();
    let courtyards: Vec<Vec<P2>> = (0..loops.len()).filter(|&a| !nested(a) && !indoors.contains(&a)).map(|a| tidy(loops[a])).collect();
    let inside = |q: P2| geom::contains(outer, q) && !courtyards.iter().any(|c| geom::contains(c, q));
    let mut lines: Vec<Vec<P2>> = Vec::new();
    let mut thickest: f64 = TOL;
    for id in m.bounding_walls(&level, false).collect::<Vec<_>>() {
        if only.is_some_and(|only| !only.contains(&id)) {
            continue;
        }
        let Some(w) = m.wall(id) else { continue };
        let (ext, int) = walls::faces(m, w);
        let thickness = (ext - int).abs();
        thickest = thickest.max(thickness);
        let axis = w.axis();
        let mid = axis.length() / 2.0;
        // Just off either face: which side the floor's area is on.
        let probe = thickness / 2.0 + 1.0;
        let inside_left = match (inside(axis.at(mid, probe)), inside(axis.at(mid, -probe))) {
            (true, false) => true,
            (false, true) => false,
            // A wall wholly inside the floor, or outside it (a partition): the left side, as a floor round the room.
            _ => true,
        };
        let side_left = match face {
            WallFace::Centre => true,
            WallFace::ExteriorFinish | WallFace::ExteriorCore => !inside_left,
            WallFace::InteriorFinish | WallFace::InteriorCore => inside_left,
        };
        let core = face.is_core();
        let resolved = match (face == WallFace::Centre, side_left, core) {
            (true, _, _) => WallFace::Centre,
            (false, true, false) => WallFace::ExteriorFinish,
            (false, false, false) => WallFace::InteriorFinish,
            (false, true, true) => WallFace::ExteriorCore,
            (false, false, true) => WallFace::InteriorCore,
        };
        if core && walls::core_faces(m, w).is_none() {
            return Err(format!(
                "wall {id} ({}): it has no core (its type has no structural layer); give a finish outline, or give the wall a core",
                w.type_name
            ));
        }
        // A centre-line offset goes toward the floor, into the loop, on every wall whatever way it was drawn; Space
        // turns that round to the outside.
        let offset = if face == WallFace::Centre {
            let inward = if inside_left { offset } else { -offset };
            if centre_outward { -inward } else { inward }
        } else {
            offset
        };
        if let Some(line) = walls::face_line(m, id, resolved, offset) {
            let pts = line.points();
            if pts.len() >= 2 {
                lines.push(pts);
            }
        }
    }
    // Lines of walls of different thickness meet at a corner a little apart: each pair of ends that belong to the same
    // corner is run on to the point where their lines cross, so a corner stays square and is not cut at 45°. Offset
    // moves the ends too, so the gap a corner may leave grows with it by twice.
    let reach = thickest + 2.0 * offset.abs() + TOL;
    let ends: Vec<(usize, usize, P2)> = lines
        .iter()
        .enumerate()
        .flat_map(|(i, l)| {
            let last = l.len() - 1;
            [(i, 0, l[0]), (i, last, l[last])]
        })
        .collect();
    let mut joins: Vec<(P2, P2)> = Vec::new();
    let mut met = vec![false; ends.len()];
    for a in 0..ends.len() {
        if met[a] {
            continue;
        }
        let (ai, api, ap) = ends[a];
        let near = (a + 1..ends.len())
            .filter(|&b| !met[b] && ends[b].0 != ai)
            .filter_map(|b| {
                let d = ap.dist(ends[b].2);
                (d <= reach).then_some((b, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((b, _)) = near else { continue };
        let (bi, bpi, bp) = ends[b];
        let way = |li: usize, pi: usize| {
            let pts = &lines[li];
            if pi == 0 { pts.get(1).map(|q| pts[pi] - *q) } else { pts.get(pi - 1).map(|q| pts[pi] - *q) }
        };
        let crossing = way(ai, api).zip(way(bi, bpi)).and_then(|(da, db)| geom::line_intersection(ap, ap + da, bp, bp + db));
        match crossing.filter(|x| x.dist(ap) <= reach && x.dist(bp) <= reach) {
            Some(x) => {
                lines[ai][api] = x;
                lines[bi][bpi] = x;
            }
            // Walls running the same way, or a corner too far to miter: a short segment still closes it.
            None if ap.dist(bp) > TOL => joins.push((ap, bp)),
            None => {}
        }
        met[a] = true;
        met[b] = true;
    }
    let mut segs: Vec<(P2, P2)> = lines.iter().flat_map(|l| geom::ring_edges(l)).collect();
    segs.extend(joins);
    let mut faces: Vec<Vec<P2>> = geom::faces(&segs, TOL).into_iter().filter(|f| geom::area(f) < -TOL * TOL).collect();
    faces.sort_by(|a, b| geom::area(a).total_cmp(&geom::area(b)));
    let (outer, inner) = match faces.split_first() {
        Some((outer, inner)) => (outer, inner),
        None => return Err(format!("no walls enclose an area on {}; give `boundary`", level_name(m, level))),
    };
    let loops: Vec<&Vec<P2>> = inner.iter().filter(|f| f.iter().all(|q| geom::contains(outer, *q))).collect();
    let nested = |a: usize| (0..loops.len()).any(|b| b != a && loops[a].iter().all(|q| geom::contains(loops[b], *q)));
    let around = |p: P2| {
        (0..loops.len()).filter(|&a| geom::contains(loops[a], p)).max_by(|&a, &b| geom::area(loops[a]).total_cmp(&geom::area(loops[b])))
    };
    let indoors: Vec<usize> = m
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Room(r) if r.level == level => around(r.point),
            _ => None,
        })
        .collect();
    let courtyards = (0..loops.len()).filter(|&a| !nested(a) && !indoors.contains(&a)).map(|a| tidy(loops[a])).collect();
    Ok((outer.iter().rev().copied().collect(), courtyards))
}

/// Revit-style grid naming: the letter after the last grid's letter, else the next number.
pub(super) fn next_grid_name(m: &Model) -> String {
    let names: Vec<&str> = m
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Grid(g) => Some(g.name.as_str()),
            _ => None,
        })
        .collect();
    let mut last = names.last().map_or("", |n| n).chars();
    let letter = match (last.next(), last.next()) {
        (Some(ch), None) if ch.is_ascii_uppercase() && ch < 'Z' => Some(char::from(ch as u8 + 1).to_string()),
        _ => None,
    };
    match letter {
        Some(l) if !names.contains(&l.as_str()) => l,
        _ => next_number(names.iter().copied()),
    }
}

/// An element as agents read it: its fields (what it points at by GUID) plus its `id`, its `guid` and derived values.
pub fn element_json(m: &Model, id: Id) -> Value {
    element_json_with(m, id, &crate::rooms::Rooms::new(m))
}

/// [`element_json`], a room's boundary found among `rooms`: what one look at many elements shares.
pub fn element_json_with(m: &Model, id: Id, rooms: &crate::rooms::Rooms) -> Value {
    let mut fields = element_fields(m, id, rooms);
    if let Some(Element::Viewport(v)) = m.elements.get(id) {
        fields["size"] = json!(sheet::placed_size(m, v, v.scale));
    }
    fields
}
