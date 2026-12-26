//! Where the project is: base and survey points, locations, project north.

use super::*;

/// `[x, y, z]` under `key`, mm, within the map's bounds.
pub(super) fn shared3(c: &str, p: &Value, key: &str) -> Result<Option<[f64; 3]>, String> {
    use crate::model::MAX_MAP;
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => v
            .as_array()
            .and_then(|a| match a.as_slice() {
                [x, y, z] => Some([x.as_f64()?, y.as_f64()?, z.as_f64()?]),
                _ => None,
            })
            .filter(|q| q.iter().all(|x| crate::coordinates::on_map(*x)))
            .map(Some)
            .ok_or_else(|| bad(c, format!("`{key}` must be [x, y, z] in mm, each within ±{MAX_MAP:e}, got {v}"))),
        None => Ok(None),
    }
}

/// A shared coordinate under `key`, mm.
pub(super) fn shared1(c: &str, p: &Value, key: &str) -> Result<Option<f64>, String> {
    use crate::model::MAX_MAP;
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|x| crate::coordinates::on_map(*x))
            .map(Some)
            .ok_or_else(|| bad(c, format!("`{key}` must be a number of mm within ±{MAX_MAP:e}, got {v}"))),
        None => Ok(None),
    }
}

/// An angle to true north under `key`, degrees.
pub(super) fn north_angle(c: &str, p: &Value, key: &str) -> Result<Option<f64>, String> {
    match amount(c, p, key, "degrees")? {
        Some(a) if a.abs() > 360.0 => Err(bad(c, format!("`{key}` must be degrees from -360 to 360, got {a}"))),
        a => Ok(a),
    }
}

/// Reset Coordinates: the active location back on the internal origin (no offset, no turn, a scale of 1), both points on it,
/// and every link placed by base points or by shared coordinates pinned by hand where it stands now, so none moves.
pub(super) fn reset_coordinates(s: &mut Session) -> R {
    let c = "coordinates";
    let m = &s.model;
    let mut pinned = Vec::new();
    for (id, e) in &m.elements {
        let Element::Link(l) = e else { continue };
        if l.by == crate::link::By::Manual {
            continue;
        }
        // Where it stands: worked out from its file, else where it stood when it was last loaded, as the project remembers.
        let (at, angle, raised) = match (m.loaded.get(&l.path), l.placed) {
            (Some(other), _) => crate::link::placement(m, l, other),
            (None, Some(p)) => (p.at, p.angle, p.raised),
            (None, None) => {
                return Err(bad(
                    c,
                    format!("link `{}` has never been loaded, so where it stands isn't known: `reload` it first, or delete it", l.name),
                ));
            }
        };
        pinned
            .push((*id, crate::model::Link { by: crate::link::By::Manual, at, angle, raised, location: None, placed: None, ..l.clone() }));
    }
    let m = s.model_mut();
    for (id, l) in pinned {
        m.elements.insert(id, Element::Link(l));
    }
    m.coordinates.base = [0.0; 3];
    m.coordinates.survey = [0.0; 3];
    // The active site on the internal origin, its map system kept.
    let g = crate::model::Georeference { eastings: 0.0, northings: 0.0, height: 0.0, rotation: 0.0, scale: 1.0, ..m.site().clone() };
    m.set_site(g);
    Ok(s.model.coordinates_report())
}

pub(super) fn coordinates(s: &mut Session, p: &Value) -> R {
    use crate::coordinates::Move;
    let c = "coordinates";
    only(c, p, &["base", "survey", "move", "acquire", "reset"])?;
    if flag(c, p, "reset")? {
        return reset_coordinates(s);
    }
    if let Some(from) = id_opt(c, p, "acquire")? {
        let m = &s.model;
        let mut g = m.site().clone();
        match m.elements.get(from) {
            Some(Element::CadImport(ci)) => {
                // A drawing's own coordinates are the map's: where its origin stands, the shared coordinates are its, in mm,
                // and its axes the map's. The elevation stays.
                let z = m.elevation(ci.level);
                let shared = [ci.origin.0 * ci.scale, ci.origin.1 * ci.scale, g.to_shared([ci.at.0, ci.at.1, z])[2]];
                g.rotation = -ci.angle;
                g.specify([ci.at.0, ci.at.1, z], shared);
            }
            Some(Element::Link(l)) => {
                let other = m.loaded.get(&l.path).ok_or_else(|| bad(c, format!("link `{}` isn't loaded: `reload` it first", l.name)))?;
                // Where its origin stands here, its shared coordinates are this project's from now on.
                let (at, angle, dz) = crate::link::placement(m, l, other);
                let theirs = l.location.as_deref().and_then(|n| other.site_named(n)).unwrap_or(other.site());
                (g.rotation, g.scale) = (theirs.rotation - angle, theirs.scale);
                // Its map system comes with it, where it names one.
                if !theirs.crs.is_empty() {
                    g = crate::model::Georeference { eastings: 0.0, northings: 0.0, height: 0.0, ..theirs.clone() };
                    (g.rotation, g.scale) = (theirs.rotation - angle, theirs.scale);
                }
                g.specify([at.0, at.1, dz], theirs.to_shared([0.0; 3]));
            }
            _ => {
                return Err(bad(
                    c,
                    format!("`acquire` takes a link or a CAD drawing placed in the project, and element {from} is neither"),
                ));
            }
        }
        g.rotation = (g.rotation + 180.0).rem_euclid(360.0) - 180.0;
        g.check().map_err(|e| bad(c, e))?;
        let m = s.model_mut();
        m.set_site(g);
        let mut r = m.coordinates_report();
        r["acquired"] = json!({"from": from, "location": m.frames().location()});
        return Ok(r);
    }
    let base = match p.get("base") {
        v if absent(v) => None,
        Some(v) => Some(point3(v).ok_or_else(|| bad(c, format!("`base` must be [x, y, z] in mm, got {v}")))?),
        None => None,
    };
    let survey = match p.get("survey") {
        v if absent(v) => None,
        Some(v) => Some(point3(v).ok_or_else(|| bad(c, format!("`survey` must be [x, y, z] in mm, got {v}")))?),
        None => None,
    };
    let how = match string(c, p, "move")?.as_deref() {
        None | Some("point") => Move::Point,
        Some("system") => Move::System,
        Some(other) => {
            return Err(bad(c, format!("`move` is point (the point alone) or system (the shared system with it), not `{other}`")));
        }
    };
    if base.is_some() || survey.is_some() {
        let m = s.model_mut();
        if let Some(b) = base {
            m.coordinates.base = b;
        }
        if let Some(sv) = survey {
            m.move_survey(sv, how);
        }
    }
    Ok(s.model.coordinates_report())
}

pub(super) fn location(s: &mut Session, p: &Value) -> R {
    use crate::coordinates::MAX_LOCATIONS;
    let c = "location";
    only(
        c,
        p,
        &["name", "east", "north", "elevation", "angle", "scale", "rename", "activate", "delete", "shift", "latitude", "longitude", "crs"],
    )?;
    let name = name_param(c, p, "name")?;
    let shift = shared3(c, p, "shift")?;
    let shifted = |g: &mut crate::model::Georeference, d: [f64; 3]| {
        g.eastings += d[0];
        g.northings += d[1];
        g.height += d[2];
    };
    let Some(name) = name else {
        if let Some(d) = shift {
            let m = s.model_mut();
            let mut g = m.site().clone();
            shifted(&mut g, d);
            g.check().map_err(|e| bad(c, e))?;
            m.set_site(g);
            for (n, g) in &mut m.coordinates.sites {
                shifted(g, d);
                g.check().map_err(|e| bad(c, format!("site `{n}`: {e}")))?;
            }
        }
        let r = s.model.coordinates_report();
        return Ok(json!({"active": r["active"], "locations": r["locations"]}));
    };
    let m = s.model_mut();
    let active = m.coordinates.active == name;
    if flag(c, p, "delete")? {
        if active {
            return Err(bad(c, format!("`{name}` is the active site; activate another first")));
        }
        if m.coordinates.sites.remove(&name).is_none() {
            return Err(bad(c, format!("there's no location `{name}`")));
        }
        return Ok(json!({"deleted": name}));
    }
    let was = m.site_named(&name).cloned();
    let rename = name_param(c, p, "rename")?;
    if was.is_none() && rename.is_some() {
        return Err(bad(c, format!("there's no location `{name}` to rename")));
    }
    // A new one starts as a copy of the active one.
    let mut g = was.clone().unwrap_or_else(|| m.site().clone());
    // Its map system, as `georeference` takes one.
    if let Some(crs) = string(c, p, "crs")? {
        g.crs = crs.trim().to_string();
        if let Some(code) = crate::crs::code(&g.crs).filter(|code| crate::crs::known(*code)) {
            g.description = Some(crate::crs::lookup(code).map_err(|e| bad(c, e))?.name);
        } else if g.crs.is_empty() {
            g.description = None;
        }
    }
    if let Some(a) = north_angle(c, p, "angle")? {
        g.rotation = a;
    }
    if let Some(x) = amount(c, p, "scale", "grid over ground")? {
        g.scale = x;
    }
    // East, north and elevation are the Survey Point's, as Revit shows a site; the georeference is the internal origin's.
    let survey = m.coordinates.survey;
    let mut at = g.to_shared(survey);
    for (i, key) in ["east", "north", "elevation"].into_iter().enumerate() {
        if let Some(x) = shared1(c, p, key)? {
            at[i] = x;
        }
    }
    // Or put on the globe, through the site's map system.
    match (amount(c, p, "longitude", "degrees")?, amount(c, p, "latitude", "degrees")?) {
        (None, None) => {}
        (Some(lon), Some(lat)) => {
            let map = g.map().ok_or_else(|| {
                bad(c, "`latitude` and `longitude` need the site's map system: name a projected EPSG code with `georeference` (`crs`)")
            })?;
            (at[0], at[1]) = crate::crs::from_wgs84(map.code, lon, lat).map_err(|e| bad(c, e))?;
        }
        _ => return Err(bad(c, "`latitude` and `longitude` go together")),
    }
    g.specify(survey, at);
    if let Some(d) = shift {
        shifted(&mut g, d);
    }
    let name = match rename {
        Some(to) if to != name => {
            if m.site_named(&to).is_some() {
                return Err(bad(c, format!("there's already a location `{to}`")));
            }
            if let Some(kept) = m.coordinates.sites.remove(&name) {
                m.coordinates.sites.insert(to.clone(), kept);
            }
            // The active name is a reference to its library entry, so it follows.
            rename_entry(m, &LibKind::Location, &name, &to);
            to
        }
        _ => name,
    };
    g.check().map_err(|e| bad(c, format!("location `{name}`: {e}")))?;
    if was.is_none() && m.coordinates.sites.len() + 1 >= MAX_LOCATIONS {
        return Err(bad(c, format!("the project holds up to {MAX_LOCATIONS} locations")));
    }
    if active {
        m.set_site(g.clone());
    } else {
        m.coordinates.sites.insert(name.clone(), g.clone());
    }
    if flag(c, p, "activate")? {
        m.activate_site(&name);
    }
    let active = m.coordinates.active.clone();
    m.sync_library();
    let (id, guid) = (m.library.id(&LibKind::Location, &name), m.library.guid(&LibKind::Location, &name));
    Ok(json!({"name": name, "location": g.location(survey), "georeference": g, "active": active, "id": id, "guid": guid}))
}

pub(super) fn rotate_project_north(s: &mut Session, p: &Value) -> R {
    let c = "rotate_project_north";
    only(c, p, &["angle", "true_north", "about"])?;
    let angle = match (num(c, p, "angle")?, flag(c, p, "true_north")?) {
        (Some(a), false) if a.abs() <= 360.0 => a,
        (Some(a), false) => return Err(bad(c, format!("`angle` is degrees from -360 to 360, not {a}"))),
        (None, true) => s.model.site().rotation,
        (Some(_), true) => return Err(bad(c, "give `angle` or `true_north`, not both")),
        (None, false) => return Err(bad(c, "give `angle` (degrees, counter-clockwise) or `true_north: true`")),
    };
    let base = s.model.coordinates.base;
    let about = point_opt(c, p, "about")?.unwrap_or(P2(base[0], base[1]));
    let (sin, cos) = angle.to_radians().sin_cos();
    let turn = move |q: P2| {
        let d = q - about;
        about + P2(d.0 * cos - d.1 * sin, d.0 * sin + d.1 * cos)
    };
    let micro = |q: P2| micron(turn(q));
    let mo = Motion { map: &micro, slide: None, mirror: false };
    // What has a place in plan turns; what hasn't (levels, sheets, links worked out from the points) stays.
    let m = &s.model;
    let all: BTreeSet<Id> = m.elements.keys().copied().collect();
    // A title block stands at its sheet's origin, as paper does.
    let paper = |id: &Id| m.elements.get(*id).is_some_and(|e| m.parameter_category(e) == "titleblock");
    let ids: Vec<Id> = all.iter().copied().filter(|id| !paper(id) && transformed(c, m, *id, &mo, &all).is_ok()).collect();
    relocate(c, s, &ids, &mo, None)?;
    let m = s.model_mut();
    let co = &mut m.coordinates;
    for pt in [&mut co.base, &mut co.survey] {
        let q = turn(P2(pt[0], pt[1]));
        (pt[0], pt[1]) = (q.0, q.1);
    }
    let wrap = |a: f64| {
        let a = (a + 180.0).rem_euclid(360.0) - 180.0;
        if a.abs() < 1e-9 { 0.0 } else { a }
    };
    // Every site turns back by as much about the point that stays, so every point keeps its place in the world.
    let fixed = [about.0, about.1, 0.0];
    let turned = |g: &mut crate::model::Georeference| {
        let q = g.to_shared(fixed);
        g.rotation = wrap(g.rotation - angle);
        g.specify(fixed, q);
    };
    co.sites.values_mut().for_each(turned);
    let mut g = m.site().clone();
    turned(&mut g);
    m.set_site(g);
    for e in m.elements.values_mut() {
        if let Element::Link(l) = e
            && l.by == crate::link::By::Base
        {
            l.angle = wrap(l.angle + angle);
        }
    }
    Ok(json!({"angle": angle, "rotated": ids}))
}

pub(super) fn specify_coordinates(s: &mut Session, p: &Value) -> R {
    let c = "specify_coordinates";
    only(c, p, &["at", "east", "north", "elevation", "angle", "on", "level"])?;
    let picked = !absent(p.get("on")) || !absent(p.get("level"));
    let at = match p.get("at").and_then(Value::as_array).map(Vec::len) {
        Some(2) => {
            let q = point_req(c, p, "at")?;
            let on = match p.get("on") {
                v if absent(v) => None,
                Some(v) => Some(element_id(c, &s.model, v)?),
                None => None,
            };
            let level = match (on.and_then(|id| s.model.elements.get(id)).and_then(|e| s.model.level_of(e)), absent(p.get("level"))) {
                (Some(l), true) => l,
                _ => level_param(c, &s.model, p, "level")?,
            };
            let z = crate::coordinates::picked_z(&s.model, level, q, on);
            [q.0, q.1, z]
        }
        _ if picked => {
            return Err(bad(c, "`on` and `level` work out the height of a point picked in plan: give `at` as [x, y] with them"));
        }
        _ => point3_req(c, p, "at")?,
    };
    let need = |key: &str| shared1(c, p, key)?.ok_or_else(|| bad(c, format!("`{key}` (mm) is required")));
    let shared = [need("east")?, need("north")?, need("elevation")?];
    let mut g = s.model.site().clone();
    if let Some(a) = north_angle(c, p, "angle")? {
        g.rotation = a;
    }
    g.specify(at, shared);
    g.check().map_err(|e| bad(c, e))?;
    let m = s.model_mut();
    m.set_site(g);
    Ok(json!({"active": m.coordinates.active, "location": m.frames().location(), "georeference": m.georeference}))
}

pub(super) fn convert_coordinates(s: &mut Session, p: &Value) -> R {
    use crate::coordinates::{Frame, Frames};
    let c = "convert_coordinates";
    only(c, p, &["points", "from", "to", "location"])?;
    let frame = |key: &str| -> Result<Frame, String> {
        let f = string(c, p, key)?.ok_or_else(|| bad(c, format!("`{key}` ({}) is required", Frame::NAMES)))?;
        Frame::parse(&f).ok_or_else(|| bad(c, format!("`{key}` is one of {}, not `{f}`", Frame::NAMES)))
    };
    let (from, to) = (frame("from")?, frame("to")?);
    let a = p.get("points").and_then(Value::as_array).ok_or_else(|| bad(c, "`points` [[x, y, z], …] is required"))?;
    if a.len() > MAX_POINTS {
        return Err(bad(c, format!("`points` has more than {MAX_POINTS} points")));
    }
    let pts = a
        .iter()
        .map(|v| shared3(c, &json!({"p": v}), "p")?.ok_or_else(|| bad(c, format!("`points`: {v} is not a point [x, y, z] in mm"))))
        .collect::<Result<Vec<_>, _>>()?;
    let m = &s.model;
    let name = name_param(c, p, "location")?.unwrap_or_else(|| m.coordinates.active.clone());
    let site = m.site_named(&name).ok_or_else(|| {
        let names: Vec<&str> = std::iter::once(&m.coordinates.active).chain(m.coordinates.sites.keys()).map(String::as_str).collect();
        bad(c, format!("there's no location `{name}`; the project has {}", names.join(", ")))
    })?;
    let f = Frames { co: &m.coordinates, site };
    let out: Vec<[f64; 3]> = pts.into_iter().map(|q| f.convert(q, from, to)).collect::<Result<_, _>>().map_err(|e| bad(c, e))?;
    if out.iter().flatten().any(|x| !crate::coordinates::on_map(*x)) {
        return Err(bad(c, "a point lands past the coordinates' bounds"));
    }
    Ok(json!({"points": out, "from": string(c, p, "from")?, "to": string(c, p, "to")?, "location": name}))
}
