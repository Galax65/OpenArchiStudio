//! Morphs: made of an outline, a profile turned, a body given whole or other elements, and edited face by face.

use super::*;
use crate::csg::Operation;
use crate::model::Morph;
use crate::polyhedron::EdgeKind;
use crate::polyhedron::Face;
use crate::polyhedron::Polyhedron;
use crate::view3d::P3;
use crate::view3d::Solid;

/// The most elements made into morphs by one command.
const MAX_CONVERTED: usize = 256;

/// The most pieces of one element joined into a morph's body.
const MAX_JOINED: usize = 256;

/// Panels of a whole turn where none are asked for.
const SEGMENTS: u32 = 36;

pub(super) const MORPH_FIELDS: [&str; 18] = [
    "boundary",
    "holes",
    "height",
    "profile",
    "turn",
    "axis",
    "segments",
    "body",
    "triangles",
    "at",
    "angle",
    "level",
    "offset",
    "material",
    "surface",
    "shadow",
    "solid_cuts",
    "closed",
];

pub(super) fn morph(s: &mut Session, p: &Value) -> R {
    let made = morph_of(&s.model, p)?;
    let id = s.model_mut().insert(Element::Morph(made));
    said(s, id)
}

/// The morph `morph` makes of `p`, which a front end shows before it is made.
pub fn morph_of(m: &Model, p: &Value) -> Result<Morph, String> {
    let c = "morph";
    only(c, p, &MORPH_FIELDS)?;
    let level = level_param(c, m, p, "level")?;
    let mut angle = angle_param(c, p, "angle")?.unwrap_or(0.);
    let at = point_opt(c, p, "at")?;
    let given: Vec<&str> = ["boundary", "profile", "body", "triangles"].into_iter().filter(|k| !absent(p.get(k))).collect();
    let [shape] = given[..] else {
        return Err(bad(c, "give one of `boundary` (an outline in plan), `profile` (to turn), `body` and `triangles`"));
    };
    let (at, body) = match shape {
        "boundary" => {
            let outline = points(c, p, "boundary")?;
            let at = at.or_else(|| outline.first().copied()).unwrap_or_default();
            let along = crate::model::heading(angle);
            let local = |q: P2| P2((q - at).dot(along), (q - at).dot(along.perp()));
            let ring: Vec<P2> = outline.into_iter().map(local).collect();
            if ring.len() < 3 || geom::area(&ring).abs() < 1. {
                return Err(bad(c, "`boundary` is an outline of three points or more, with an area"));
            }
            let mut holes = Vec::new();
            for hole in p.get("holes").and_then(Value::as_array).into_iter().flatten() {
                let hole = points(c, &json!({"holes": hole}), "holes")?;
                holes.push(hole.into_iter().map(local).collect::<Vec<P2>>());
            }
            let body = match num(c, p, "height")?.unwrap_or(0.) {
                0. => Polyhedron::polygon(&ring, &holes, 0.),
                height => Polyhedron::prism(&ring, &holes, 0., height).map_err(|e| bad(c, e))?,
            };
            (at, body)
        }
        "profile" => {
            let mut profile = points(c, p, "profile")?;
            let turn = angle_param(c, p, "turn")?.unwrap_or(360.);
            let axis = if absent(p.get("axis")) { None } else { Some(points(c, p, "axis")?) };
            let start = match axis.as_deref() {
                None => None,
                Some(&[a, b]) if a.dist(b) > crate::model::TOL && at.is_none() && absent(p.get("angle")) => Some((a, (b - a).unit())),
                Some(_) => return Err(bad(c, "`axis` is two places of a plan, a line; `at` and `angle` come of it, so give neither")),
            };
            // Lying in a plan, it turns about a line there: the way along it that leaves the profile on its left.
            let line = start.map(|(a, way)| {
                let left = profile.iter().map(|q| way.cross(*q - a)).fold(0., |far: f64, d| if d.abs() > far.abs() { d } else { far });
                (a, if left < 0. { way * -1. } else { way })
            });
            if let Some((a, way)) = line {
                profile.iter_mut().for_each(|q| *q = P2(way.cross(*q - a), way.dot(*q - a)));
            }
            let body = Polyhedron::revolved(&profile, flag(c, p, "closed")?, turn, segments(c, p, SEGMENTS)?).map_err(|e| bad(c, e))?;
            match line {
                None => (at.unwrap_or_default(), body),
                Some((a, way)) => {
                    angle = way.1.atan2(way.0).to_degrees();
                    (a, body.moved(|q| [q[2], q[0], q[1]], false))
                }
            }
        }
        "body" => {
            let body: Polyhedron = serde_json::from_value(p["body"].clone()).map_err(|e| bad(c, format!("`body`: {e}")))?;
            (at.unwrap_or_default(), body)
        }
        _ => {
            let tris = p["triangles"].as_array().ok_or_else(|| bad(c, "`triangles` is [[[x,y,z],[x,y,z],[x,y,z]], …]"))?;
            let tris = tris.iter().map(|t| {
                let corners: Vec<P3> = t.as_array()?.iter().map(point3).collect::<Option<_>>()?;
                <[P3; 3]>::try_from(corners).ok()
            });
            let tris: Option<Vec<[P3; 3]>> = tris.collect();
            let tris = tris.ok_or_else(|| bad(c, "`triangles` is a list of three points [x,y,z] each, mm"))?;
            (at.unwrap_or_default(), Polyhedron::of_triangles(&tris, &[], &[]).map_err(|e| bad(c, e))?)
        }
    };
    let mut fields =
        json!({"level": level, "at": at, "angle": angle, "offset": num(c, p, "offset")?.unwrap_or(0.), "body": Polyhedron::default()});
    fields["material"] = json!(string(c, p, "material")?.unwrap_or_else(|| default_material(m)));
    for key in ["surface", "shadow"].into_iter().filter(|k| !absent(p.get(k))) {
        fields[key] = p[key].clone();
    }
    if let Some(cuts) = p.get("solid_cuts").filter(|v| !v.is_null()) {
        let cuts = cuts.as_array().ok_or_else(|| bad(c, "`solid_cuts` is a list of cutting elements"))?;
        fields["solid_cuts"] = json!(cuts.iter().map(|q| element_id(c, m, q).map(|id| m.guid(id))).collect::<Result<Vec<_>, _>>()?);
    }
    let mut made: Morph = serde_json::from_value(fields).map_err(|e| bad(c, e))?;
    made.body = body.into();
    made.check(c)?;
    Ok(made)
}

/// What the command says of morph `id`.
fn said(s: &Session, id: Id) -> R {
    let made = s.model.morph(id).ok_or("morph: it went missing as it was made")?;
    let mut out = morph_measured(&s.model, made);
    out.insert("id".into(), json!(id));
    Ok(Value::Object(out))
}

fn segments(c: &str, p: &Value, or: u32) -> Result<u32, String> {
    let max = crate::polyhedron::MAX_SEGMENTS;
    match num(c, p, "segments")? {
        None => Ok(or),
        Some(n) if (1. ..=f64::from(max)).contains(&n) && n.fract() == 0. => Ok(n as u32),
        Some(n) => Err(bad(c, format!("`segments` is a whole number from 1 to {max}, not {n}"))),
    }
}

/// The building material a morph is made of where none is said: what the project's walls are.
fn default_material(m: &Model) -> String {
    let layers = m.default_type("wall").map(|t| m.type_layers("wall", t)).unwrap_or_default();
    let named = || layers.iter().filter(|l| !l.material.is_empty());
    let own = named().find(|l| l.function == crate::model::Function::Structure).or_else(|| named().next());
    own.map(|l| l.material.clone()).unwrap_or_default()
}

pub(super) fn morph_from(s: &mut Session, p: &Value) -> R {
    let c = "morph_from";
    only(c, p, &["ids", "keep"])?;
    let ids = ids_param(c, &s.model, p)?;
    if ids.is_empty() || ids.len() > MAX_CONVERTED {
        return Err(bad(c, format!("`ids` names 1 to {MAX_CONVERTED} elements to make morphs of")));
    }
    let keep = flag(c, p, "keep")?;
    if !keep {
        refuse_pinned(c, &s.model, &ids, "change")?;
    }
    let made = ids.iter().map(|id| converted(&s.model, *id).map_err(|e| bad(c, e))).collect::<Result<Vec<Morph>, _>>()?;
    let new: Vec<Id> = made.into_iter().map(|one| s.model_mut().insert(Element::Morph(one))).collect();
    // Each stands on the layer of what it was made of.
    for (old, id) in ids.iter().zip(&new) {
        let (layer, guid) = (s.model.project_layers.members.get(&s.model.guid(*old)).copied(), s.model.guid(*id));
        if let Some(layer) = layer {
            s.model_mut().project_layers.members.insert(guid, layer);
        }
    }
    if !keep {
        delete(s, &json!({"ids": ids}))?;
    }
    Ok(json!({"ids": new}))
}

/// Element `id` as a morph: its solids joined into one body, in the materials they show.
fn converted(m: &Model, id: Id) -> Result<Morph, String> {
    let who = m.shown(id);
    let e = m.elements.get(id).ok_or_else(|| format!("no element {who}"))?;
    if matches!(e, Element::Morph(_)) {
        return Err(format!("{who} is a morph already"));
    }
    let level = m.level_of(e).or_else(|| m.levels().first().map(|(id, _)| m.guid(*id)));
    let level = level.ok_or_else(|| format!("{who} stands on no level"))?;
    let solids = crate::view3d::solids_in(m, &[(id, e)], None);
    let solids: Vec<&Solid> = solids.iter().filter(|s| s.owner() == id).collect();
    if solids.is_empty() {
        return Err(format!("{who}, a {}, has no body to make a morph of", e.category()));
    }
    let corners = solids.iter().flat_map(|s| s.corners());
    let low = corners.fold([f64::MAX; 3], |lo: P3, p| std::array::from_fn(|k| lo[k].min(p[k])));
    let mut shown: BTreeMap<String, f64> = BTreeMap::new();
    let mut bodies: Vec<Polyhedron> = Vec::new();
    for solid in solids {
        let mut tris = Vec::new();
        solid.tris(&mut tris);
        let finish = tris.first().and_then(|t| crate::view3d::finish_of(m, t.tex)).map(String::from);
        let own: Vec<[P3; 3]> = tris.iter().map(|t| t.p.map(|p| crate::view3d::sub(p, low))).collect();
        let mut body = Polyhedron::of_triangles(&own, &[], &[]).map_err(|e| format!("{who}: {e}"))?;
        body.smooth(20.);
        body.faces.iter_mut().for_each(|f| f.finish.clone_from(&finish));
        *shown.entry(finish.unwrap_or_default()).or_default() += body.area();
        bodies.push(body);
    }
    // Pieces that touch are one solid; what can't be joined stands beside it, as it was.
    let mut joined: Option<Polyhedron> = None;
    let mut loose: Vec<Polyhedron> = Vec::new();
    let few = bodies.len() <= MAX_JOINED;
    for body in bodies {
        let with = joined.as_ref().filter(|_| few).and_then(|a| a.combined(&body, Operation::Union).ok());
        match (with, joined.is_some()) {
            (Some(both), _) => joined = Some(both),
            (None, false) => joined = Some(body),
            (None, true) => loose.push(body),
        }
    }
    let mut body = joined.unwrap_or_default();
    loose.iter().for_each(|other| body.add(other));
    let most = shown.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|(f, _)| f).unwrap_or_default();
    // The finish most of it shows is the morph's; a face says one only where it differs.
    let common = Some(most.clone()).filter(|f| !f.is_empty());
    body.faces.iter_mut().filter(|f| f.finish == common || f.finish.is_none()).for_each(|f| f.finish = None);
    let material = made_of(m, e).unwrap_or_else(|| most.clone());
    let mut morph =
        Morph { level, offset: low[2] - m.elevation(level), at: P2(low[0], low[1]), body: body.into(), material, ..Morph::default() };
    if morph.finish(m, None) != most {
        morph.surface = common;
    }
    morph.params = e.params().cloned().unwrap_or_default().into_iter().filter(|(k, _)| m.parameters.contains_key(k)).collect();
    morph.check(&who.to_string())?;
    Ok(morph)
}

/// The building material element `e` is of: its type's structure layer's, or its section's.
fn made_of(m: &Model, e: &Element) -> Option<String> {
    let name = m.run_type(e).map(|t| t.material.clone()).or_else(|| m.column_type(e).map(|t| t.material.clone())).or_else(|| {
        let v = serde_json::to_value(e).ok()?;
        let layers = m.type_layers(e.category(), v.get("type")?.as_str()?);
        let named = || layers.iter().filter(|l| !l.material.is_empty());
        let own = named().find(|l| l.function == crate::model::Function::Structure).or_else(|| named().next());
        own.map(|l| l.material.clone())
    });
    name.filter(|n| !n.is_empty())
}

/// The actions of [`edit_morph`].
pub const MORPH_ACTIONS: [&str; 19] = [
    "push", "tube", "bulge", "offset", "divide", "finish", "move", "add_node", "curve", "fillet", "edges", "smooth", "stretch", "remove",
    "cover", "solidify", "merge", "combine", "replace",
];

pub(super) fn edit_morph(s: &mut Session, p: &Value) -> R {
    let c = "edit_morph";
    let (id, new, gone, extra) = trial(c, &s.model, p)?;
    s.model_mut().elements.insert(id, Element::Morph(new));
    if !gone.is_empty() {
        delete(s, &json!({"ids": gone}))?;
    }
    let mut out = said(s, id)?;
    if let Some(o) = out.as_object_mut() {
        o.extend(extra);
    }
    Ok(out)
}

/// The morph `edit_morph` would make of the one it is given, for a front end to show before the command is run.
pub fn morph_edited(m: &Model, p: &Value) -> Result<Morph, String> {
    trial("edit_morph", m, p).map(|(_, morph, ..)| morph)
}

/// The morph edited, what it is made of, the elements it takes in, and what the command says besides.
type Trial = (Id, Morph, Vec<Id>, Map<String, Value>);

fn trial(c: &str, m: &Model, p: &Value) -> Result<Trial, String> {
    let id = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, the morph to edit, is required"))?;
    let id = m.elements.id(id).ok_or_else(|| bad(c, "no such element"))?;
    let mut new = m.morph(id).cloned().ok_or_else(|| bad(c, format!("{} isn't a morph", m.shown(id))))?;
    refuse_pinned(c, m, &[id], "change")?;
    let action = choice(c, p, "action", &MORPH_ACTIONS, "")?;
    let mut gone: Vec<Id> = Vec::new();
    let mut extra = Map::new();
    let edited = edited(c, m, p, action, &new, &mut gone, &mut extra)?;
    if edited.faces.is_empty() {
        return Err(bad(c, "nothing would be left of it: delete the morph instead"));
    }
    new.body = edited.into();
    new.check(&m.shown(id).to_string())?;
    Ok((id, new, gone, extra))
}

/// The body of `morph` with `action` done to it as `p` says, in the model's coordinates; `gone` the elements it takes in.
fn edited(
    c: &str,
    m: &Model,
    p: &Value,
    action: &str,
    morph: &Morph,
    gone: &mut Vec<Id>,
    extra: &mut Map<String, Value>,
) -> Result<Polyhedron, String> {
    let keys: &[&str] = match action {
        "push" | "offset" => &["face", "by"],
        "tube" => &["face", "path"],
        "bulge" => &["face", "by", "segments"],
        "divide" => &["face", "line", "closed"],
        "finish" => &["faces", "material"],
        "move" => &["faces", "edges", "points", "by"],
        "add_node" => &["edge", "at"],
        "curve" => &["edge", "at", "segments"],
        "fillet" => &["edges", "by", "segments"],
        "edges" => &["edges", "kind"],
        "smooth" => &["angle"],
        "stretch" => &["at", "scale"],
        "remove" => &["faces", "points"],
        "combine" => &["with", "operation", "keep"],
        "replace" => &["body"],
        _ => &[],
    };
    let known: Vec<&str> = ["id", "action"].into_iter().chain(keys.iter().copied()).collect();
    only(c, p, &known)?;
    let mut body = Polyhedron::clone(&morph.body);
    let local = |q: P3| morph.local(m, q);
    let zero = local([0.; 3]);
    // A way, not a place.
    let turned = |q: P3| crate::view3d::sub(local(q), zero);
    let place = |key: &str| point3_req(c, p, key).map(local);
    let by = || num(c, p, "by")?.ok_or_else(|| bad(c, "`by`, how far, mm, is required"));
    let face = || {
        let face = p.get("face").and_then(Value::as_u64).ok_or_else(|| bad(c, "`face`, its number in `morph_body`, is required"))?;
        Ok::<usize, String>(usize::try_from(face).unwrap_or(usize::MAX))
    };
    let numbers = |key: &str| -> Result<Vec<u32>, String> {
        let Some(list) = p.get(key).filter(|v| !v.is_null()) else { return Ok(Vec::new()) };
        let list = list.as_array().ok_or_else(|| bad(c, format!("`{key}` is a list of numbers from `morph_body`")))?;
        let number = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| bad(c, format!("`{key}`: {v} is no number")));
        list.iter().map(number).collect()
    };
    let pair = |v: &Value| -> Result<[u32; 2], String> {
        let ends: Option<Vec<u32>> = v.as_array().and_then(|a| a.iter().map(|n| n.as_u64().and_then(|n| u32::try_from(n).ok())).collect());
        ends.and_then(|e| <[u32; 2]>::try_from(e).ok()).ok_or_else(|| bad(c, format!("an edge is the two points it joins, not {v}")))
    };
    let pairs = || -> Result<Option<Vec<[u32; 2]>>, String> {
        let Some(list) = p.get("edges").filter(|v| !v.is_null()) else { return Ok(None) };
        let list = list.as_array().ok_or_else(|| bad(c, "`edges` is a list of edges, each the two points it joins"))?;
        list.iter().map(pair).collect::<Result<Vec<_>, _>>().map(Some)
    };
    let edge = || pair(p.get("edge").ok_or_else(|| bad(c, "`edge`, the two points it joins, is required"))?);
    let line = |key: &str| points3(c, p, key).map(|l| l.into_iter().map(local).collect::<Vec<P3>>());
    let done = |r: Result<(), String>| r.map_err(|e| bad(c, e));
    match action {
        "push" => done(body.push(face()?, by()?))?,
        "tube" => done(body.sweep(face()?, &line("path")?))?,
        "bulge" => done(body.bulge(face()?, by()?, segments(c, p, 6)?))?,
        "offset" => done(body.offset(face()?, by()?))?,
        "divide" => done(body.divide(face()?, &line("line")?, flag(c, p, "closed")?))?,
        "finish" => {
            let finish = string(c, p, "material")?.filter(|f| !f.is_empty());
            if let Some(name) = finish.as_ref().filter(|f| !m.materials.contains_key(*f)) {
                return Err(bad(c, format!("there is no material `{name}`; add it with `material`")));
            }
            for i in numbers("faces")? {
                let faces = body.faces.len();
                let f = body.faces.get_mut(i as usize).ok_or_else(|| bad(c, format!("no face {i}: it has {faces}")))?;
                f.finish.clone_from(&finish);
            }
        }
        "move" => {
            let mut moved = numbers("points")?;
            for i in numbers("faces")? {
                let f = body.faces.get(i as usize).ok_or_else(|| bad(c, format!("no face {i}: it has {}", body.faces.len())))?;
                moved.extend(f.rings().flatten());
            }
            moved.extend(pairs()?.into_iter().flatten().flatten());
            if moved.is_empty() {
                return Err(bad(c, "say what moves: `faces`, `edges` or `points`"));
            }
            moved.sort_unstable();
            moved.dedup();
            done(body.shift(&moved, turned(point3_req(c, p, "by")?)))?;
        }
        "add_node" => {
            let [a, b] = edge()?;
            let at = body.insert(a, b, place("at")?).map_err(|e| bad(c, e))?;
            extra.insert("point".into(), json!(at));
        }
        "curve" => {
            let [a, b] = edge()?;
            done(body.curve(a, b, place("at")?, segments(c, p, 12)?))?;
        }
        "fillet" => {
            let edges = match pairs()? {
                Some(edges) => edges,
                None => body.joins().into_keys().collect(),
            };
            done(body.fillet(&edges, by()?, segments(c, p, 8)?))?;
        }
        "edges" => {
            let kind = match choice(c, p, "kind", &["hard", "soft", "hidden"], "")? {
                "soft" => EdgeKind::Soft,
                "hidden" => EdgeKind::Hidden,
                _ => EdgeKind::Hard,
            };
            done(body.show(pairs()?.as_deref(), kind))?;
        }
        "smooth" => {
            let angle = angle_param(c, p, "angle")?.unwrap_or(20.);
            if !(0. ..=180.).contains(&angle) {
                return Err(bad(c, format!("`angle` is between 0 and 180 degrees, not {angle}")));
            }
            body.smooth(angle);
        }
        "stretch" => {
            let about = place("at")?;
            let by = p.get("scale").and_then(point3).filter(|s| s.iter().all(|v| (1e-3..=1e3).contains(v)));
            let by = by.ok_or_else(|| bad(c, "`scale` is how many times [x, y, z] it grows along its own axes, 0.001 to 1000 each"))?;
            body = body.moved(|q| std::array::from_fn(|k| about[k] + (q[k] - about[k]) * by[k]), false);
        }
        "remove" => {
            let faces: Vec<usize> = numbers("faces")?.into_iter().map(|i| i as usize).collect();
            let mut points = numbers("points")?;
            if faces.is_empty() && points.is_empty() {
                return Err(bad(c, "say what goes: `faces` or `points`"));
            }
            // The last first, so the numbers of the rest stay.
            points.sort_unstable_by(|a, b| b.cmp(a));
            points.dedup();
            for q in points {
                done(body.remove_point(q))?;
            }
            if !faces.is_empty() {
                done(body.remove_faces(&faces))?;
            }
        }
        "cover" => {
            let made = body.cap().map_err(|e| bad(c, e))?;
            extra.insert("covered".into(), json!(made));
        }
        "solidify" => {
            let (turned, added) = body.solidify().map_err(|e| bad(c, e))?;
            extra.insert("turned".into(), json!(turned));
            extra.insert("covered".into(), json!(added));
        }
        "merge" => body.merge(),
        "combine" => {
            let operation = match choice(c, p, "operation", &["union", "subtract", "intersect"], "union")? {
                "subtract" => Operation::Subtract,
                "intersect" => Operation::Intersect,
                _ => Operation::Union,
            };
            let with = p.get("with").and_then(Value::as_array).filter(|l| !l.is_empty() && l.len() <= MAX_JOINED);
            let with = with.ok_or_else(|| bad(c, format!("`with` names 1 to {MAX_JOINED} other elements")))?;
            for q in with {
                let id = element_id(c, m, q)?;
                let other = match m.morph(id) {
                    Some(other) => other.clone(),
                    None => converted(m, id).map_err(|e| bad(c, e))?,
                };
                if std::ptr::eq(&*other.body, &*morph.body) {
                    return Err(bad(c, "a morph isn't combined with itself"));
                }
                // The other's body in this one's axes, each face in what it shows where that is something else.
                let (own, base) = (morph.finish(m, None), other.frame(m));
                let mut shape = other.cut_body(m).moved(|q| local(base.place(q)), false);
                for f in &mut shape.faces {
                    let shown = other.finish(m, f.finish.as_deref()).to_string();
                    f.finish = (shown != own && !shown.is_empty()).then_some(shown);
                }
                body = body.combined(&shape, operation).map_err(|e| bad(c, e))?;
                gone.push(id);
            }
            if flag(c, p, "keep")? {
                gone.clear();
            }
        }
        "replace" => body = serde_json::from_value(p["body"].clone()).map_err(|e| bad(c, format!("`body`: {e}")))?,
        _ => return Err(bad(c, format!("`action` is one of {}", MORPH_ACTIONS.join(", ")))),
    }
    Ok(body)
}

/// A morph's faces, edges and points, numbered as `edit_morph` takes them, in the model's coordinates.
pub(super) fn morph_body(s: &mut Session, p: &Value) -> R {
    let c = "morph_body";
    only(c, p, &["id"])?;
    let m = &s.model;
    let id = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, a morph, is required"))?;
    let id = m.elements.id(id).ok_or_else(|| bad(c, "no such element"))?;
    let morph = m.morph(id).ok_or_else(|| bad(c, format!("{} isn't a morph", m.shown(id))))?;
    let placed = morph.frame(m);
    let (body, kinds) = (&morph.body, morph.body.kinds());
    let round = |p: P3| p.map(hundredth);
    let faces: Vec<Value> = body
        .faces
        .iter()
        .enumerate()
        .map(|(i, f): (usize, &Face)| {
            json!({"points": f.ring, "holes": f.holes, "area_m2": m2(body.face_area(i)), "finish": morph.finish(m, f.finish.as_deref()),
                   "normal": crate::view3d::sub(placed.place(body.normal(i)), placed.origin).map(|v| (v * 1e4).round() / 1e4)})
        })
        .collect();
    let edges: Vec<Value> = body
        .joins()
        .into_iter()
        .map(|(ends, of)| json!({"points": ends, "faces": of, "kind": kinds.get(&ends).copied().unwrap_or(EdgeKind::Hard)}))
        .collect();
    let points: Vec<P3> = body.points.iter().map(|q| round(placed.place(*q))).collect();
    Ok(json!({"id": id, "solid": body.closed(), "points": points, "faces": faces, "edges": edges}))
}
