//! `modify`: an element's values, its host, its joins and its tag.

use super::*;

/// The fields that put an element where it is, which `modify` does not change on a pinned element: the desktop's
/// temporary dimensions, level and shape grips and sketch boundaries all go through it. A new placing field goes here.
pub(super) const PLACED_BY: &[&str] = &[
    "start",
    "end",
    "at",
    "point",
    "offset",
    "sill",
    "sill_anchor",
    "elevation",
    "extent",
    "location",
    "reference_offset",
    "arc",
    "angle",
    "mirrored",
    "host",
    "refs",
    "arrow",
    "gables",
    "slope",
    "boundary",
    "sketch",
    "crop",
    "region",
    "view",
    "sheet",
    "work_plane",
    "section_box",
    "pattern_origin",
    "pattern_angle",
    "join",
    "plan_profile",
    "exterior_edges",
    "attach_top",
    "attach_base",
    "trim_top",
    "top_cuts",
    "base_unlinked",
    "base_offset",
    "top_offset",
    "limit_offset",
    "upper_limit",
    "flip_facing",
    "frame_offset",
    "flip_hand",
    "slanted",
    "surround",
    "slant",
    "level",
    "top_level",
    "view_range",
    "graphics",
    "scale",
    "detail",
    "style",
    "visual_style",
    "depth",
    "curve",
    "path",
    "leader",
    "justification",
    "extrusion",
    "length",
    "parent",
];

/// What a floor or a ceiling that follows a room has from the room: `modify` leaves them alone.
pub(super) const FOLLOWED: [&str; 6] = ["boundary", "openings", "sketch", "offset", "level", "type"];

/// Why a floor or a ceiling that follows a room can't be changed that way, and what to do first.
pub(super) fn connected(m: &Model, id: Id, part: crate::model::Part, room: Id, why: &str) -> String {
    let name = match m.elements.get(room) {
        Some(Element::Room(r)) => format!("{} {}", r.number, r.name),
        _ => String::new(),
    };
    format!(
        "{} {id} is connected to room {room} ({}): {why}; disconnect it first (`room_finish {{id: {id}, action: disconnect}}`), \
         or change the room's type",
        part.name(),
        name.trim()
    )
}

pub(super) fn room_finish(s: &mut Session, p: &Value) -> R {
    use crate::model::{Finish, Part};
    let c = "room_finish";
    only(c, p, &["id", "part", "action"])?;
    let m = &s.model;
    let id =
        id_opt(c, p, "id")?.and_then(|g| m.elements.id(g)).ok_or_else(|| bad(c, "`id`, a room or its floor or ceiling, is required"))?;
    let part = match choice(c, p, "part", &["floor", "ceiling", ""], "")? {
        "floor" => Some(Part::Floor),
        "ceiling" => Some(Part::Ceiling),
        _ => None,
    };
    // A floor or a ceiling names its room, and which of the two it is.
    let (room, part) = match (m.elements.get(id), m.finish_of(id), part) {
        (Some(Element::Room(_)), _, Some(part)) => (id, part),
        (Some(Element::Room(_)), _, None) => return Err(bad(c, "`part` is required with a room: floor or ceiling")),
        (_, Some((room, own)), given) if given.is_none_or(|g| g == own) => (room, own),
        (_, Some((_, own)), _) => return Err(bad(c, format!("{id} is its room's {}", own.name()))),
        _ => return Err(bad(c, format!("{id} is not a room, nor a floor or a ceiling connected to one"))),
    };
    let Some(Element::Room(r)) = m.elements.get(room) else { return Err(bad(c, format!("no room {room}"))) };
    let wanted = m.types.room.get(&r.type_name).and_then(|t| t.finish(part)).is_some();
    let now = r.finish(part);
    let then = match (choice(c, p, "action", &["disconnect", "regenerate", ""], "")?, now) {
        ("disconnect", Finish::Connected(_)) => Finish::Disconnected,
        ("disconnect", _) => return Err(bad(c, format!("room {room} has no {} connected to it", part.name()))),
        ("regenerate", Finish::Disconnected) if wanted => Finish::None,
        ("regenerate", Finish::Disconnected) => {
            return Err(bad(c, format!("room {room}'s type `{}` has no {} to make", r.type_name, part.name())));
        }
        ("regenerate", Finish::Connected(g)) => {
            return Err(bad(c, format!("room {room} has its {} already ({}); disconnect it first", part.name(), m.shown(g))));
        }
        ("regenerate", Finish::None) if wanted => {
            return Err(bad(
                c,
                format!("room {room} isn't enclosed, so it has no {} yet: it is made when walls close round it", part.name()),
            ));
        }
        ("regenerate", Finish::None) => return Err(bad(c, format!("room {room}'s type `{}` has no {}", r.type_name, part.name()))),
        _ => return Err(bad(c, "`action` is required: disconnect or regenerate")),
    };
    let was = now.connected().and_then(|g| m.elements.id(g));
    if let Some(Element::Room(r)) = s.model_mut().elements.get_mut(room) {
        *r.finish_mut(part) = then;
    }
    Ok(
        json!({"room": room, "part": part.name(), "was": was, "state": if then == Finish::Disconnected { "disconnected" } else { "regenerating" }}),
    )
}

pub(super) fn pick_new_host(s: &mut Session, p: &Value) -> R {
    let c = "pick_new_host";
    only(c, p, &["id", "wall", "offset"])?;
    if s.editing_group().is_some() {
        return Err(bad(c, "Pick New Host is unavailable while editing a group; finish or cancel Edit Group first"));
    }
    let required = |key| p.get(key).ok_or_else(|| bad(c, format!("`{key}` is required")));
    let id = element_id(c, &s.model, required("id")?)?;
    let wall = element_id(c, &s.model, required("wall")?)?;
    let offset = num(c, p, "offset")?.ok_or_else(|| bad(c, "`offset` in mm from the target wall's start is required"))?;
    crate::rehost::target(&s.model, id, wall).map_err(|e| bad(c, e))?;
    let host = s.model.guid(wall);
    modify(s, &json!({"id": id, "host": host, "offset": offset}))
}

/// A change of reference alone preserves the insertion height, separately for each selected opening.
/// A supplied offset is measured from the new reference, or from the current one if it stays.
fn edit_sill_anchor(m: &Model, o: &mut Opening, value: &Value) -> Result<(), String> {
    let c = "modify";
    if value.is_null() {
        o.sill_anchor = None;
        return Ok(());
    }
    if !value.is_object() {
        return Err(bad(c, "sill_anchor takes a level, an offset, or null for the wall base"));
    }
    only(c, value, &["level", "offset"])?;
    let level = match value.get("level") {
        Some(Value::Null) => return Err(bad(c, "use sill_anchor: null to measure from the wall base")),
        Some(_) => Some(level_param(c, m, value, "level")?),
        None => o.sill_anchor.map(|a| a.level),
    };
    let offset = num(c, value, "offset")?;
    if offset.is_none() && (value.get("offset").is_some() || value.get("level").is_none()) {
        return Err(bad(c, "sill_anchor requires a level or a numeric offset in mm"));
    }
    let Some(level) = level else {
        // An existing wall-relative insert edited by offset only.
        if let Some(offset) = offset {
            o.sill = offset;
        }
        return Ok(());
    };
    let wall = m.wall(o.host).ok_or_else(|| bad(c, "missing opening host"))?;
    if offset.is_none() && o.sill_anchor.is_some_and(|a| a.level == level) {
        return Ok(());
    }
    let anchor = crate::model::SillAnchor { level, offset: offset.unwrap_or_else(|| m.own_base(wall) + o.sill - m.elevation(level)) };
    if offset.is_some() {
        o.sill = anchor.relative(m, wall);
    }
    o.sill_anchor = Some(anchor);
    Ok(())
}

pub(super) fn modify(s: &mut Session, p: &Value) -> R {
    let c = "modify";
    let fields = p.as_object().ok_or_else(|| bad(c, "params must be {id | ids, …fields}"))?;
    let roof_mode = string(c, p, "roof_slope_mode")?;
    if roof_mode.as_deref().is_some_and(|mode| !matches!(mode, "inherited" | "all")) {
        return Err(bad(c, "`roof_slope_mode` must be `inherited` or `all`"));
    }
    let allow_eave = flag(c, p, "allow_eave_change")?;
    if (roof_mode.is_some() || fields.contains_key("allow_eave_change")) && !fields.contains_key("slope") {
        return Err(bad(c, "roof pitch choices require `slope`"));
    }
    if roof_mode.as_deref() == Some("all") && fields.contains_key("slopes") {
        return Err(bad(c, "give `roof_slope_mode: all` or explicit `slopes`, not both"));
    }
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    let mut edited = Vec::new();
    let mut rescaled = Vec::new();
    // Footings the command changes itself, and the ones that follow their wall's base as it goes up or down.
    let moving_footings: Vec<Id> =
        ids.iter().copied().filter(|id| m.elements.get(*id).is_some_and(|e| e.category() == "stripfooting")).collect();
    let mut following: Vec<(Id, Element)> = Vec::new();
    let mut section_updates: Vec<(Id, Element)> = Vec::new();
    // Systems put on another type: their already-generated members are laid again from the new rule.
    let mut regenerate: Vec<Id> = Vec::new();
    for &id in &ids {
        if m.is_pinned(id)
            && let Some(k) = fields.keys().find(|k| PLACED_BY.contains(&k.as_str()))
        {
            return Err(bad(
                c,
                format!("{} {id} is pinned: `unpin` it first to change `{k}`", m.elements.get(id).map_or("element", Element::category)),
            ));
        }
        let e = m.elements.get(id).ok_or_else(|| bad(c, format!("no element {id}")))?;
        if (roof_mode.is_some() || fields.contains_key("allow_eave_change")) && !matches!(e,Element::Roof(r) if r.extrusion.is_none()) {
            return Err(bad(c, "roof pitch choices apply only to footprint roofs"));
        }
        // A room's floor and ceiling are its room's: `room_finish` lets one go or makes it again, and one that follows a
        // room is where and what the room's type says.
        if matches!(e, Element::Room(_))
            && let Some(k) = ["floor", "ceiling"].into_iter().find(|k| fields.contains_key(*k))
        {
            return Err(bad(c, format!("room {id}: its `{k}` is made by its type; use `room_finish` to disconnect it or make it again")));
        }
        if let Some((room, part)) = m.finish_of(id)
            && let Some(k) = FOLLOWED.iter().find(|k| fields.contains_key(**k))
        {
            return Err(bad(c, connected(m, id, part, room, &format!("its `{k}` is its room's"))));
        }
        // A group's members and levels are its type's: they change in Edit Group, and with its level.
        if crate::groups::instance(e).is_some()
            && let Some(k) = ["members", "levels"].into_iter().find(|k| fields.contains_key(*k))
        {
            return Err(bad(c, format!("{} {id}: its `{k}` follow its type; change them in Edit Group (`edit_group`)", e.category())));
        }
        if fields.contains_key("sill_anchor") {
            if !matches!(e, Element::Door(_) | Element::Window(_)) {
                return Err(bad(c, "sill_anchor applies only to doors and windows"));
            }
            if fields.contains_key("sill") || fields.contains_key("host") {
                return Err(bad(c, "change sill_anchor separately from sill or host"));
            }
        }
        // Published content and file permissions are changed only by the
        // corresponding drawing commands. Ordinary edits keep the same source.
        let protected: &[&str] = match e {
            Element::Viewport(_) => &["drawing", "external_only", "manual_update", "view"],
            Element::Image(_) => &["external_only", "manual_update", "source_size", "path", "picture", "page"],
            _ => &[],
        };
        if let Some(key) = protected.iter().find(|k| fields.contains_key(**k)) {
            return Err(bad(c, format!("use drawing_update to change {key}")));
        }
        let mut v = serde_json::to_value(e).map_err(|e| bad(c, e))?;
        let obj = v.as_object_mut().ok_or_else(|| bad(c, format!("element {id} can't be edited")))?;
        for (k, val) in fields {
            let val = match k.as_str() {
                "id" | "ids" | "roof_slope_mode" | "allow_eave_change" | "sill_anchor" => continue,
                "contacts" if matches!(e, Element::Beam(_)) => {
                    let beams = val.as_array().ok_or_else(|| bad(c, "contacts requires a list of through beams"))?;
                    let references = beams.iter().map(|q| element_id(c, m, q).map(|id| m.guid(id))).collect::<Result<Vec<_>, _>>()?;
                    json!(references)
                }
                "solid_cuts" | "upward_cuts"
                    if matches!(e, Element::Floor(_))
                        || (k == "solid_cuts"
                            && matches!(
                                e,
                                Element::Component(_) | Element::Wall(_) | Element::Beam(_) | Element::Shell(_) | Element::Morph(_)
                            )) =>
                {
                    let cuts = val.as_array().ok_or_else(|| bad(c, format!("{k} requires a list of cutting elements")))?;
                    let references = cuts.iter().map(|q| element_id(c, m, q).map(|id| m.guid(id))).collect::<Result<Vec<_>, _>>()?;
                    json!(references)
                }
                // A wall put on another of its lines: what stays where it is ([`modify`]'s notes).
                "keep" if matches!(e, Element::Wall(_)) => match val.as_str() {
                    Some("line" | "body") => continue,
                    _ => return Err(bad(c, format!("wall {id}: `keep` is `line` (its location line stays, the wall moves) or `body`"))),
                },
                // A note's own lettering, laid over what letters it now; another type letters it by itself again.
                "lettering" if matches!(e, Element::Text(_)) => {
                    if val.is_null() {
                        obj.remove(k);
                        continue;
                    }
                    let Element::Text(n) = e else { continue };
                    let base = match fields.get("type").and_then(Value::as_str) {
                        Some(t) => m.text_types.get(t).cloned().unwrap_or_default(),
                        None => m.note_lettering(n).into_owned(),
                    };
                    let own = super::note_types::own_lettering(c, val, &base)?;
                    obj.insert(k.clone(), serde_json::to_value(own).map_err(|e| bad(c, e))?);
                    continue;
                }
                "type" if matches!(e, Element::Text(_)) && !fields.contains_key("lettering") => {
                    obj.remove("lettering");
                    val.clone()
                }
                // An image's height, and a PDF's scale (1 : n, its paper's size n times), set its width: it keeps its aspect.
                "height" | "scale" if matches!(e, Element::Image(_)) => {
                    let Element::Image(im) = e else { continue };
                    let n = val
                        .as_f64()
                        .filter(|n| n.is_finite() && *n > 0.0)
                        .ok_or_else(|| bad(c, format!("image {id}: `{k}` is a number above 0, not {val}")))?;
                    let width = match k.as_str() {
                        "height" => im.height(m).filter(|h| *h > 0.0).map(|h| n * im.width / h),
                        _ => im.paper(m).map(|[w, _]| n * w),
                    };
                    let width = width.ok_or_else(|| bad(c, format!("image {id} is no PDF's page: give its `width`")))?;
                    obj.insert("width".into(), json!(width));
                    continue;
                }
                "body" if matches!(e, Element::Morph(_)) => {
                    obj.insert(k.clone(), val.clone());
                    continue;
                }
                // A shell's lines are said whole, not laid over what they were; how it is swept too, where that is another way.
                "profile" | "outline" if matches!(e, Element::Shell(_)) => {
                    obj.insert(k.clone(), val.clone());
                    continue;
                }
                "sweep" if matches!(e, Element::Shell(_)) => {
                    let was = obj.get("sweep").and_then(|s| s.get("kind")).cloned();
                    let whole = val.get("second").is_some() || val.get("kind").is_some_and(|k| Some(k) != was.as_ref());
                    if whole {
                        obj.insert(k.clone(), val.clone());
                        continue;
                    }
                    val.clone()
                }
                // How far an extruded one goes, the way it goes.
                "length" if matches!(e, Element::Shell(_)) => {
                    let Element::Shell(crate::shells::Shell { sweep: crate::shells::Sweep::Extruded { along }, .. }) = e else {
                        return Err(bad(c, format!("shell {id} isn't extruded: it has no `length`")));
                    };
                    let now = crate::view3d::dot(*along, *along).sqrt();
                    let to = val.as_f64().filter(|v| v.is_finite() && *v > 0. && now > 0.);
                    let to = to.ok_or_else(|| bad(c, format!("shell {id}: `length` is a length above 0, not {val}")))?;
                    obj.insert("sweep".into(), json!({"kind": "extruded", "along": along.map(|v| v * to / now)}));
                    continue;
                }
                // A component's Offset from Host: its host's offset on a plane, else its height over its level. Its Work Plane
                // is what it is on, said, changed with `edit_work_plane`.
                "offset_from_host" if matches!(e, Element::Component(_)) => {
                    match obj.get_mut("host").and_then(Value::as_object_mut) {
                        Some(host) => host.insert("offset".into(), val.clone()),
                        None => obj.insert("offset".into(), val.clone()),
                    };
                    continue;
                }
                "work_plane" if matches!(e, Element::Component(_)) && json!(m.work_plane_name_of(e)) == *val => continue,
                "category" if obj.get("category") == Some(val) => continue,
                "category" => return Err(bad(c, "`category` can't change; delete the element and create another")),
                "level" | "top_level" if val.is_string() => json!(level_param(c, m, p, k)?),
                // A sheet's title block is an object placed on it, and its values of parameters its `params`.
                "title_block" if matches!(e, Element::Sheet(_)) => {
                    return Err(bad(c, "a sheet's title block is an object placed on it: change it with `title_block {sheet, type}`"));
                }
                "fields" if matches!(e, Element::Sheet(_)) => {
                    return Err(bad(c, "a sheet's values are its `params`, of the project parameters for sheets"));
                }
                // A sheet's orientation as `sheet` takes it: landscape (the default) or portrait.
                "orientation" if matches!(e, Element::Sheet(_)) => json!(sheet_orientation(c, val)?),
                _ => val.clone(),
            };
            let key = if matches!(e, Element::Component(_) | Element::Annotation(_) | Element::Door(_) | Element::Window(_)) {
                match k.as_str() {
                    "type" => "variant",
                    "params" => "values",
                    key => key,
                }
            } else {
                k.as_str()
            };
            if key != k && fields.contains_key(key) {
                return Err(bad(c, format!("duplicate field `{key}`")));
            }
            match obj.get_mut(key) {
                // Into a field that is an object (a plan's view range), the new one merges.
                Some(old) if key == "view_range" => merge_range(old, &val),
                Some(old) if old.is_object() && val.is_object() => merge(old, &val),
                _ => {
                    let mut new = Value::Null;
                    merge(&mut new, &val);
                    obj.insert(key.to_owned(), new);
                }
            }
        }
        let mut e2 = serde_json::from_value::<Element>(v).map_err(|e| bad(c, format!("element {id}: {e}")))?;
        if let Some(anchor) = fields.get("sill_anchor")
            && let Element::Door(o) | Element::Window(o) = &mut e2
        {
            edit_sill_anchor(m, o, anchor)?;
        }
        if fields.contains_key("sill")
            && let Element::Door(o) | Element::Window(o) = &mut e2
            && let Some(a) = &mut o.sill_anchor
            && let Some(w) = m.wall(o.host)
        {
            a.offset = m.own_base(w) + o.sill - m.elevation(a.level);
        }
        if let Some(edits) = fields.get("values").or_else(|| fields.get("params")).and_then(Value::as_object)
            && let Some((key, variant)) = e2.object_ref()
            && let Some(object) = m.objects.get(key).filter(|f| f.has_input_rules())
        {
            let same = e.object_ref() == Some((key, variant));
            let empty = BTreeMap::new();
            let local = e.params().filter(|_| same).unwrap_or(&empty);
            // Nulls on a replacement detach the previous object's overrides.
            let changed = edits.iter().filter(|(_, v)| same || !v.is_null());
            object.check_input_edits(variant, local, changed).map_err(|why| bad(c, format!("element {id}: {why}")))?;
            if same && let (Element::Door(old) | Element::Window(old), Element::Door(new) | Element::Window(new)) = (e, &mut e2) {
                m.fit_opening_inputs(old, &mut new.params, |name| edits.contains_key(name));
            }
        }
        if let Element::Wall(w) = &mut e2
            && fields.contains_key("attach_top")
            && !fields.contains_key("trim_top")
        {
            w.trim_top = false;
        }
        // Changing the datum alone must not move the wall. A supplied offset
        // is already expressed in the new datum.
        if let (Element::Wall(old), Element::Wall(new)) = (e, &mut e2)
            && new.base_unlinked != old.base_unlinked
            && !fields.contains_key("base_offset")
        {
            new.base_offset = m.own_base(old) - if new.base_unlinked { 0. } else { m.elevation(new.level) };
        }
        // A Framing System put on another of its types takes the type's kind and rule; its contour and members stay.
        if let (Element::FramingSystem(old), Element::FramingSystem(new)) = (e, &mut e2)
            && (old.type_name != new.type_name || fields.contains_key("type"))
            && !new.type_name.is_empty()
            && let Some(t) = m.types.framing_system.get(&new.type_name)
        {
            if t.framing_type.as_deref().unwrap_or("").trim().is_empty() {
                return Err(bad(
                    c,
                    format!("the Framing System type `{}` has no Framing Rule; edit it and choose one first", new.type_name),
                ));
            }
            new.rule = t.rule(m);
            let system = m.guid(id);
            for (mid, me) in &m.elements {
                let Element::FramingMember(mb) = me else { continue };
                if mb.system != Some(system) {
                    continue;
                }
                let Some(section) = t.sections.get(mb.role.name()) else { continue };
                let mut mb = mb.clone();
                mb.width = section.width;
                mb.depth = section.depth;
                mb.plies = section.plies;
                mb.plies_axis = section.plies_axis;
                mb.material = section.material.clone();
                mb.density = section.density;
                section_updates.push((*mid, Element::FramingMember(mb)));
            }
            regenerate.push(id);
        }
        if let (Element::Roof(old), Element::Roof(next)) = (e, &mut e2)
            && old.extrusion.is_none()
            && next.extrusion.is_none()
            && fields.contains_key("slope")
        {
            *next = m.roof_with_pitch(next, next.slope, roof_mode.as_deref() == Some("all"))?;
            let individual = m.roof_pitch_summary(old)?.individual || m.roof_pitch_summary(next)?.individual;
            if old.slope != next.slope && individual {
                let delta = m.roof_eave_height(next) - m.roof_eave_height(old);
                if roof_mode.is_none() {
                    return Err(bad(
                        c,
                        format!(
                            "roof {id}: choose `roof_slope_mode` (`inherited` keeps individual pitches; `all` changes all defining pitches). Eave height change: {delta:+.3} mm"
                        ),
                    ));
                }
                if delta.abs() > 1e-6 && !allow_eave {
                    return Err(bad(
                        c,
                        format!("roof {id}: eave height changes by {delta:+.3} mm; accept with `allow_eave_change: true` or cancel"),
                    ));
                }
            }
        }
        // A near clip of 0 is the view's line, which a file leaves out: kept as none. A negative or NaN one is left for
        // the model to refuse.
        if let Element::Section(section) | Element::Elevation(section) = &mut e2 {
            section.near = section.near.filter(|n| *n != 0.0);
        }
        // A note's new text keeps its runs on what didn't change, unless it is given runs of its own.
        if let (Element::Text(old), Element::Text(n)) = (e, &mut e2)
            && old.text != n.text
            && !fields.contains_key("runs")
        {
            n.runs = crate::text::remap(&old.text, &n.text, &old.runs);
        }
        // Another anchor point holds the block where it is.
        if let (Element::Text(old), Element::Text(n)) = (e, &mut e2)
            && old.anchor != n.anchor
            && !fields.contains_key("at")
        {
            n.at = crate::render::note_anchored(m, &Note { angle: n.angle, ..old.clone() }, n.anchor);
        }
        // What the whole note is given, its parts take too.
        if let Element::Text(n) = &mut e2
            && fields.contains_key("align")
            && !fields.contains_key("runs")
        {
            n.runs.iter_mut().for_each(|r| r.align = None);
        }
        if let (Element::Text(n), Some(own)) = (&mut e2, fields.get("lettering").and_then(Value::as_object))
            && !fields.contains_key("runs")
        {
            for r in &mut n.runs {
                for key in own.keys() {
                    match key.as_str() {
                        "font" => r.font = None,
                        "size" => r.size = None,
                        "bold" => r.bold = None,
                        "italic" => r.italic = None,
                        "underline" => r.underline = None,
                        "strike" => r.strike = None,
                        "pen" | "color" => r.pen = None,
                        "line_spacing" => {
                            if let Some(p) = &mut r.paragraph {
                                Arc::make_mut(p).line_spacing = None;
                            }
                        }
                        _ => {}
                    }
                }
            }
            n.runs.retain(|r| !r.format().is_empty());
        }
        if let (Element::Image(old), Element::Image(new)) = (e, &mut e2) {
            new.linked_image.clone_from(&old.linked_image);
        }
        if let (Element::Viewport(old), Element::Viewport(new)) = (e, &mut e2) {
            if old.manual_update
                && (new.scale != old.scale || new.follow_scale != old.follow_scale || new.crop != old.crop || new.polygon != old.polygon)
            {
                return Err(bad(c, "switch to automatic updates before changing the scale or crop of a stored drawing"));
            }
            new.angle = crate::model::normalize_angle(new.angle);
            if !old.manual_update && new.follow_scale && (!old.follow_scale || fields.get("follow_scale") == Some(&Value::Bool(true))) {
                // Told to follow (again), it takes its view's scale now, not at the view's next change, whatever `scale` is
                // given with it.
                new.scale = graphics::scale_of(m, new.view);
            } else if new.scale != old.scale {
                // A viewport given a scale of its own keeps it: its view's scale no longer moves it.
                new.follow_scale = false;
            }
        }
        if let (Element::Sheet(old), Element::Sheet(new)) = (e, &mut e2)
            && (new.size != old.size || new.orientation != old.orientation)
        {
            new.master = None;
        }
        graphics::check_followed(m, e, &e2).map_err(|err| bad(c, format!("element {id}: {err}")))?;
        // A strip footing glued to the wall keeps its top on the wall's base: raised or lowered along its level
        // (its `base_offset` or the level's), the footing rises or falls with it. A footing changed by hand is
        // soon no footing of that wall: the condition is read again from the geometry.
        if let (Element::Wall(old), Element::Wall(w)) = (e, &e2) {
            let (before, after) = (m.base_z(old), m.base_z(w));
            if (after - before).abs() > 1e-9 {
                for (fid, fid_wall) in crate::glue::footings_of(m, &[id]) {
                    if fid_wall != id || moving_footings.contains(&fid) {
                        continue;
                    }
                    let Some(r) = m.run_of(fid) else { continue };
                    if let Some(on) = crate::glue::on_base(m, r, "stripfooting", after)
                        && let Some(e) = Element::of_run("stripfooting", on)
                    {
                        following.push((fid, e));
                    }
                }
            }
        }
        // A wall put on another of its lines keeps its line where it is, and moves across it, as its joins keep their
        // corners (`walls::ends_meet`); with `keep: body` the wall stays where it is and its line moves across it instead.
        if let (Element::Wall(old), Element::Wall(w)) = (e, &mut e2)
            && (old.location != w.location || old.reference_offset != w.reference_offset)
            && fields.get("keep").and_then(Value::as_str) == Some("body")
            && !fields.contains_key("start")
            && !fields.contains_key("end")
        {
            let original = Wall { location: old.location, reference_offset: old.reference_offset, ..w.clone() };
            let (before, after) = (walls::faces(m, &original).0, walls::faces(m, w).0);
            let axis = w.axis();
            if axis.arc().is_some_and(|(_, r, _, sweep)| r - sweep.signum() * (before - after) <= 0.) {
                return Err(bad(c, format!("wall {id}: its new line would cross the centre of its arc")));
            }
            let length = axis.length();
            (w.start, w.end) = (micron(axis.at(0.0, before - after)), micron(axis.at(length, before - after)));
            // Along an arc, its doors' and windows' offsets grow or shrink with it.
            let k = w.axis().length() / length.max(1e-9);
            if (k - 1.0).abs() > 1e-12 {
                for (oid, oe) in &m.elements {
                    if let Element::Door(o) | Element::Window(o) = oe
                        && m.same(o.host, id)
                    {
                        let mut o = o.clone();
                        o.offset *= k;
                        rescaled.push((*oid, if matches!(oe, Element::Door(_)) { Element::Door(o) } else { Element::Window(o) }));
                    }
                }
            }
        }
        edited.push((id, e2));
    }
    edited.extend(rescaled);
    edited.extend(section_updates);
    // A footing under a wall raised or lowered goes with it, unless the command set the footing itself.
    for (fid, e) in following {
        if !ids.contains(&fid) {
            edited.retain(|(id, _)| *id != fid);
            edited.push((fid, e));
        }
    }
    // A turned viewport may reach past the paper, as `place` says; report the first that does.
    let warning = edited.iter().find_map(|(_, e)| match e {
        Element::Viewport(v) => sheet::placement_warning(&s.model, v),
        _ => None,
    });
    let m = s.model_mut();
    for (id, e) in edited {
        m.elements.insert(id, e);
    }
    for id in regenerate {
        // A system that already had generated members follows its new type; one that had none waits for `generate`.
        let m = &*s.model;
        let generated = m
            .elements
            .iter()
            .any(|(_, e)| matches!(e, Element::FramingMember(mb) if mb.system == Some(m.guid(id)) && mb.key.starts_with("auto/")));
        if !generated {
            continue;
        }
        let guid = m.guid(id);
        let specs = match m.elements.get(id) {
            Some(Element::FramingSystem(sys)) => auto_members(m, sys, guid).0,
            _ => continue,
        };
        apply_auto_members(s.model_mut(), id, specs);
    }
    match (p.get("ids"), ids.as_slice()) {
        (None, [one]) => Ok(element_json(&s.model, *one)),
        _ => {
            let mut out = json!({"modified": ids});
            if let Some(w) = warning {
                out["warning"] = json!(w);
            }
            Ok(out)
        }
    }
}

pub(super) fn match_properties(s: &mut Session, p: &Value) -> R {
    let c = "match_properties";
    let m = &s.model;
    let from = element_id(c, m, p.get("from").ok_or_else(|| bad(c, "`from` (an element id or GUID) is required"))?)?;
    let source = m.elements.get(from).ok_or_else(|| bad(c, format!("no element {from}")))?;
    let v = serde_json::to_value(source).map_err(|e| bad(c, e))?;
    let typ = v
        .get("variant")
        .or_else(|| v.get("type"))
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| bad(c, format!("element {from} has no type")))?;
    let mut fields = json!({"type": typ});
    if let Some(object) = v.get("object").and_then(Value::as_str) {
        fields["object"] = json!(object);
    }
    let (matched, skipped): (Vec<Id>, Vec<Id>) = ids_param(c, m, p)?
        .into_iter()
        .filter(|id| *id != from)
        .partition(|id| m.elements.get(*id).is_some_and(|e| e.category() == source.category()));
    if matched.is_empty() {
        return Err(bad(c, format!("none of the elements is in the category of element {from} ({})", source.category())));
    }
    fields["ids"] = json!(matched);
    modify(s, &fields)?;
    Ok(json!({"modified": matched, "skipped": skipped}))
}

pub(super) fn pin(s: &mut Session, p: &Value) -> R {
    let c = "pin";
    let ids = ids_param(c, &s.model, p)?;
    let added: Vec<Guid> = ids.iter().filter(|id| !s.model.is_pinned(**id)).map(|id| s.model.guid(*id)).collect();
    if !added.is_empty() {
        s.model_mut().pinned.extend(added);
    }
    Ok(json!({"pinned": ids}))
}

pub(super) fn unpin(s: &mut Session, p: &Value) -> R {
    let c = "unpin";
    let ids = ids_param(c, &s.model, p)?;
    let removed: Vec<Guid> = ids.iter().filter(|id| s.model.is_pinned(**id)).map(|id| s.model.guid(*id)).collect();
    if !removed.is_empty() {
        let m = s.model_mut();
        for g in removed {
            m.pinned.remove(&g);
        }
    }
    Ok(json!({"unpinned": ids}))
}

/// `patch` merged into `into`, as JSON Merge Patch (RFC 7386) does: objects merge key by key, a
/// null removes its key, anything else replaces what was there.
pub(super) fn merge(into: &mut Value, patch: &Value) {
    let Value::Object(b) = patch else {
        *into = patch.clone();
        return;
    };
    // Into what isn't an object yet, a new one: its nulls are values taken away, never kept.
    if !into.is_object() {
        *into = Value::Object(Map::new());
    }
    if let Value::Object(a) = into {
        for (k, v) in b {
            if v.is_null() {
                a.remove(k);
            } else {
                merge(a.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
    }
}

/// A base is one choice. Switching from a level GUID to a relative
/// count (or back) must replace the tagged value, not combine its keys.
pub(super) fn merge_range(into: &mut Value, patch: &Value) {
    if let Some(fields) = into.as_object_mut() {
        for key in ["top_from", "bottom_from", "depth_from"] {
            if patch.get(key).is_some() {
                fields.remove(key);
            }
        }
    }
    merge(into, patch);
}

/// Where `mo` takes the heads of the tags among `ids`.
pub(super) fn tag_heads(m: &Model, ids: &[Id], mo: &Motion) -> Vec<(Id, P2)> {
    ids.iter()
        .filter_map(|id| match m.elements.get(id) {
            Some(Element::Tag(t)) => Some((*id, (mo.map)(m.anchor(t.host)? + t.offset))),
            _ => None,
        })
        .collect()
}

/// Tag `id`, its head put at `head` whatever its door or window did.
pub(super) fn place_tag(m: &mut Model, id: Id, head: P2) {
    let Some(Element::Tag(t)) = m.elements.get(id) else { return };
    let Some(a) = m.anchor(t.host) else { return };
    if let Some(Element::Tag(t)) = m.elements.get_mut(id) {
        t.offset = micron(head - a);
    }
}

/// How many walls and runs that join have an end at `at` at heights `(lo, hi)`: the arms of the node
/// there. Three or more is a corner where several elements meet, not one element simply carrying on
/// under another.
pub(super) fn arms_at(m: &Model, at: P2, (lo, hi): (f64, f64)) -> usize {
    m.elements
        .values()
        .filter(|e| match e {
            Element::Wall(w) => {
                w.join && (w.start.dist(at) <= TOL || w.end.dist(at) <= TOL) && m.base_z(w) <= hi + TOL && lo - TOL <= m.top_z(w)
            }
            e => e.run().is_some_and(|r| {
                r.join
                    && (r.start.dist(at) <= TOL || r.end.dist(at) <= TOL)
                    && m.run_geom(e).is_some_and(|g| {
                        let (rlo, rhi) = g.z_span();
                        rlo <= hi + TOL && lo - TOL <= rhi
                    })
            }),
        })
        .count()
}

/// Whether two lines run the same way, so that one carries on under the other rather than meeting it
/// at a corner.
pub(super) fn same_way(a: (P2, P2), b: (P2, P2)) -> bool {
    let (u, v) = (a.1 - a.0, b.1 - b.0);
    u.length() > TOL && v.length() > TOL && u.unit().cross(v.unit()).abs() <= 1e-9
}

/// The line of the first of `candidates` that `line_of` gives one for and whose span holds `was`, within `TOL`: the
/// staying wall or run a taken end lay on, along which that end slides to the new crossing.
pub(super) fn host_line(
    was: P2,
    candidates: impl IntoIterator<Item = Id>,
    line_of: impl FnMut(Id) -> Option<(P2, P2)>,
) -> Option<(P2, P2)> {
    candidates.into_iter().filter_map(line_of).find(|&(a, b)| geom::dist_to_segment(was, a, b) <= TOL)
}

/// The components on the faces of elements `ids` (Place on Face): those on a floor's, a ceiling's or a roof's, which a
/// command taking their host whole takes too; and those on a wall's side, which their wall takes by itself.
pub(super) fn face_hosted(m: &Model, ids: &[Id]) -> (Vec<Id>, Vec<Id>) {
    let lookup = m.lookup();
    let (mut slabs, mut sides) = (Vec::new(), Vec::new());
    for &id in ids {
        let Some(e) = m.elements.get(id) else { continue };
        if !matches!(e.category(), "wall" | "floor" | "ceiling" | "roof") {
            continue;
        }
        let g = m.guid(id);
        for r in lookup.referrers(&g) {
            if let Some(Element::Component(cp)) = m.elements.get(r)
                && let Some(Hosted { host: HostRef::Face { element, .. }, .. }) = cp.host
                && element == g
            {
                if e.category() == "wall" { sides.push(r) } else { slabs.push(r) }
            }
        }
    }
    (slabs, sides)
}

/// Component `e`, on a wall's side, as it is once its wall is mirrored, which runs back the other way: as far from the
/// wall's other end, turned the other way on the face and mirrored.
pub(super) fn side_mirrored(m: &Model, e: &Element) -> Option<Element> {
    let Element::Component(cp) = e else { return None };
    let mut cp = cp.clone();
    let h = cp.host.as_mut()?;
    let length = (m.wall(h.host.guid())?).axis().length();
    h.uv[0] = length - h.uv[0];
    cp.angle = 180.0 - cp.angle + 0.0;
    cp.mirrored = !cp.mirrored;
    Some(Element::Component(cp))
}

/// The doors and windows whose host is one of `hosts`, in order of id: what a wall carries when it moves or turns round.
/// Found among what points at each host in the model's lookup, not among every element.
pub(super) fn hosted_openings(m: &Model, hosts: &BTreeSet<Guid>) -> Vec<Id> {
    if hosts.is_empty() {
        return Vec::new();
    }
    let lookup = m.lookup();
    let mut out: Vec<Id> = hosts
        .iter()
        .flat_map(|g| lookup.referrers(g))
        .filter(|id| matches!(m.elements.get(*id), Some(Element::Door(o) | Element::Window(o)) if hosts.contains(&o.host)))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}
