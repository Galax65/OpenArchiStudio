//! Grids, property lines, shells, the ground and its contours, room separators.

use super::*;

pub(super) fn grid(s: &mut Session, p: &Value) -> R {
    let c = "grid";
    let (start, end) = (point_req(c, p, "start")?, point_req(c, p, "end")?);
    let name = match string(c, p, "name")? {
        Some(n) => n,
        None => next_grid_name(&s.model),
    };
    let type_name = match name_param(c, p, "type")? {
        Some(t) => {
            if !s.model.grid_types.contains_key(&t) {
                let there: Vec<&str> = s.model.grid_types.keys().map(String::as_str).collect();
                return Err(bad(c, format!("there's no grid type `{t}` (there are: {})", there.join(", "))));
            }
            t
        }
        None => s.model.default_type("grid").map(String::from).unwrap_or_default(),
    };
    let id = s.model_mut().insert(Element::Grid(Grid {
        name: name.clone(),
        type_name,
        start,
        end,
        scope_box: None,
        start_offset: 0.0,
        end_offset: 0.0,
    }));
    Ok(json!({"id": id, "name": name}))
}

pub(super) fn property_line(s: &mut Session, p: &Value) -> R {
    let c = "property_line";
    only(c, p, &["points", "sketch", "name", "level"])?;
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    // Sketched (the desktop's Property Line tool), the boundary is its lines solved; a property is one ring.
    let mut pts = match sketched(c, p, "", &[])? {
        Some(_) if !absent(p.get("points")) => return Err(bad(c, "give the boundary as `sketch` or `points`, not both")),
        Some((r, _)) if r.holes.is_empty() => r.outer,
        Some(_) => return Err(bad(c, "the sketch has a loop inside its outline; a property line is one ring: draw it without")),
        None => points(c, p, "points")?,
    };
    if pts.len() > 3 && pts.first() == pts.last() {
        pts.pop();
    }
    let name = match string(c, p, "name")? {
        Some(n) => n,
        None => {
            let word = m.language.word(openarchistudio_i18n::msg!("Property Line"));
            let taken: BTreeSet<&str> = m
                .elements
                .values()
                .filter_map(|e| match e {
                    Element::PropertyLine(pl) => Some(pl.name.as_str()),
                    _ => None,
                })
                .collect();
            (1..).map(|k| format!("{word} {k}")).find(|n| !taken.contains(n.as_str())).unwrap_or_default()
        }
    };
    let area = m2(geom::area(&pts).abs());
    let id = s.model_mut().insert(Element::PropertyLine(PropertyLine { name: name.clone(), level, points: pts }));
    Ok(json!({"id": id, "name": name, "area_m2": area}))
}

/// What a shell's fields are called, in its command and in `modify`.
pub(super) const SHELL_FIELDS: [&str; 16] = [
    "type",
    "level",
    "offset",
    "at",
    "angle",
    "tilt",
    "roll",
    "profile",
    "sweep",
    "flip",
    "edge",
    "edge_angle",
    "segments",
    "outline",
    "holes",
    "solid_cuts",
];

pub(super) fn shell(s: &mut Session, p: &Value) -> R {
    let c = "shell";
    only(c, p, &SHELL_FIELDS)?;
    let m = &s.model;
    if absent(p.get("profile")) {
        return Err(bad(c, "`profile` is required: {points: [[x,z],…], arcs?}"));
    }
    let mut fields = p.as_object().cloned().unwrap_or_default();
    fields.retain(|_, v| !v.is_null());
    fields.insert("type".into(), json!(type_param(c, p, m, "shell")?));
    fields.insert("level".into(), json!(level_param(c, m, p, "level")?));
    fields.entry("at").or_insert_with(|| json!([0., 0.]));
    fields.entry("sweep").or_insert_with(|| json!(crate::shells::Sweep::default()));
    if let Some(cuts) = fields.get("solid_cuts") {
        let cuts = cuts.as_array().ok_or_else(|| bad(c, "`solid_cuts` is a list of cutting elements"))?;
        let cuts = cuts.iter().map(|q| element_id(c, m, q).map(|id| m.guid(id))).collect::<Result<Vec<_>, _>>()?;
        fields.insert("solid_cuts".into(), json!(cuts));
    }
    let shell: crate::shells::Shell = serde_json::from_value(Value::Object(fields)).map_err(|e| bad(c, e))?;
    // Said here, before it is measured: what the model's own check would say after.
    shell.check(c, m.shell_thickness(&shell))?;
    let id = s.model_mut().insert(Element::Shell(shell));
    let Some(Element::Shell(made)) = s.model.elements.get(id) else {
        return Err(bad(c, "the shell went missing as it was made"));
    };
    let mut out = shell_measured(&s.model, made);
    out.insert("id".into(), json!(id));
    Ok(Value::Object(out))
}

pub(super) fn toposolid(s: &mut Session, p: &Value) -> R {
    let c = "toposolid";
    only(c, p, &["type", "boundary", "sketch", "points", "level", "offset", "interval", "name"])?;
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    let type_name = type_param(c, p, m, "toposolid")?;
    // Drawn in the Sketch Editor, the outline is its lines solved; a toposolid is one ring, with no holes.
    let mut boundary = match sketched(c, p, "", &[])? {
        Some((r, _)) if r.holes.is_empty() => r.outer,
        Some(_) => return Err(bad(c, "the sketch has a loop inside its outline; a toposolid is one ring: draw it without")),
        None => ring(points(c, p, "boundary")?),
    };
    if geom::area(&boundary) < 0.0 {
        boundary.reverse();
    }
    let offset = num(c, p, "offset")?.unwrap_or(0.0);
    let interval = num(c, p, "interval")?.unwrap_or(1000.0);
    let base = m.elevation(level) + offset;
    // Survey points, their z in project coordinates: kept above the flat top, as a floor's shape points are.
    let survey = if absent(p.get("points")) { Vec::new() } else { points3(c, p, "points")? };
    let points: Vec<crate::model::ShapePoint> =
        survey.into_iter().map(|[x, y, z]| crate::model::ShapePoint { at: P2(x, y), z: z - base, ..Default::default() }).collect();
    let name = match string(c, p, "name")? {
        Some(n) => n,
        None => {
            let word = m.language.word(openarchistudio_i18n::msg!("Toposolid"));
            let taken: BTreeSet<&str> = m
                .elements
                .values()
                .filter_map(|e| match e {
                    Element::Toposolid(t) => Some(t.name.as_str()),
                    _ => None,
                })
                .collect();
            (1..).map(|k| format!("{word} {k}")).find(|n| !taken.contains(n.as_str())).unwrap_or_default()
        }
    };
    let area = m2(geom::area(&boundary).abs());
    let solid = Toposolid {
        type_name,
        level,
        boundary,
        offset,
        shape: crate::model::Shape { points, lines: Vec::new() },
        interval,
        pattern_origin: P2(0.0, 0.0),
        pattern_angle: 0.0,
        name: name.clone(),
        params: BTreeMap::new(),
    };
    let id = s.model_mut().insert(Element::Toposolid(solid));
    let Some(Element::Toposolid(t)) = s.model.elements.get(id) else {
        return Err(bad(c, "the toposolid went missing as it was made"));
    };
    let (lo, hi) = s.model.toposolid_range(t);
    let volume = (s.model.toposolid_volume(t) / 1e6).round() / 1e3;
    let thickness = s.model.toposolid_thickness(t);
    Ok(json!({
        "id": id,
        "name": name,
        "area_m2": area,
        "volume_m3": volume,
        "thickness": thickness,
        "top": [hundredth(lo), hundredth(hi)],
        "bottom": [hundredth(lo - thickness), hundredth(hi - thickness)],
    }))
}

pub(super) fn contours(s: &mut Session, p: &Value) -> R {
    let c = "contours";
    only(c, p, &["id"])?;
    let key = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, the toposolid, is required"))?;
    let id = s.model.elements.id(key).ok_or_else(|| bad(c, format!("no element {key}")))?;
    let Some(Element::Toposolid(t)) = s.model.elements.get(id) else {
        return Err(bad(c, format!("{id} is not a toposolid")));
    };
    let levels: Vec<Value> = s
        .model
        .toposolid_contours(t)
        .into_iter()
        .map(|(z, lines)| json!({"z": hundredth(z), "lines": lines.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>()}))
        .collect();
    Ok(json!({"id": id, "interval": t.interval, "levels": levels}))
}

pub(super) fn room_separator(s: &mut Session, p: &Value) -> R {
    let c = "room_separator";
    let mut pts = points(c, p, "points")?;
    if pts.len() < 2 {
        return Err(bad(c, "`points` needs at least 2 points"));
    }
    if flag(c, p, "closed")?
        && let Some(&first) = pts.first()
    {
        pts.push(first);
    }
    let level = level_param(c, &s.model, p, "level")?;
    let m = s.model_mut();
    let ids: Vec<Id> = pts
        .windows(2)
        .filter_map(|seg| match seg {
            [a, b] => Some(m.insert(Element::RoomSeparator(RoomSeparator { level, start: *a, end: *b }))),
            _ => None,
        })
        .collect();
    Ok(json!({"ids": ids}))
}
