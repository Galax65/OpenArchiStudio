//! Buildings from OpenStreetMap and the shell of one.

use super::*;

/// The most buildings `import_osm` makes walls, floors and roofs of at once.
pub(super) const MAX_DETAIL: usize = MAX_SHELL;

/// The most mass ids `import_osm` lists in its reply.
pub(super) const MAX_LISTED: usize = 1000;

/// The parameters `import_osm` keeps what it knew of a building in.
pub(super) const OSM_PARAMETERS: [&str; 15] = [
    "OSM Id",
    "OSM Building",
    "OSM Name",
    "OSM Levels",
    "OSM Roof Shape",
    "OSM Roof Height",
    "OSM Roof Angle",
    "OSM Roof Orientation",
    "OSM Roof Direction",
    "OSM Colour",
    "OSM Material",
    "OSM Roof Colour",
    "OSM Roof Material",
    "OSM Cut Edges",
    "OSM Entrances",
];

/// How far from a building's edge an entrance may lie to be its, mm.
pub(super) const ENTRANCE_REACH: f64 = 1500.0;

/// The most corners (outline and courtyards together) of a building that is cut into pieces round its courtyards.
pub(super) const MAX_SPLIT_CORNERS: usize = 200;

/// The parameter that says which outline a building part belongs to.
pub(super) const OSM_PART_OF: &str = "OSM Part Of";

/// The most masses one `building_shell` makes a shell for: a shell is about eleven elements, and every pitched roof is laid out
/// again by each check after it.
pub const MAX_SHELL: usize = 200;

/// The text of the file `path` names (relative to the project's folder), up to [`MAX_FILE`].
pub(super) fn read_text_file(s: &Session, c: &str, path: &str) -> Result<String, String> {
    let full = beside(s, path);
    let len = std::fs::metadata(&full).map_err(|e| bad(c, format!("{}: {e}", full.display())))?.len();
    if len > MAX_FILE {
        return Err(bad(c, format!("{} is too large ({len} bytes)", full.display())));
    }
    std::fs::read_to_string(&full).map_err(|e| bad(c, format!("{}: {e}", full.display())))
}

pub(super) fn import_osm(s: &mut Session, p: &Value) -> R {
    let c = "import_osm";
    only(c, p, &["path", "data", "bbox", "level", "level_height", "default_height", "parts", "entrances", "detail", "replace"])?;
    let text = match (p.get("path").filter(|v| !v.is_null()), p.get("data").filter(|v| !v.is_null())) {
        (Some(_), Some(_)) => return Err(bad(c, "give `path` or `data`, not both")),
        (None, None) => return Err(bad(c, "`path`, an OpenStreetMap file, or `data`, its text or Overpass's JSON, is required")),
        (Some(path), None) => match path.as_str() {
            Some(path) => Some(path),
            None => return Err(bad(c, format!("`path` must be text, got {path}"))),
        }
        .map(|path| read_text_file(s, c, path))
        .transpose()?,
        (None, Some(Value::String(t))) if (t.len() as u64) <= MAX_FILE => Some(t.clone()),
        (None, Some(v @ Value::Object(_))) => Some(v.to_string()),
        (None, Some(v)) => {
            let shown: String = v.to_string().chars().take(60).collect();
            return Err(bad(c, format!("`data` is the text of an OSM file, or Overpass's JSON, got {shown}")));
        }
    };
    let Some(text) = text else { return Err(bad(c, "`path` or `data` is required")) };
    let bbox = match p.get("bbox") {
        v if absent(v) => None,
        Some(v) => {
            let b: Option<Vec<f64>> = v.as_array().filter(|a| a.len() == 4).and_then(|a| a.iter().map(Value::as_f64).collect());
            match b.as_deref() {
                Some(&[south, west, north, east])
                    if [south, west, north, east].iter().all(|x| x.is_finite())
                        && -90.0 <= south
                        && south < north
                        && north <= 90.0
                        && -180.0 <= west
                        && west < east
                        && east <= 180.0 =>
                {
                    Some([south, west, north, east])
                }
                _ => {
                    return Err(bad(
                        c,
                        format!("`bbox` is [south, west, north, east] in degrees, south below north and west below east, got {v}"),
                    ));
                }
            }
        }
        None => None,
    };
    let ranged = |key: &str, least: f64, most: f64, default: f64| -> Result<f64, String> {
        match num(c, p, key)? {
            None => Ok(default),
            Some(x) if (least..=most).contains(&x) => Ok(x),
            Some(x) => Err(bad(c, format!("`{key}` is {least} to {most} mm, not {x}"))),
        }
    };
    let options = crate::osm::Options {
        parts: flag_or(c, p, "parts", true)?,
        entrances: flag_or(c, p, "entrances", true)?,
        level_height: ranged("level_height", 1000.0, 10_000.0, 3000.0)?,
        default_height: ranged("default_height", 1000.0, 1_000_000.0, 6000.0)?,
        bbox,
    };
    let replace = match p.get("replace") {
        v if absent(v) => true,
        Some(Value::Bool(b)) => *b,
        Some(v) => return Err(bad(c, format!("`replace` must be true or false, got {v}"))),
        None => true,
    };
    let detail: Vec<String> = match p.get("detail") {
        v if absent(v) => Vec::new(),
        Some(Value::Array(a)) if a.len() <= MAX_DETAIL && a.iter().all(Value::is_string) => {
            a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()
        }
        Some(v) => return Err(bad(c, format!("`detail` is a list of up to {MAX_DETAIL} OSM ids like \"way/123\", got {v}"))),
        None => Vec::new(),
    };
    let m = &s.model;
    let projector = crate::geo::Projector::of(m).map_err(|why| bad(c, why))?;
    let level = level_param(c, m, p, "level")?;
    let osm = crate::osm::parse(&text).map_err(|why| bad(c, why))?;
    let found = crate::osm::buildings(&osm, &options);

    // The parameters a building keeps what OSM said of it in, declared for masses.
    if !found.buildings.is_empty() {
        let m = s.model_mut();
        for name in OSM_PARAMETERS.iter().copied().chain([OSM_PART_OF]) {
            match m.parameters.get_mut(name) {
                Some(existing) if existing.kind != ParameterKind::Text => {
                    return Err(bad(c, format!("the project parameter `{name}` exists and is not text")));
                }
                Some(existing) => {
                    if !existing.categories.iter().any(|k| k == "mass") {
                        existing.categories.push("mass".into());
                    }
                }
                None => {
                    if m.parameters.len() >= crate::model::MAX_PROJECT_PARAMETERS {
                        return Err(bad(c, "the project has as many parameters as it holds"));
                    }
                    m.parameters.insert(
                        name.into(),
                        ProjectParameter { kind: ParameterKind::Text, categories: vec!["mass".into()], ..Default::default() },
                    );
                }
            }
        }
    }
    // The masses it made before, by what OSM called them.
    let mut known: std::collections::HashMap<String, Id> = std::collections::HashMap::new();
    // And by the building they are of: a building cut into pieces is `way/1~1`, `way/1~2`, ..., all of `way/1`.
    let mut known_of: std::collections::HashMap<String, Vec<(String, Id)>> = std::collections::HashMap::new();
    for (id, e) in &s.model.elements {
        if let Element::Mass(ms) = e
            && let Some(Value::String(osm_id)) = ms.params.get("OSM Id")
        {
            known.entry(osm_id.clone()).or_insert(*id);
            known_of.entry(osm_id.split('~').next().unwrap_or(osm_id).to_string()).or_default().push((osm_id.clone(), *id));
        }
    }
    let (mut made, mut updated, mut courtyards, mut pieces_made, mut cut_buildings) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let mut skipped: Vec<(String, String)> = found.skipped.iter().map(|k| (k.osm_id.clone(), k.why.clone())).collect();
    let mut ids: Vec<Id> = Vec::new();
    let mut by_osm: std::collections::HashMap<String, Vec<Id>> = std::collections::HashMap::new();
    // What was made, for the entrances: the mass, its footprint, whether a wall can stand on it, and its area.
    let mut placed: Vec<(Id, Vec<P2>, bool, f64)> = Vec::new();
    // A ring in longitude and latitude as project points, corners a millimetre apart or less taken for one.
    let project_ring = |lonlat: &[(f64, f64)]| -> Result<Vec<P2>, String> {
        let mut ring: Vec<P2> = Vec::with_capacity(lonlat.len());
        for (lon, lat) in lonlat {
            match projector.point(*lon, *lat) {
                Ok(q) if q.0.abs() <= MAX_COORD && q.1.abs() <= MAX_COORD => {
                    if ring.last().is_none_or(|l| l.dist(q) > 1.0) {
                        ring.push(q);
                    }
                }
                _ => return Err("it is too far from the project's origin to be placed".to_string()),
            }
        }
        if ring.len() > 1 && ring.first().is_some_and(|f| ring.last().is_some_and(|l| f.dist(*l) <= 1.0)) {
            ring.pop();
        }
        Ok(ring)
    };
    for b in &found.buildings {
        let column = b.kind == "column";
        let mut ring = match project_ring(&b.outer) {
            Ok(r) => r,
            Err(why) => {
                skipped.push((b.osm_id.clone(), why));
                continue;
            }
        };
        // Down to a tenth of a square metre; a column is allowed ten square centimetres.
        if ring.len() < 3 || geom::area(&ring).abs() < if column { 1e3 } else { 1e5 } {
            let why = if column { "it is smaller than ten square centimetres" } else { "it is smaller than a tenth of a square metre" };
            skipped.push((b.osm_id.clone(), why.to_string()));
            continue;
        }
        if geom::area(&ring) < 0.0 {
            ring.reverse();
        }
        // A mass cannot hold a courtyard: a building with some is cut into masses that leave them open, or, if it is too complicated
        // for that, filled.
        let mut outlines: Vec<(String, Vec<P2>, Vec<usize>)> = Vec::new();
        if b.holes.is_empty() {
            outlines.push((b.osm_id.clone(), ring, Vec::new()));
        } else {
            let holes: Vec<Vec<P2>> = b.holes.iter().filter_map(|h| project_ring(h).ok()).filter(|h| h.len() >= 3).collect();
            let corners = ring.len() + holes.iter().map(Vec::len).sum::<usize>();
            let cut = if holes.len() == b.holes.len() && corners <= MAX_SPLIT_CORNERS { geom::split_holes(&ring, &holes) } else { None };
            match cut {
                Some(pieces) => {
                    pieces_made += pieces.len();
                    cut_buildings += 1;
                    for (k, piece) in pieces.into_iter().enumerate() {
                        outlines.push((format!("{}~{}", b.osm_id, k + 1), piece.ring, piece.cut));
                    }
                }
                None => {
                    courtyards += b.holes.len();
                    outlines.push((b.osm_id.clone(), ring, Vec::new()));
                }
            }
        }
        for (osm_id, piece, cut_edges) in outlines.iter().cloned() {
            let cut = |t: &str| -> String { t.chars().take(MAX_TEXT.min(256)).collect() };
            let mut params: BTreeMap<String, Value> = BTreeMap::new();
            params.insert("OSM Id".into(), json!(osm_id));
            let number = |x: f64| if x.fract() == 0.0 { format!("{x:.0}") } else { x.to_string() };
            let (roof_height, roof_angle) = (Some(b.roof_height).filter(|h| *h > 0.0).map(number), b.roof_angle.map(number));
            let cut_list = cut_edges.iter().map(usize::to_string).collect::<Vec<_>>().join(",");
            for (key, value) in [
                ("OSM Building", &b.kind),
                ("OSM Name", &b.name),
                ("OSM Levels", &b.levels),
                ("OSM Roof Shape", &b.roof_shape),
                ("OSM Roof Height", &roof_height.unwrap_or_default()),
                ("OSM Roof Angle", &roof_angle.unwrap_or_default()),
                ("OSM Roof Orientation", &b.roof_orientation),
                ("OSM Roof Direction", &b.roof_direction),
                ("OSM Colour", &b.colour),
                ("OSM Material", &b.material),
                ("OSM Roof Colour", &b.roof_colour),
                ("OSM Roof Material", &b.roof_material),
                ("OSM Cut Edges", &cut_list),
                (OSM_PART_OF, &b.part_of),
            ] {
                if !value.is_empty() {
                    params.insert(key.into(), json!(cut(value)));
                }
            }
            placed.push((0, piece.clone(), !column && b.kind != "roof", geom::area(&piece).abs()));
            let mass = Mass {
                name: if b.name.is_empty() { cut(&b.osm_id) } else { cut(&b.name) },
                level,
                boundary: piece,
                top_level: None,
                height: b.height - b.min_height,
                base_offset: b.min_height,
                top: None,
                params,
            };
            let existing = if replace { known.get(&osm_id).copied() } else { None };
            let id = match existing {
                Some(id) => {
                    if let Some(Element::Mass(old)) = s.model_mut().elements.get_mut(id) {
                        // What it already holds that OSM did not put there stays, except the cut it had.
                        let mut kept = std::mem::take(&mut old.params);
                        kept.remove("OSM Cut Edges");
                        kept.extend(mass.params.clone());
                        *old = Mass { params: kept, ..mass };
                    }
                    updated += 1;
                    id
                }
                None => {
                    made += 1;
                    s.model_mut().insert(Element::Mass(mass))
                }
            };
            by_osm.entry(b.osm_id.clone()).or_default().push(id);
            ids.push(id);
            if let Some(last) = placed.last_mut() {
                last.0 = id;
            }
        }
        // Pieces of an earlier import that this one does not make (it needs fewer, or none) are taken away.
        if replace {
            let stale: Vec<Id> = known_of
                .get(&b.osm_id)
                .into_iter()
                .flatten()
                .filter(|(full, _)| !outlines.iter().any(|(now, _, _)| now == full))
                .map(|(_, id)| *id)
                .collect();
            if !stale.is_empty() {
                delete_elements(s, &stale)?;
            }
        }
    }
    // The entrances: each goes to the mass whose edge is nearest, within reach, kept in its `OSM Entrances` for the shell to cut doors by.
    let (mut entrances_placed, mut entrances_dropped) = (0usize, 0usize);
    let mut entrances_unplaced: Vec<String> = Vec::new();
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    if !found.entrances.is_empty() || options.entrances {
        // What an import knew of its masses' entrances is replaced, not added to.
        for (mass, ..) in &placed {
            if let Some(Element::Mass(ms)) = s.model_mut().elements.get_mut(*mass) {
                ms.params.remove("OSM Entrances");
            }
        }
        // A grid of cells 5 m across over the footprints, so an entrance meets only those near it.
        const CELL: f64 = 5000.0;
        let cell = |v: f64| (v / CELL).floor() as i64;
        let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
        let mut big: Vec<usize> = Vec::new();
        for (i, (_, ring, walls, _)) in placed.iter().enumerate().filter(|(_, p)| p.2) {
            let _ = walls;
            let (x0, x1) = ring.iter().fold((f64::MAX, f64::MIN), |(lo, hi), q| (lo.min(q.0), hi.max(q.0)));
            let (y0, y1) = ring.iter().fold((f64::MAX, f64::MIN), |(lo, hi), q| (lo.min(q.1), hi.max(q.1)));
            let (cx0, cx1, cy0, cy1) =
                (cell(x0 - ENTRANCE_REACH), cell(x1 + ENTRANCE_REACH), cell(y0 - ENTRANCE_REACH), cell(y1 + ENTRANCE_REACH));
            if (cx1 - cx0 + 1) * (cy1 - cy0 + 1) > 400 {
                big.push(i);
                continue;
            }
            for cx in cx0..=cx1 {
                for cy in cy0..=cy1 {
                    grid.entry((cx, cy)).or_default().push(i);
                }
            }
        }
        let mut held: std::collections::BTreeMap<Id, Vec<String>> = std::collections::BTreeMap::new();
        for e in &found.entrances {
            let Ok(at) = projector.point(e.at.0, e.at.1) else { continue };
            if at.0.abs() > MAX_COORD || at.1.abs() > MAX_COORD {
                continue;
            }
            let near = grid.get(&(cell(at.0), cell(at.1))).into_iter().flatten().chain(big.iter());
            let mut best: Option<(f64, f64, usize)> = None;
            for &i in near {
                let (_, ring, _, area) = &placed[i];
                let d = geom::ring_edges(ring).map(|(a, b)| geom::dist_to_segment(at, a, b)).fold(f64::MAX, f64::min);
                // The nearest edge; between two as near (a part on its outline's own edge), the smaller building.
                if d <= ENTRANCE_REACH && best.is_none_or(|(bd, ba, _)| d < bd - 1.0 || ((d - bd).abs() <= 1.0 && *area < ba)) {
                    best = Some((d, *area, i));
                }
            }
            match best {
                Some((_, _, i)) => {
                    let num = |x: Option<f64>| x.map_or(String::new(), |v| format!("{v:.0}"));
                    let entry = format!("{:.0},{:.0},{},{},{},{}", at.0, at.1, e.kind, num(e.width), num(e.height), e.door);
                    held.entry(placed[i].0).or_default().push(entry);
                    *by_kind.entry(e.kind.clone()).or_default() += 1;
                    entrances_placed += 1;
                }
                None => entrances_unplaced.push(e.osm_id.clone()),
            }
        }
        // As many as the parameter holds (256 characters, whole entries).
        for (mass, entries) in held {
            let (mut text, mut kept) = (String::new(), 0usize);
            for entry in &entries {
                let next = if text.is_empty() { entry.clone() } else { format!("{text};{entry}") };
                if next.chars().count() > MAX_TEXT.min(256) {
                    break;
                }
                text = next;
                kept += 1;
            }
            entrances_dropped += entries.len() - kept;
            entrances_placed -= entries.len() - kept;
            if let Some(Element::Mass(ms)) = s.model_mut().elements.get_mut(mass) {
                ms.params.insert("OSM Entrances".into(), json!(text));
            }
        }
    }
    // The shell of the masses asked for (outer walls, a floor at each storey and a roof by the tags), by `building_shell`.
    let mut detail_report = None;
    if !detail.is_empty() {
        let (mut chosen, mut missing) = (Vec::new(), Vec::new());
        for wanted in &detail {
            match by_osm.get(wanted) {
                Some(masses) => {
                    for m in masses {
                        if !chosen.contains(m) {
                            chosen.push(*m);
                        }
                    }
                }
                None => missing.push(wanted.clone()),
            }
        }
        let mut report = json!({"detailed": [], "not_found": missing, "errors": [], "skipped": [], "notes": []});
        if !chosen.is_empty() {
            let shell = building_shell(s, &json!({ "ids": chosen })).map_err(|why| why.replacen("building_shell", c, 1))?;
            let skipped: Vec<u64> = shell["skipped"].as_array().into_iter().flatten().filter_map(|v| v["mass"].as_u64()).collect();
            let osm_of = |mass: u64| by_osm.iter().find(|(_, ids)| ids.contains(&mass)).map(|(osm, _)| osm.clone());
            let mut detailed: Vec<String> = chosen.iter().filter(|m| !skipped.contains(m)).filter_map(|m| osm_of(*m)).collect();
            detailed.dedup();
            let mut left: Vec<String> = skipped.iter().filter_map(|m| osm_of(*m)).collect();
            left.dedup();
            report["detailed"] = json!(detailed);
            report["skipped"] = json!(left);
            for key in ["walls", "floors", "roofs", "notes"] {
                report[key] = shell[key].clone();
            }
        }
        detail_report = Some(report);
    }
    // The data's credit, kept in the project itself so it goes with the file and its IFC: the licence asks it of what is published.
    if made + updated > 0 {
        credit_data(s.model_mut(), OSM_CREDIT, "OpenStreetMap contributors").map_err(|why| bad(c, why))?;
    }
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    for (_, why) in &skipped {
        *reasons.entry(why.split(" (").next().unwrap_or(why).to_string()).or_default() += 1;
    }
    let listed: Vec<Value> = skipped.iter().take(20).map(|(id, why)| json!({"id": id, "why": why})).collect();
    let truncated = ids.len() > MAX_LISTED;
    ids.truncate(MAX_LISTED);
    let mut out = json!({
        "made": made, "updated": updated, "skipped": skipped.len(), "skipped_by_reason": reasons, "skipped_list": listed,
        "courtyards_filled": courtyards, "defaulted_height": found.defaulted,
        "outlines_replaced": found.replaced, "outlines_kept": found.kept, "pieces": pieces_made, "pieces_of": cut_buildings,
        "entrances": entrances_placed, "entrances_by_kind": by_kind, "entrances_unplaced": entrances_unplaced.len(),
        "entrances_unplaced_list": entrances_unplaced.iter().take(20).collect::<Vec<_>>(), "entrances_dropped": entrances_dropped,
        "ids": ids, "ids_truncated": truncated,
        "attribution": OSM_CREDIT,
    });
    if let Some(d) = detail_report {
        out["detail"] = d;
    }
    Ok(out)
}

/// The box a fetch is for: `bbox`, or `radius` metres each way round the project's origin (`DEFAULT_FETCH_RADIUS_M` when neither is
/// given), and small enough. The project must be placed, as what is fetched is placed in it.
pub(super) fn fetch_bbox(c: &str, p: &Value, m: &Model) -> Result<crate::geo::Bbox, String> {
    use crate::geo::{Bbox, DEFAULT_FETCH_RADIUS_M};
    let origin = crate::geo::Projector::of(m).and_then(|p| p.origin()).map_err(|why| bad(c, why))?;
    let bbox = match (p.get("bbox").filter(|v| !v.is_null()), p.get("radius").filter(|v| !v.is_null())) {
        (Some(_), Some(_)) => return Err(bad(c, "give `bbox` or `radius`, not both")),
        (Some(v), None) => {
            let b: Option<Vec<f64>> = v.as_array().filter(|a| a.len() == 4).and_then(|a| a.iter().map(Value::as_f64).collect());
            match b.as_deref() {
                Some(&[south, west, north, east]) => Bbox::new(south, west, north, east).map_err(|why| bad(c, why))?,
                _ => return Err(bad(c, format!("`bbox` is [south, west, north, east] in degrees, got {v}"))),
            }
        }
        (None, radius) => {
            let r = match radius {
                None => DEFAULT_FETCH_RADIUS_M,
                Some(v) => v.as_f64().ok_or_else(|| bad(c, format!("`radius` is a distance in metres, got {v}")))?,
            };
            Bbox::around(origin.0, origin.1, r).map_err(|why| bad(c, why))?
        }
    };
    bbox.check_area().map_err(|why| bad(c, why))?;
    Ok(bbox)
}

pub(super) fn fetch_osm(s: &mut Session, p: &Value) -> R {
    let c = "fetch_osm";
    only(c, p, &["bbox", "radius", "level", "level_height", "default_height", "parts", "entrances", "detail", "replace"])?;
    // Asking is not enough for these: neither may make this machine reach the network.
    if s.no_files || s.read_only.is_some() {
        return Err(bad(c, "a Co-Work guest and a session that may only read never fetch: the project's owner imports from OpenStreetMap"));
    }
    let Some(geo) = s.geo.clone() else {
        return Err(bad(
            c,
            "this OpenArchiStudio has no network access built in: fetch the Overpass JSON elsewhere (Overpass Turbo, or the desktop app) and \
             give it to `import_osm` as `data`",
        ));
    };
    // What goes on to the import, checked now, by importing nothing: a refusal should not cost a fetch.
    let mut forward = serde_json::Map::new();
    for key in ["level", "level_height", "default_height", "parts", "entrances", "detail", "replace"] {
        if let Some(v) = p.get(key).filter(|v| !v.is_null()) {
            forward.insert(key.into(), v.clone());
        }
    }
    let mut check = forward.clone();
    check.insert("data".into(), json!({"elements": []}));
    import_osm(s, &Value::Object(check)).map_err(|why| why.replacen("import_osm", c, 1))?;
    let bbox = fetch_bbox(c, p, &s.model)?;
    let layers = crate::geo::Layers { parts: flag_or(c, p, "parts", true)?, entrances: flag_or(c, p, "entrances", true)? };
    let query = crate::geo::overpass_query(&bbox, layers);
    let reply = geo.overpass(&bbox, &query).map_err(|why| bad(c, why))?;
    if reply.text.len() as u64 > MAX_FILE {
        return Err(bad(c, format!("the reply is too large ({} bytes)", reply.text.len())));
    }
    let bytes = reply.text.len();
    forward.insert("data".into(), json!(reply.text));
    let mut out = import_osm(s, &Value::Object(forward)).map_err(|why| why.replacen("import_osm", c, 1))?;
    out["fetched"] = json!({"bbox": bbox.as_array(), "area_km2": bbox.area_km2(), "bytes": bytes, "cached": reply.cached, "query": query});
    out["attribution"] = json!(geo.attribution("osm"));
    Ok(out)
}

/// The number the text of a mass's parameter `key` holds, if it holds one.
pub(super) fn param_number(ms: &Mass, key: &str) -> Option<f64> {
    ms.params.get(key)?.as_str()?.trim().replace(',', ".").parse::<f64>().ok().filter(|x| x.is_finite())
}

/// How high a roof peaks over its base: its highest point less its base.
pub(super) fn roof_peak(m: &Model, r: &Roof) -> Result<f64, String> {
    let base = m.elevation(r.level) + r.offset;
    let top = m.roof_faces(r)?.iter().flat_map(|(loops, plane)| loops.iter().flatten().map(move |q| plane.at(*q))).fold(f64::MIN, f64::max);
    if top.is_finite() { Ok(top - base) } else { Err("it has no slopes".into()) }
}

/// OpenStreetMap's credit, as `import_osm` says it and the project keeps it.
pub(super) const OSM_CREDIT: &str =
    "Data (c) OpenStreetMap contributors, under the Open Database Licence (ODbL): https://www.openstreetmap.org/copyright";

/// The project parameter, on the project's information, that keeps the credits of data brought into the project.
pub(super) const DATA_ATTRIBUTION: &str = "Data Attribution";

/// `credit` added to the project's [`DATA_ATTRIBUTION`] (declared for the project, its information made if it has none), unless
/// it names `who` already; what else it says stays.
pub(super) fn credit_data(m: &mut Model, credit: &str, who: &str) -> Result<(), String> {
    declare_text(m, DATA_ATTRIBUTION, crate::project_info::CATEGORY)?;
    let id = match m.project_info() {
        Some((id, _)) => id,
        None => m.insert(Element::ProjectInfo(crate::project_info::ProjectInfo::default())),
    };
    let Some(Element::ProjectInfo(info)) = m.elements.get_mut(id) else { return Err("the project's information is gone".into()) };
    let had = info.params.get(DATA_ATTRIBUTION).and_then(Value::as_str).unwrap_or("").trim().to_string();
    if had.contains(who) {
        return Ok(());
    }
    let text = if had.is_empty() { credit.to_string() } else { format!("{had}; {credit}") };
    if text.chars().count() > MAX_TEXT {
        return Err(format!(
            "the project parameter `{DATA_ATTRIBUTION}` has no room for the data's credit ({MAX_TEXT} characters at most): shorten it"
        ));
    }
    info.params.insert(DATA_ATTRIBUTION.into(), json!(text));
    Ok(())
}

/// A text project parameter for `category`, declared if the project has none of the name.
pub(super) fn declare_text(m: &mut Model, name: &str, category: &str) -> Result<(), String> {
    let full = m.parameters.len() >= crate::model::MAX_PROJECT_PARAMETERS;
    match m.parameters.get_mut(name) {
        Some(existing) if existing.kind != ParameterKind::Text => Err(format!("the project parameter `{name}` exists and is not text")),
        Some(existing) => {
            if !existing.categories.iter().any(|k| k == category) {
                existing.categories.push(category.into());
            }
            Ok(())
        }
        None if full => Err("the project has as many parameters as it holds".into()),
        None => {
            m.parameters.insert(
                name.into(),
                ProjectParameter { kind: ParameterKind::Text, categories: vec![category.into()], ..Default::default() },
            );
            Ok(())
        }
    }
}

/// The door type of this size and way of opening: one the project has, else a new one named for it.
pub(super) fn door_type_for(m: &mut Model, width: f64, height: f64, operation: Option<crate::model::Operation>) -> String {
    if let Some((name, _)) =
        m.types.door.iter().find(|(_, t)| (t.width - width).abs() < 1.0 && (t.height - height).abs() < 1.0 && t.operation == operation)
    {
        return name.clone();
    }
    let name = format!("OSM {width:.0} x {height:.0}{}", if operation.is_some() { " sliding" } else { "" });
    m.types.door.entry(name.clone()).or_insert(crate::model::OpeningType { width, height, sill: 0.0, operation });
    name
}

/// A door cut into the wall nearest each entrance a mass holds (`OSM Entrances`, `x,y,kind,width,height,door;...`), in the walls
/// `wall_ids` just made on it, its facade `facade` mm tall: how many were made, and a note for each that could not be.
pub(super) fn shell_doors(s: &mut Session, ms: &Mass, wall_ids: &[Id], facade: f64) -> (usize, Vec<String>) {
    const REACH: f64 = 400.0;
    const MAX_TYPES: usize = 64;
    let Some(text) = ms.params.get("OSM Entrances").and_then(Value::as_str) else { return (0, Vec::new()) };
    let (mut made, mut notes) = (0usize, Vec::new());
    let mut on_wall: Vec<(Id, f64, f64)> = Vec::new();
    for entry in text.split(';').filter(|e| !e.trim().is_empty()) {
        let f: Vec<&str> = entry.split(',').collect();
        let number = |i: usize| f.get(i).and_then(|t| t.trim().parse::<f64>().ok()).filter(|x| x.is_finite());
        let (Some(x), Some(y)) = (number(0), number(1)) else {
            notes.push(format!("an entrance (`{}`) has no place: no door", entry.chars().take(40).collect::<String>()));
            continue;
        };
        if x.abs() > MAX_COORD || y.abs() > MAX_COORD {
            continue;
        }
        let kind = f.get(2).map(|k| k.trim()).filter(|k| !k.is_empty()).unwrap_or("yes");
        let opening = f.get(5).map(|d| d.trim()).unwrap_or("");
        let height = number(4).filter(|h| (1800.0..=3500.0).contains(h)).unwrap_or(2100.0);
        let width = number(3).filter(|w| (600.0..=4000.0).contains(w)).unwrap_or(if kind == "main" { 1000.0 } else { 900.0 });
        if facade < height + 100.0 {
            notes.push(format!("the entrance at ({x:.0}, {y:.0}) has no door: the facade is lower than a door of {height:.0} mm"));
            continue;
        }
        // The wall nearest it, within reach.
        let at = P2(x, y);
        let nearest = wall_ids
            .iter()
            .filter_map(|id| match s.model.elements.get(*id) {
                Some(Element::Wall(w)) => Some((*id, w.start, w.end, geom::dist_to_segment(at, w.start, w.end))),
                _ => None,
            })
            .filter(|(.., d)| *d <= REACH)
            .min_by(|a, b| a.3.total_cmp(&b.3));
        let Some((wall_id, start, end, _)) = nearest else {
            notes.push(format!("the entrance at ({x:.0}, {y:.0}) has no door: no wall near it"));
            continue;
        };
        let length = start.dist(end);
        if length < width + 100.0 {
            notes.push(format!("the entrance at ({x:.0}, {y:.0}) has no door: its wall is shorter than the door"));
            continue;
        }
        let along = (at - start).dot((end - start).unit()).clamp(width / 2.0 + 50.0, length - width / 2.0 - 50.0);
        if on_wall.iter().any(|(id, o, w)| *id == wall_id && (o - along).abs() < (w + width) / 2.0) {
            notes.push(format!("the entrance at ({x:.0}, {y:.0}) has no door: it overlaps another on its wall"));
            continue;
        }
        let operation = (opening == "sliding").then_some(crate::model::Operation::Sliding);
        if s.model.types.door.len() >= MAX_TYPES + 8 {
            notes.push("the project has as many door types as a shell makes: no more doors".into());
            break;
        }
        if declare_text(s.model_mut(), "OSM Entrance", "door").and_then(|_| declare_text(s.model_mut(), "OSM Door", "door")).is_err() {
            notes.push("the project's parameters `OSM Entrance` and `OSM Door` are not text: no doors".into());
            break;
        }
        let type_name = door_type_for(s.model_mut(), width, height, operation);
        match door(s, &json!({"wall": wall_id, "offset": along, "type": type_name, "mark": kind})) {
            Ok(v) => {
                if let Some(Element::Door(d)) = v["id"].as_u64().and_then(|id| s.model_mut().elements.get_mut(id)) {
                    d.params.insert("OSM Entrance".into(), json!(kind));
                    if !opening.is_empty() {
                        d.params.insert("OSM Door".into(), json!(opening.chars().take(64).collect::<String>()));
                    }
                }
                on_wall.push((wall_id, along, width));
                made += 1;
            }
            Err(why) => notes.push(format!("the entrance at ({x:.0}, {y:.0}) has no door: {why}")),
        }
    }
    (made, notes)
}

pub(super) fn building_shell(s: &mut Session, p: &Value) -> R {
    let c = "building_shell";
    only(c, p, &["ids", "id", "storeys", "storey_height", "walls", "floors", "roof", "doors", "shape", "angle", "height", "orientation"])?;
    let ids = ids_param(c, &s.model, p)?;
    if ids.is_empty() {
        return Err(bad(c, "`ids` [id, …] is required: the masses to build a shell for"));
    }
    if ids.len() > MAX_SHELL {
        return Err(bad(c, format!("{} masses is more than the {MAX_SHELL} one command makes shells for: give fewer `ids`", ids.len())));
    }
    if let Some(not) = ids.iter().find(|id| !matches!(s.model.elements.get(id), Some(Element::Mass(_)))) {
        return Err(bad(c, format!("{not} isn't a mass")));
    }
    let (walls, floors, roof) = (flag_or(c, p, "walls", true)?, flag_or(c, p, "floors", true)?, flag_or(c, p, "roof", true)?);
    let doors = flag_or(c, p, "doors", true)?;
    let storeys = match num(c, p, "storeys")? {
        None => None,
        Some(n) if n.fract() == 0.0 && (1.0..=massing::MAX_STOREYS as f64).contains(&n) => Some(n as usize),
        Some(n) => return Err(bad(c, format!("`storeys` is a whole number from 1 to {}, not {n}", massing::MAX_STOREYS))),
    };
    let above_zero = |key: &str, what: &str| -> Result<Option<f64>, String> {
        match num(c, p, key)? {
            Some(x) if x <= 0.0 => Err(bad(c, format!("`{key}` is {what} above 0, not {x}"))),
            other => Ok(other),
        }
    };
    let storey_height = above_zero("storey_height", "a height in mm")?;
    let height = above_zero("height", "a height in mm")?;
    let angle = match num(c, p, "angle")? {
        Some(a) if !(a > 0.0 && a < 90.0) => return Err(bad(c, format!("`angle` is a slope in degrees above 0 and below 90, not {a}"))),
        other => other,
    };
    let orientation = match string(c, p, "orientation")? {
        Some(o) if o != "along" && o != "across" => return Err(bad(c, format!("`orientation` is \"along\" or \"across\", not \"{o}\""))),
        other => other,
    };
    let shape = string(c, p, "shape")?;
    // The masses that have walls, floors or a roof made by face already.
    let held: BTreeSet<Guid> = s.model.elements.values().filter_map(|e| massing::face_of(e).map(|(mass, _)| mass)).collect();
    let (mut made, mut skipped, mut notes) = (Vec::new(), Vec::new(), Vec::new());
    let (mut wall_count, mut floor_count, mut roof_count, mut door_count) = (0, 0, 0, 0);
    for id in ids {
        if held.contains(&s.model.guid(id)) {
            skipped.push(
                json!({"mass": id, "why": "it has walls, floors or a roof made by face already: `update_by_face` makes them follow it"}),
            );
            continue;
        }
        let (mass, ms) = mass_of(c, &s.model, &json!({"mass": id}))?;
        let (bottom, top) = s.model.span(ms.level, ms.base_offset, ms.top_level, ms.height);
        let facade = top - bottom;
        let mut mine: Vec<String> = Vec::new();
        let mut report = json!({"mass": id});
        let mut wall_ids: Vec<Id> = Vec::new();
        if walls {
            // Where the cut of a building with courtyards was made there is no wall: the piece goes on into the next.
            let cut: Vec<usize> = ms
                .params
                .get("OSM Cut Edges")
                .and_then(Value::as_str)
                .map(|t| t.split(',').filter_map(|n| n.trim().parse().ok()).collect())
                .unwrap_or_default();
            let mut q = json!({"mass": mass});
            if !cut.is_empty() {
                let (ring, crown) = (ms.footprint(), ms.top_ring());
                let faces: Vec<usize> = (0..ring.len()).filter(|f| !cut.contains(f) && massing::plumb(&ring, &crown, *f)).collect();
                q["faces"] = json!(faces);
            }
            match wall_by_face(s, &q) {
                Ok(v) => {
                    let n = v["ids"].as_array().map_or(0, Vec::len);
                    wall_count += n;
                    report["walls"] = json!(n);
                    wall_ids = v["ids"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
                    if doors {
                        let made = shell_doors(s, &ms, &wall_ids, facade);
                        door_count += made.0;
                        report["doors"] = json!(made.0);
                        mine.extend(made.1);
                    }
                }
                Err(why) => mine.push(why.replacen("wall_by_face", "walls", 1)),
            }
        }
        if floors {
            // The storeys: as told, else the levels OSM gave, else the height over a storey; spaced as told, else evenly.
            let tagged = param_number(&ms, "OSM Levels").map(f64::round).filter(|n| (1.0..=massing::MAX_STOREYS as f64).contains(n));
            let (n, rise) = match (storeys, tagged.map(|n| n as usize)) {
                (Some(n), _) | (None, Some(n)) => (n, storey_height.unwrap_or(facade / n as f64)),
                (None, None) => {
                    let rise = storey_height.unwrap_or(3000.0);
                    (((facade / rise).round() as usize).max(1), rise)
                }
            };
            if n > massing::MAX_STOREYS || !(rise.is_finite() && rise > 0.0 && rise <= MAX_COORD) {
                return Err(bad(c, format!("mass {id}: {n} storeys {rise} mm apart: raise `storey_height` or give `storeys`")));
            }
            for k in 0..n {
                let q = json!({"boundary": ms.footprint(), "level": ms.level, "offset": ms.base_offset + k as f64 * rise});
                let made_floor = floor(s, &q)?;
                mark(s, &made_floor["id"], massing::FACE, json!({"mass": mass, "face": {"storey": k, "rise": rise}}));
            }
            floor_count += n;
            report["floors"] = json!(n);
            report["rise"] = json!(rise);
        }
        if roof {
            let (level, offset) = ms.top_face();
            let ring = ms.top_ring();
            let tag =
                shape.clone().or_else(|| ms.params.get("OSM Roof Shape").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
            let across = orientation.clone().or_else(|| ms.params.get("OSM Roof Orientation").and_then(Value::as_str).map(str::to_string));
            let mut plan = crate::shell::plan(&ring, &tag, across.as_deref().unwrap_or(""));
            if plan.shape != crate::shell::Shape::Flat && ring.len() > crate::model::MAX_ROOF_POINTS {
                plan.notes.push(format!(
                    "its footprint has {} corners, more than the {} a pitched roof holds: a flat roof",
                    ring.len(),
                    crate::model::MAX_ROOF_POINTS
                ));
                plan = crate::shell::Plan { shape: crate::shell::Shape::Flat, gables: Vec::new(), notes: plan.notes };
            }
            let trial = |slope: f64, gables: &[usize]| Roof {
                type_name: String::new(),
                level,
                boundary: ring.clone(),
                courtyards: Vec::new(),
                slope,
                overhang: 0.0,
                gable: false,
                gables: gables.to_vec(),
                slopes: Vec::new(),
                pivot_offsets: Vec::new(),
                offset,
                openings: Vec::new(),
                join: None,
                extrusion: None,
                sketch: Vec::new(),
                params: Default::default(),
                shape: Default::default(),
                framing: None,
                imported: None,
            };
            let mut slope = 0.0;
            if plan.shape != crate::shell::Shape::Flat {
                let wanted_angle = angle.or_else(|| param_number(&ms, "OSM Roof Angle")).filter(|a| *a > 0.0 && *a < 90.0);
                let wanted_height = height.or_else(|| param_number(&ms, "OSM Roof Height")).filter(|h| *h > 0.0);
                // Laid out once at 45 degrees: it shows whether the footprint takes the roof, and how high it peaks (in proportion to the slope's tangent).
                match roof_peak(&s.model, &trial(45.0, &plan.gables)) {
                    Ok(peak45) => {
                        slope = match (wanted_angle, wanted_height) {
                            (Some(a), _) => a,
                            (None, Some(h)) if peak45 > 1e-6 => (h / peak45).atan().to_degrees(),
                            _ => crate::shell::DEFAULT_SLOPE,
                        };
                        if slope > crate::model::MAX_SLOPE {
                            plan.notes
                                .push(format!("a roof of that height needs a slope of {slope:.0}°: cut to {}°", crate::model::MAX_SLOPE));
                            slope = crate::model::MAX_SLOPE;
                        }
                    }
                    Err(why) => plan.notes.push(format!("a pitched roof does not fit this footprint ({why}): a flat roof")),
                }
            }
            let gables = if slope > 0.0 { plan.gables.clone() } else { Vec::new() };
            let mut q = json!({"boundary": ring, "level": level, "offset": offset, "slope": slope, "overhang": 0});
            if !gables.is_empty() {
                q["gables"] = json!(gables);
            }
            let made_roof = self::roof(s, &q)?;
            mark(s, &made_roof["id"], massing::FACE, json!({"mass": mass, "face": "top"}));
            // The walls at a gabled roof's upright ends rise into its gable: their tops follow the roof's underside.
            if !gables.is_empty()
                && let Some(roof_id) = made_roof["id"].as_u64()
            {
                let roof_guid = s.model.guid(roof_id);
                for id in &wall_ids {
                    let on_gable = matches!(s.model.elements.get(*id).and_then(massing::face_of), Some((_, massing::Face::Edge(f))) if gables.contains(&f));
                    if on_gable && let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(*id) {
                        w.attach_top = Some(roof_guid);
                    }
                }
            }
            roof_count += 1;
            report["roof"] = made_roof["id"].clone();
            report["slope"] = json!(slope);
            report["shape"] = json!(if slope == 0.0 {
                "flat"
            } else if gables.is_empty() {
                "hipped"
            } else {
                "gabled"
            });
            mine.extend(plan.notes);
        }
        notes.extend(mine.iter().map(|n| format!("mass {id}: {n}")));
        report["notes"] = json!(mine);
        made.push(report);
    }
    Ok(
        json!({"shells": made, "walls": wall_count, "floors": floor_count, "roofs": roof_count, "doors": door_count, "skipped": skipped, "notes": notes}),
    )
}

/// Element `id`, made by face from a mass, as that mass has it now: what it becomes and whether that is any change; or why it cannot
/// follow (its face is gone, or the mass). None when it was not made by face.
pub(super) fn follow_one(m: &Model, id: Id) -> Option<Result<(Element, bool), String>> {
    let (e, (mass, face)) = m.elements.get(id).and_then(|e| Some((e, massing::face_of(e)?)))?;
    let mut now = e.clone();
    Some(match m.elements.get(mass) {
        Some(Element::Mass(ms)) => match massing::follow(&mut now, ms, m.elements.id(mass).unwrap_or_default(), face) {
            Ok(()) => {
                let changed = now != *e;
                Ok((now, changed))
            }
            Err(why) => Err(format!("{} {id} {why}", e.category())),
        },
        _ => Err(format!("{} {id} was made from mass {mass}, which isn't there", e.category())),
    })
}

pub(super) fn update_by_face(s: &mut Session, p: &Value) -> R {
    let c = "update_by_face";
    let m = &s.model;
    let made_by_face = || m.elements.iter().filter_map(|(id, e)| Some((*id, massing::face_of(e)?)));
    let ids: Vec<Id> = match (absent(p.get("ids")) && absent(p.get("id")), id_opt(c, p, "mass")?) {
        (false, Some(_)) => return Err(bad(c, "give `ids` or `mass`, not both")),
        (true, Some(mass)) => {
            mass_of(c, m, p)?;
            made_by_face().filter(|(_, (of, _))| m.same(*of, mass)).map(|(id, _)| id).collect()
        }
        (false, None) => {
            let ids = ids_param(c, m, p)?;
            if let Some(id) = ids.iter().find(|id| m.elements.get(id).and_then(massing::face_of).is_none()) {
                return Err(bad(c, format!("{id} isn't made by face; `wall_by_face`, `floor_by_face` and `roof_by_face` make them")));
            }
            ids
        }
        (true, None) => made_by_face().map(|(id, _)| id).collect(),
    };
    if ids.is_empty() {
        return Err(bad(
            c,
            "nothing is made by face: `wall_by_face`, `floor_by_face` and `roof_by_face` make walls, floors and roofs that follow a mass",
        ));
    }
    let (mut changed, mut same, mut gone) = (Vec::new(), Vec::new(), Vec::new());
    for id in ids {
        match follow_one(m, id) {
            Some(Ok((_, false))) => same.push(id),
            Some(Ok((now, true))) => changed.push((id, now)),
            Some(Err(why)) => gone.push(why),
            None => {}
        }
    }
    if !gone.is_empty() {
        return Err(bad(c, gone.join("; ")));
    }
    let updated: Vec<Id> = changed.iter().map(|(id, _)| *id).collect();
    for (id, e) in changed {
        s.model_mut().elements.insert(id, e);
    }
    Ok(json!({"updated": updated, "unchanged": same}))
}
