//! Stairs, ramps and railings, and the stair calculator.

use super::*;

/// `landings` [{at, turn?}, …], or none.
pub(super) fn landings_param(c: &str, p: &Value) -> Result<Vec<Landing>, String> {
    match p.get("landings") {
        v if absent(v) => Ok(Vec::new()),
        Some(v @ Value::Array(a)) if a.len() <= 100 => serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`landings`: {e}"))),
        Some(_) => Err(bad(c, "`landings` is a list of at most 100 landings [{at, turn?}, …]")),
        None => Ok(Vec::new()),
    }
}

pub(super) fn stair(s: &mut Session, p: &Value) -> R {
    let c = "stair";
    let m = &s.model;
    // Drawn by hand, it starts where its first riser is and goes toward its second.
    let sketch: Vec<crate::model::SketchStep> = match p.get("sketch") {
        v if absent(v) => Vec::new(),
        Some(v @ Value::Array(a)) if a.len() <= 1000 => serde_json::from_value(v.clone())
            .map_err(|e| bad(c, format!("`sketch` is [{{riser: [[x,y],[x,y]], outline?: [[x,y],…]}}, …]: {e}")))?,
        _ => return Err(bad(c, "`sketch` is a list of at most 1000 steps [{riser: [[x,y],[x,y]], outline?}, …]")),
    };
    let (start, angle) = match sketch.as_slice() {
        [a, b, ..] => {
            let way = b.mid() - a.mid();
            (micron(a.mid()), degrees(way.1.atan2(way.0).to_degrees()))
        }
        _ => {
            let start = point_req(c, p, "start")?;
            (start, climb(c, p, start)?)
        }
    };
    // Drawn along a path, it climbs the way its first segment goes.
    let path: Vec<crate::model::PathSeg> = match p.get("path") {
        v if absent(v) => Vec::new(),
        Some(v @ Value::Array(a)) if a.len() <= 200 => serde_json::from_value(v.clone())
            .map_err(|e| bad(c, format!("`path` is [{{to: [x,y], landing?, arc?, winders?, width?}}, …]: {e}")))?,
        _ => return Err(bad(c, "`path` is a list of at most 200 segments [{to: [x,y], landing?, arc?, winders?}, …]")),
    };
    let angle = match path.first() {
        Some(first) if first.to.dist(start) > 1e-6 => degrees((first.to - start).1.atan2((first.to - start).0).to_degrees()),
        _ => angle,
    };
    let level = level_param(c, m, p, "level")?;
    let (top_level, height) = top_param(c, m, p, level)?;
    let dim = |key: &str, default: f64| num(c, p, key).map(|v| v.unwrap_or(default));
    let auto = p.get("landings").and_then(Value::as_str) == Some("auto");
    let mut st = Stair {
        type_name: string(c, p, "type")?.unwrap_or_default(),
        params: Default::default(),
        level,
        top_level,
        height,
        start,
        angle,
        width: dim("width", STAIR_WIDTH)?,
        riser: dim("riser", m.stair_rules().riser)?,
        tread: dim("tread", m.stair_rules().going)?,
        landings: if auto { Vec::new() } else { landings_param(c, p)? },
        base_offset: dim("base_offset", 0.0)?,
        top_offset: dim("top_offset", 0.0)?,
        lock_going: match p.get("lock_going") {
            v if absent(v) => true,
            _ => flag(c, p, "lock_going")?,
        },
        unsketched: None,
        line: match p.get("line") {
            v if absent(v) => Default::default(),
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|_| bad(c, "`line` is \"left\", \"centre\" or \"right\": the line `start` is on"))?,
            None => Default::default(),
        },
        offset: dim("offset", 0.0)?,
        multistorey: flag(c, p, "multistorey")?,
        edges: match p.get("edges") {
            v if absent(v) => Vec::new(),
            Some(v) => serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`edges` is [{{landing, normal, by}}, …]: {e}")))?,
            None => Vec::new(),
        },
        path,
        sketch,
        spiral: match p.get("spiral") {
            v if absent(v) => None,
            Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`spiral` is {{radius, sweep?}}: {e}")))?),
            None => None,
        },
    };
    if auto {
        let (n, each, _) = m.flight(&st);
        let length = m.stair_rules().landing_length_for(st.width, each, st.tread);
        st.landings = m.stair_rules().landings(n, each).into_iter().map(|l| Landing { length, ..l }).collect();
    }
    let (n, _, length) = m.flight(&st);
    let level = st.level;
    let id = s.model_mut().insert(Element::Stair(st));
    let railings = sides(c, s, p, id, level)?;
    Ok(json!({"id": id, "risers": n, "length": length, "railings": railings}))
}

/// With `railings`, a railing of the default type down each side of stair or ramp `id`: their ids.
pub(super) fn sides(c: &str, s: &mut Session, p: &Value, id: Id, level: Guid) -> Result<Vec<Id>, String> {
    if !flag(c, p, "railings")? {
        return Ok(Vec::new());
    }
    let type_name = s.model.default_type("railing").map(String::from).ok_or_else(|| bad(c, "the model has no railing types"))?;
    let m = s.model_mut();
    let host = m.guid(id);
    let railing = |side| Railing {
        node_offsets: Vec::new(),
        params: Default::default(),
        type_name: type_name.clone(),
        level,
        path: Vec::new(),
        base_offset: 0.0,
        host: Some(host),
        side: Some(side),
        hosts: Vec::new(),
        flip: false,
        parts: Vec::new(),
    };
    Ok([Side::Left, Side::Right].into_iter().map(|side| m.insert(Element::Railing(railing(side)))).collect())
}

pub(super) fn ramp(s: &mut Session, p: &Value) -> R {
    let c = "ramp";
    let m = &s.model;
    // What a new ramp starts with: the project's code's.
    let new_ramp = m.rules::<crate::codes::checks::RampRules>();
    let path: Vec<crate::model::RampSeg> = match p.get("path") {
        v if absent(v) => Vec::new(),
        Some(v @ Value::Array(a)) if a.len() <= 200 => {
            serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`path` is [{{to: [x,y], landing?, arc?, slope?}}, …]: {e}")))?
        }
        _ => return Err(bad(c, "`path` is a list of at most 200 segments [{to: [x,y], landing?, arc?, slope?}, …]")),
    };
    let mut sketch = sketch_param(c, p, "sketch", &[])?.unwrap_or_default();
    match p.get("runs") {
        v if absent(v) => {}
        Some(v @ Value::Array(a)) if a.len() <= 200 => {
            let runs: Vec<[P2; 2]> = serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`runs` is [[[x,y],[x,y]], …]: {e}")))?;
            sketch
                .extend(runs.into_iter().map(|[a, b]| SketchLine { style: Some(crate::model::RAMP_RUN.into()), ..SketchLine::new(a, b) }));
        }
        _ => return Err(bad(c, "`runs` is a list of at most 200 lines [[[x,y],[x,y]], …]")),
    }
    // A sketched one's foot is the middle of its start line.
    let first_run = sketch.iter().find(|l| l.style.as_deref() == Some(crate::model::RAMP_RUN)).map(|l| l.middle());
    let start = match (first_run, point_opt(c, p, "start")?) {
        (_, Some(s)) => s,
        (Some(s), None) => micron(s),
        (None, None) => point_req(c, p, "start")?,
    };
    let angle = match path.first() {
        Some(first) if first.to.dist(start) > 1e-6 => degrees((first.to - start).1.atan2((first.to - start).0).to_degrees()),
        _ => climb(c, p, start)?,
    };
    let level = level_param(c, m, p, "level")?;
    let (mut top_level, mut height) = top_param(c, m, p, level)?;
    let type_name = match string(c, p, "type")? {
        Some(t) => t,
        None => m.default_type("ramp").map(String::from).unwrap_or_default(),
    };
    let mut r = Ramp {
        type_name,
        line: match p.get("line") {
            v if absent(v) => Default::default(),
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|_| bad(c, "`line` is \"left\", \"centre\" or \"right\": the line `path` is drawn along"))?,
            None => Default::default(),
        },
        params: Default::default(),
        level,
        top_level,
        height,
        start,
        angle,
        width: num(c, p, "width")?.unwrap_or(new_ramp.width),
        slope: num(c, p, "slope")?.unwrap_or(new_ramp.slope),
        landings: landings_param(c, p)?,
        path,
        sketch,
        flipped: flag(c, p, "flipped")?,
    };
    // Drawn along a line, it climbs as high as its flights rise: to its top level when they reach it, else that high.
    if !r.path.is_empty() {
        let rise = crate::ramps::path_rise(&r);
        let (bottom, top) = m.span(level, 0.0, top_level, height);
        if (top - bottom - rise).abs() > 1.0 {
            (top_level, height) = (None, (rise * 1000.0).round() / 1000.0);
        }
        (r.top_level, r.height) = (top_level, height);
    }
    let length: f64 = stairs::ramp(m, &r).runs.iter().map(|r| r.length).sum();
    let level = r.level;
    let id = s.model_mut().insert(Element::Ramp(r));
    let railings = sides(c, s, p, id, level)?;
    Ok(json!({"id": id, "length": hundredth(length), "railings": railings}))
}

pub(super) fn railing(s: &mut Session, p: &Value) -> R {
    let c = "railing";
    let m = &s.model;
    let type_name = type_param(c, p, m, "railing")?;
    let base = |level, path, host, side| Railing {
        node_offsets: Vec::new(),
        params: Default::default(),
        type_name: type_name.clone(),
        level,
        path,
        base_offset: 0.0,
        host,
        side,
        hosts: Vec::new(),
        flip: false,
        parts: Vec::new(),
    };
    let made: Vec<Railing> = match id_opt(c, p, "host")? {
        // Along a stair's or a ramp's sides.
        Some(_) if p.get("node_offsets").is_some() => return Err(bad(c, "node_offsets requires an unhosted path")),
        Some(host) => {
            let level = m.elements.get(host).and_then(|e| m.level_of(e)).ok_or_else(|| bad(c, format!("no stair or ramp {host}")))?;
            let sides = match string(c, p, "side")?.as_deref() {
                None => vec![Side::Left, Side::Right],
                Some("left") => vec![Side::Left],
                Some("right") => vec![Side::Right],
                Some(other) => return Err(bad(c, format!("`side` is left or right, going up, not `{other}`"))),
            };
            sides.into_iter().map(|side| base(level, Vec::new(), Some(host), Some(side))).collect()
        }
        None => {
            let mut r = base(level_param(c, m, p, "level")?, points(c, p, "path")?, None, None);
            r.base_offset = num(c, p, "base_offset")?.unwrap_or(0.0);
            if let Some(a) = p.get("node_offsets") {
                r.node_offsets = serde_json::from_value(a.clone()).map_err(|_| bad(c, "node_offsets must be a list of heights in mm"))?;
            }
            if let Some(Value::Array(a)) = p.get("hosts") {
                r.hosts = a.iter().take(MAX_POINTS + 1).map(|v| element_id(c, m, v).map(|id| m.guid(id))).collect::<Result<_, _>>()?;
            }
            vec![r]
        }
    };
    let m = s.model_mut();
    let ids: Vec<Id> = made.into_iter().map(|r| m.insert(Element::Railing(r))).collect();
    Ok(json!({"ids": ids}))
}

pub(super) fn railing_hosts(s: &mut Session, p: &Value) -> R {
    let c = "railing_hosts";
    let m = &s.model;
    let id = ids_param(c, m, p)?.into_iter().next().ok_or_else(|| bad(c, "`id` is required"))?;
    let Some(Element::Railing(rl)) = m.elements.get(id) else { return Err(bad(c, format!("{id} isn't a railing"))) };
    let mut rl = rl.clone();
    let list = |key: &str| -> Result<Vec<Guid>, String> {
        match p.get(key) {
            v if absent(v) => Ok(Vec::new()),
            Some(Value::Array(a)) if a.len() <= MAX_POINTS => a.iter().map(|v| element_id(c, m, v).map(|id| m.guid(id))).collect(),
            Some(v) => Err(bad(c, format!("`{key}` is a list of up to {MAX_POINTS} element ids, not {v}"))),
            None => Ok(Vec::new()),
        }
    };
    let (add, remove) = (list("add")?, list("remove")?);
    if rl.host.is_some_and(|h| remove.contains(&h)) {
        // Its line stays where it is, as a path; it stops following that stair or ramp.
        rl.path = stairs::railing(m, &rl).into_iter().map(|(p, _)| p).collect();
        rl.host = None;
        rl.side = None;
    }
    rl.hosts.retain(|h| !remove.contains(h));
    for g in add {
        if let Some(e) = m.elements.get(g)
            && !matches!(
                e,
                Element::Stair(_)
                    | Element::Ramp(_)
                    | Element::Floor(_)
                    | Element::Roof(_)
                    | Element::Shell(_)
                    | Element::Morph(_)
                    | Element::Toposolid(_)
            )
        {
            return Err(bad(
                c,
                format!(
                    "{} is a {}; a railing follows stairs, ramps, floors, roofs, shells, morphs and toposolids",
                    m.shown(g),
                    e.category()
                ),
            ));
        }
        if rl.host != Some(g) && !rl.hosts.contains(&g) {
            rl.hosts.push(g);
        }
    }
    let hosts: Vec<Id> = crate::railings::hosts(&rl).into_iter().filter_map(|g| m.elements.id(g)).collect();
    s.model_mut().elements.insert(id, Element::Railing(rl));
    Ok(json!({"hosts": hosts}))
}

pub(super) fn railing_part(s: &mut Session, p: &Value) -> R {
    let c = "railing_part";
    let m = &s.model;
    let id = ids_param(c, m, p)?.into_iter().next().ok_or_else(|| bad(c, "`id` is required"))?;
    let Some(Element::Railing(rl)) = m.elements.get(id) else { return Err(bad(c, format!("{id} isn't a railing"))) };
    let mut rl = rl.clone();
    let made = crate::railings::made(m, &rl);
    let at = |v: &Value| -> Result<crate::model::PartAt, String> {
        serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("a part is {{kind: rail|post|baluster|panel, name?, index}}: {e}")))
    };
    let mut targets: Vec<crate::model::PartAt> = Vec::new();
    if let Some(v) = p.get("part").filter(|v| !v.is_null()) {
        targets.push(at(v)?);
    }
    match p.get("parts") {
        v if absent(v) => {}
        Some(Value::Array(a)) if a.len() <= crate::railings::MAX_EDITS => {
            for v in a {
                targets.push(at(v)?);
            }
        }
        Some(v) => return Err(bad(c, format!("`parts` is a list of up to {} parts, not {v}", crate::railings::MAX_EDITS))),
        None => {}
    }
    for t in &targets {
        if !made.iter().any(|x| x.at == *t) && !rl.parts.iter().any(|x| x.at == *t) {
            return Err(bad(c, format!("railing {id} has no {}", crate::railings::named(t))));
        }
    }
    let reset = flag(c, p, "reset")?;
    let exclude = optional_flag(c, p, "exclude")?;
    let height = match p.get("height") {
        Some(Value::Null) => Some(None),
        _ => num(c, p, "height")?.map(Some),
    };
    let material = match p.get("material") {
        Some(Value::Null) => Some(None),
        Some(Value::String(x)) if x.is_empty() => Some(None),
        _ => string(c, p, "material")?.map(Some),
    };
    let params: Option<serde_json::Map<String, Value>> = match p.get("params") {
        v if absent(v) => None,
        Some(Value::Object(o)) => Some(o.clone()),
        Some(v) => return Err(bad(c, format!("`params` is {{name: value, …}} (null takes one off), not {v}"))),
        None => None,
    };
    let (start, end) = (num(c, p, "extend_start")?, num(c, p, "extend_end")?);
    for t in targets {
        let k = match rl.parts.iter().position(|x| x.at == t) {
            Some(k) => k,
            None => {
                rl.parts.push(crate::model::RailingPartEdit { at: t.clone(), ..Default::default() });
                rl.parts.len() - 1
            }
        };
        let Some(e) = rl.parts.get_mut(k) else { continue };
        if reset {
            *e = crate::model::RailingPartEdit { id: e.id, guid: e.guid, at: t, ..Default::default() };
        }
        if let Some(x) = exclude {
            e.excluded = x;
        }
        if let Some(h) = height {
            e.height = h;
        }
        if let Some(mat) = &material {
            e.material.clone_from(mat);
        }
        if let Some(x) = start {
            e.extend_start = x;
        }
        if let Some(x) = end {
            e.extend_end = x;
        }
        for (k, v) in params.iter().flatten() {
            if v.is_null() {
                e.params.remove(k);
            } else {
                e.params.insert(k.clone(), v.clone());
            }
        }
    }
    rl.parts.retain(|e| !e.is_empty());
    let listed = railing_parts_listed(&made, &rl);
    s.model_mut().elements.insert(id, Element::Railing(rl));
    Ok(json!({"parts": listed}))
}

/// Every part a railing's type makes (`made`), as `railing_part` lists it: which it is, its category and IFC class, its
/// material, and what the railing changes of it.
pub(super) fn railing_parts_listed(made: &[crate::railings::Part], rl: &crate::model::Railing) -> Vec<Value> {
    let mut seen = std::collections::BTreeSet::new();
    made.iter()
        .filter(|x| seen.insert(x.at.clone()))
        .map(|x| {
            let e = rl.parts.iter().find(|e| e.at == x.at);
            let (class, kind, user) = crate::railings::ifc_class(x.at.kind);
            let mut v = json!({
                "kind": x.at.kind, "name": x.at.name, "index": x.at.index, "category": x.at.kind.category(),
                "ifc": format!("{class}.{}", user.unwrap_or(kind)),
                "material": e.and_then(|e| e.material.clone()).unwrap_or_else(|| x.material.clone()),
                "excluded": e.is_some_and(|e| e.excluded),
            });
            if let Some(e) = e {
                if let Some(h) = e.height {
                    v["height"] = json!(h);
                }
                if e.extend_start != 0.0 {
                    v["extend_start"] = json!(e.extend_start);
                }
                if e.extend_end != 0.0 {
                    v["extend_end"] = json!(e.extend_end);
                }
                if !e.params.is_empty() {
                    v["params"] = json!(e.params);
                }
            }
            v
        })
        .collect()
}

/// `stair_sketch`: a stair made by its runs and turns becomes one drawn by hand, every riser a line of its own.
pub(super) fn stair_sketch(s: &mut Session, p: &Value) -> R {
    let c = "stair_sketch";
    only(c, p, &["id", "back"])?;
    let m = &s.model;
    let id = id_opt(c, p, "id")?.and_then(|g| m.elements.id(g)).ok_or_else(|| bad(c, "`id`, a stair, is required"))?;
    let Some(Element::Stair(st)) = m.elements.get(id) else { return Err(bad(c, format!("{id} is not a stair"))) };
    // Back: the stair it was before it was converted.
    if flag(c, p, "back")? {
        let Some(was) = st.unsketched.clone() else {
            return Err(bad(c, format!("stair {id} wasn't converted from a stair laid out, so there is nothing to go back to")));
        };
        let mut made = st.clone();
        made.sketch.clear();
        made.unsketched = None;
        let crate::model::Unsketched { start, angle, landings, path, spiral, line, offset } = *was;
        (made.start, made.angle, made.landings, made.path, made.spiral, made.line, made.offset) =
            (start, angle, landings, path, spiral, line, offset);
        if let Some(Element::Stair(old)) = s.model_mut().elements.get_mut(id) {
            *old = made;
        }
        return Ok(json!({"id": id, "back": true}));
    }
    if !st.sketch.is_empty() {
        return Err(bad(c, format!("stair {id} is drawn by hand already")));
    }
    let Some(steps) = stairs::as_sketch(m, st) else {
        return Err(bad(
            c,
            format!("stair {id} can't be made a sketch yet: one round an arc, or with a landing at its foot, isn't converted"),
        ));
    };
    let mut made = st.clone();
    made.unsketched = Some(Box::new(crate::model::Unsketched {
        start: st.start,
        angle: st.angle,
        landings: st.landings.clone(),
        path: st.path.clone(),
        spiral: st.spiral,
        line: st.line,
        offset: st.offset,
    }));
    made.spiral = None;
    made.sketch = steps
        .into_iter()
        .map(|s| crate::model::SketchStep { riser: s.riser.map(micron), outline: s.outline.into_iter().map(micron).collect() })
        .collect();
    made.landings.clear();
    made.path.clear();
    (made.line, made.offset) = (Default::default(), 0.0);
    if let [a, b, ..] = made.sketch.as_slice() {
        let way = b.mid() - a.mid();
        (made.start, made.angle) = (micron(a.mid()), degrees(way.1.atan2(way.0).to_degrees()));
    }
    let risers = made.sketch.len();
    if let Some(Element::Stair(old)) = s.model_mut().elements.get_mut(id) {
        *old = made;
    }
    Ok(json!({"id": id, "risers": risers}))
}

/// `stair_opening`: the floors over a stair cut open where they leave less than the headroom.
pub(super) fn stair_opening(s: &mut Session, p: &Value) -> R {
    let c = "stair_opening";
    only(c, p, &["id", "headroom", "margin"])?;
    let m = &s.model;
    let id = id_opt(c, p, "id")?.and_then(|g| m.elements.id(g)).ok_or_else(|| bad(c, "`id`, a stair, is required"))?;
    let Some(Element::Stair(st)) = m.elements.get(id) else { return Err(bad(c, format!("{id} is not a stair"))) };
    // How far the opening reaches past the steps under it, all round.
    let margin = match num(c, p, "margin")? {
        Some(x) if (0.0..=2000.0).contains(&x) => x,
        Some(x) => return Err(bad(c, format!("`margin` is 0 to 2000 mm, not {x}"))),
        None => 0.0,
    };
    let least = match num(c, p, "headroom")? {
        Some(h) if (0.0..=10_000.0).contains(&h) => h,
        Some(h) => return Err(bad(c, format!("`headroom` is 0 to 10000 mm, not {h}"))),
        None => m.stair_rules().headroom,
    };
    let mut made: Vec<Shaft> = Vec::new();
    let mut floors = Vec::new();
    for (floor, _, rings) in stairs::headroom(m, st, least) {
        let Some(Element::Floor(f)) = m.elements.get(floor) else { continue };
        let thickness = m.types.floor.get(&f.type_name).map_or(0.0, |t| t.thickness);
        floors.push(floor);
        // Through the floor alone: from just under it to just over it.
        made.extend(stairs::united(&rings).into_iter().map(|mut boundary| {
            if geom::area(&boundary) < 0.0 {
                boundary.reverse();
            }
            if margin > 0.0 {
                boundary = geom::grow(&boundary, margin);
            }
            let boundary = boundary.into_iter().map(micron).collect();
            Shaft {
                level: f.level,
                boundary,
                openings: Vec::new(),
                top_level: None,
                height: thickness + 2.0,
                base_offset: f.offset - thickness - 1.0,
                sketch: Vec::new(),
            }
        }));
    }
    let m = s.model_mut();
    let shafts: Vec<Id> = made.into_iter().map(|sh| m.insert(Element::Shaft(sh))).collect();
    Ok(json!({"id": id, "headroom": least, "floors": floors, "shafts": shafts}))
}

/// `stair_solve`: the stairs nearest one that fit the project's building code, and with `apply`, one of them made.
pub(super) fn stair_solve(s: &mut Session, p: &Value) -> R {
    use crate::codes;
    let c = "stair_solve";
    only(c, p, &["id", "lock", "apply"])?;
    let m = &s.model;
    let id = id_opt(c, p, "id")?.and_then(|g| m.elements.id(g)).ok_or_else(|| bad(c, "`id`, a stair, is required"))?;
    let Some(Element::Stair(st)) = m.elements.get(id) else { return Err(bad(c, format!("{id} is not a stair"))) };
    let mut locks = codes::Locks::default();
    let named: Option<Vec<String>> = shaped(c, p, "lock", "[risers | tread | width | landings, …]")?;
    for l in named.into_iter().flatten() {
        match l.as_str() {
            "risers" => locks.risers = true,
            "tread" => locks.tread = true,
            "width" => locks.width = true,
            "landings" => locks.landings = true,
            other => return Err(bad(c, format!("`lock` names risers, tread, width or landings, not `{other}`"))),
        }
    }
    let proposals = codes::solve(m, st, locks);
    let Some(which) = num(c, p, "apply")? else {
        let inside = proposals.first().is_some_and(|p| p.changes.is_empty());
        return Ok(
            json!({"id": id, "code": m.building_code().code, "inside": inside, "proposals": if inside { Vec::new() } else { proposals }}),
        );
    };
    let chosen =
        (which.fract() == 0.0 && which >= 1.0).then(|| proposals.get(which as usize - 1)).flatten().filter(|p| !p.changes.is_empty());
    let Some(chosen) = chosen else {
        return Err(bad(c, format!("`apply` is the number of a proposal, 1 to {}, as `stair_solve` lists them", proposals.len())));
    };
    let made = chosen.applied(st);
    let reply = json!({"id": id, "applied": chosen});
    if let Some(Element::Stair(old)) = s.model_mut().elements.get_mut(id) {
        *old = made;
    }
    Ok(reply)
}

pub(super) fn stair_check(s: &mut Session, p: &Value) -> R {
    let c = "stair_check";
    only(c, p, &["ids"])?;
    let m = &s.model;
    let ids: Vec<Id> = if absent(p.get("ids")) {
        m.elements.iter().filter(|(_, e)| matches!(e, Element::Stair(_))).map(|(id, _)| *id).collect()
    } else {
        ids_param(c, m, p)?
    };
    let mut count = 0;
    let mut stairs = Vec::new();
    for id in ids {
        let Some(Element::Stair(st)) = m.elements.get(id) else { return Err(bad(c, format!("{id} is not a stair"))) };
        let (n, riser, _) = m.flight(st);
        let findings = crate::codes::stair_findings(m, st);
        count += findings.len();
        stairs.push(json!({
            "id": id, "risers": n, "riser": hundredth(riser), "going": st.tread, "step": hundredth(2.0 * riser + st.tread),
            "findings": findings,
        }));
    }
    Ok(json!({"code": m.building_code().code, "stairs": stairs, "count": count}))
}
