//! Sections, elevations, detail views, sheets, title blocks and layouts.

use super::*;

pub(super) fn section(s: &mut Session, p: &Value) -> R {
    let c = "section";
    let (start, end, near, depth) = (point_req(c, p, "start")?, point_req(c, p, "end")?, num(c, p, "near")?, num(c, p, "depth")?);
    // 0 is its line, which a file leaves out: kept as none. A negative or NaN near is left for the model to refuse.
    let near = near.filter(|n| *n != 0.0);
    let name = match string(c, p, "name")? {
        Some(n) => n,
        None => s.model.free_view_name(s.model.language.word("Section"), true),
    };
    let m = &s.model;
    let type_name = match name_param(c, p, "type")? {
        Some(t) if m.section_types.contains_key(&t) => Some(t),
        Some(t) => return Err(bad(c, format!("there's no section type `{t}`; `section_type` lists them"))),
        None => None,
    };
    // A project that adopts the standard's annotation types gives a new section its adopted type.
    let type_name = type_name.or_else(|| m.adopt_dimension_types.then(|| m.adopted_section_type_name()).flatten());
    let t = type_name
        .as_ref()
        .and_then(|n| m.section_types.get(n))
        .or_else(|| crate::headings::default_section_type(&m.section_types).and_then(|n| m.section_types.get(n)))
        .cloned()
        .unwrap_or_default();
    let number = match string(c, p, "number")? {
        Some(n) => Some(n),
        None if t.numbering.mode == crate::headings::NumberingMode::Auto => {
            Some(t.numbering.next.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| m.next_section_number()))
        }
        None => None,
    };
    let v = Section {
        name: name.clone(),
        type_name: type_name.clone(),
        number: number.clone(),
        start,
        end,
        near,
        depth,
        crop: None,
        crop_visible: true,
        reference: None,
        mark: None,
        graphics: Graphics::default(),
        underlay: None,
        scope_box: None,
    };
    let heading_text = m.section_heading_text(&v);
    let shown_type = type_name.or_else(|| crate::headings::default_section_type(&m.section_types).cloned());
    let id = s.model_mut().insert(Element::Section(v));
    Ok(json!({"id": id, "name": name, "number": number, "type": shown_type, "heading_text": heading_text}))
}

pub(super) fn elevation(s: &mut Session, p: &Value) -> R {
    let c = "elevation";
    let m = &s.model;
    let (near, depth, name, at) = (num(c, p, "near")?, num(c, p, "depth")?, string(c, p, "name")?, point_opt(c, p, "at")?);
    // 0 is its line, which a file leaves out: kept as none. A negative or NaN near is left for the model to refuse.
    let near = near.filter(|n| *n != 0.0);
    let facing = match string(c, p, "facing")? {
        Some(f) => Some(Facing::parse(&f).ok_or_else(|| bad(c, format!("`facing` is north, south, east or west, not `{f}`")))?),
        None => None,
    };
    let type_name = match name_param(c, p, "type")? {
        Some(t) if m.elevation_types.contains_key(&t) => Some(t),
        Some(t) => return Err(bad(c, format!("there's no elevation type `{t}`; `elevation_type` lists them"))),
        None => None,
    };
    // A project that adopts the standard's annotation types gives a new elevation its adopted type.
    let type_name = type_name.or_else(|| m.adopt_dimension_types.then(|| m.adopted_elevation_type_name()).flatten());
    let t = type_name
        .as_ref()
        .and_then(|n| m.elevation_types.get(n))
        .or_else(|| crate::headings::default_elevation_type(&m.elevation_types).and_then(|n| m.elevation_types.get(n)))
        .cloned()
        .unwrap_or_default();
    let number = string(c, p, "number")?;
    let shown_type = type_name.clone().or_else(|| crate::headings::default_elevation_type(&m.elevation_types).cloned());
    let nothing = || bad(c, "there are no walls or floors to look at; draw some, or give `start` and `end`");
    // The line it looks at: an element's edge, or one given.
    let reference = match (p.get("on").filter(|v| !v.is_null()), p.get("reference").filter(|v| !v.is_null())) {
        (Some(_), Some(_)) => return Err(bad(c, "give `on` or `reference`, not both")),
        (None, None) => None,
        (on, given) => {
            let at = at.ok_or_else(|| bad(c, "`at` [x, y] is required with `on` or `reference`: the side to look from"))?;
            let line = match (on, given) {
                (Some(on), _) => {
                    let g = serde_json::from_value::<Guid>(on.clone())
                        .map_err(|_| bad(c, format!("`on` is an element's id or GUID, not {on}")))?;
                    // The project's element, or a link's, in the model the views draw.
                    let seen = if s.model.elements.id(g).is_some() { Arc::clone(&s.model) } else { s.seen() };
                    let id = seen.elements.id(g).ok_or_else(|| bad(c, format!("there is no element {on}")))?;
                    let e = seen.elements.get(id).ok_or_else(|| bad(c, format!("there is no element {on}")))?;
                    crate::elevation::reference(&seen, id, at).ok_or_else(|| {
                        bad(
                            c,
                            format!("{} {id} has no straight edge to look at; pick a straight wall, a line or a slab's edge", e.category()),
                        )
                    })?
                }
                (None, Some(v)) => match v.as_array().map(Vec::as_slice) {
                    Some([a, b]) => point(a).zip(point(b)),
                    _ => None,
                }
                .ok_or_else(|| bad(c, format!("`reference` is a line [[x, y], [x, y]] in mm, got {v}")))?,
                (None, None) => return Err(bad(c, "give `on` or `reference`")),
            };
            if line.0.dist(line.1) <= TOL {
                return Err(bad(c, "`reference` has no length: give a line to look at"));
            }
            let line = (micron(line.0), micron(line.1));
            Some((line, crate::elevation::place(line, at)))
        }
    };
    if let Some((line, mid)) = reference {
        if facing.is_some() || p.get("start").is_some_and(|v| !v.is_null()) || p.get("end").is_some_and(|v| !v.is_null()) {
            return Err(bad(c, "an elevation on a reference looks square at it: leave out `facing`, `start` and `end`"));
        }
        let (start, end) =
            crate::elevation::new_line(line, mid).ok_or_else(|| bad(c, "`at` is on the reference; give a point beside it"))?;
        let name = name.unwrap_or_else(|| m.free_view_name(m.language.word("Elevation"), true));
        let number = number
            .clone()
            .or_else(|| if t.numbering.mode == crate::headings::NumberingMode::Auto { Some(m.next_elevation_number(&t)) } else { None });
        let v = Section {
            name: name.clone(),
            type_name: type_name.clone(),
            number: number.clone(),
            start: micron(start),
            end: micron(end),
            near,
            depth,
            crop: None,
            crop_visible: true,
            reference: Some([line.0, line.1]),
            mark: None,
            graphics: Graphics::default(),
            underlay: None,
            scope_box: None,
        };
        let heading_text = m.elevation_heading_text(&v);
        let id = s.model_mut().insert(Element::Elevation(v));
        return Ok(json!({
            "id": id, "name": name, "number": number, "type": shown_type,
            "heading_text": heading_text, "at": mid, "reference": [line.0, line.1]
        }));
    }
    let lines: Vec<(String, P2, P2)> = match (point_opt(c, p, "start")?, point_opt(c, p, "end")?) {
        (Some(a), Some(b)) => vec![(name.unwrap_or_else(|| m.free_view_name(m.language.word("Elevation"), true)), a, b)],
        (None, None) => {
            let sides = match (facing, at) {
                (Some(f), _) => vec![f],
                (None, Some(q)) => vec![m.facing_from(q).ok_or_else(nothing)?],
                (None, None) => {
                    let there =
                        |f: &Facing| m.elements.values().any(|e| matches!(e, Element::Elevation(v) if v.name == m.language.word(f.name())));
                    let missing: Vec<Facing> = Facing::ALL.into_iter().filter(|f| !there(f)).collect();
                    if missing.is_empty() {
                        return Err(bad(c, "the four building elevations are there already"));
                    }
                    missing
                }
            };
            let mut lines = Vec::new();
            for f in sides {
                let (a, b) = m.elevation_line(f, at).ok_or_else(nothing)?;
                lines.push((name.clone().unwrap_or_else(|| m.free_view_name(m.language.word(f.name()), false)), a, b));
            }
            lines
        }
        _ => return Err(bad(c, "give both `start` and `end`, or neither")),
    };
    let m = s.model_mut();
    let made: Vec<(Id, String, Option<String>, String)> = lines
        .into_iter()
        .map(|(name, start, end)| {
            let number = number.clone().or_else(|| {
                if t.numbering.mode == crate::headings::NumberingMode::Auto { Some(m.next_elevation_number(&t)) } else { None }
            });
            let v = Section {
                name: name.clone(),
                type_name: type_name.clone(),
                number: number.clone(),
                start,
                end,
                near,
                depth,
                crop: None,
                crop_visible: true,
                reference: None,
                mark: None,
                graphics: Graphics::default(),
                underlay: None,
                scope_box: None,
            };
            let heading_text = m.elevation_heading_text(&v);
            (m.insert(Element::Elevation(v)), name, number, heading_text)
        })
        .collect();
    match made.as_slice() {
        [(id, name, number, heading_text)] => Ok(json!({
            "id": id, "name": name, "number": number, "type": shown_type, "heading_text": heading_text
        })),
        _ => Ok(json!({
            "ids": made.iter().map(|(id, _, _, _)| *id).collect::<Vec<_>>(),
            "numbers": made.iter().map(|(_, _, n, _)| n).collect::<Vec<_>>(),
            "type": shown_type,
            "heading_texts": made.iter().map(|(_, _, _, h)| h).collect::<Vec<_>>()
        })),
    }
}

pub(super) fn detail_view(s: &mut Session, p: &Value) -> R {
    let c = "detail_view";
    only(c, p, &["parent", "view", "region", "scale", "name", "number"])?;
    let m = &s.model;
    // `parent` names the view it is a fragment of; `view` is taken too, as other commands name a view.
    let parent = match p.get("parent") {
        v if absent(v) => view_param(c, m, p, false)?,
        Some(v) => {
            let mut q = Map::new();
            q.insert("view".into(), v.clone());
            view_param(c, m, &Value::Object(q), false)?
        }
        None => view_param(c, m, p, false)?,
    };
    match m.elements.get(parent) {
        Some(Element::Level(_) | Element::PlanView(_) | Element::Section(_) | Element::Elevation(_)) => {}
        Some(Element::DetailView(_)) => {
            return Err(bad(c, "a detail of a detail isn't supported: its parent is a plan, a section or an elevation"));
        }
        _ => return Err(bad(c, format!("{} isn't a plan, a section or an elevation; only those have details", view_title(m, parent)))),
    }
    let region = match points(c, p, "region")?.as_slice() {
        [a, b] if a.0 < b.0 - TOL && a.1 < b.1 - TOL => [micron(*a), micron(*b)],
        _ => return Err(bad(c, "`region` is two corners, [[x, y], [x, y]], its south-west or bottom-left one first")),
    };
    // A detail is a fragment: no more than a quarter of what its parent shows.
    let parent_box = if m.plan_level(parent).is_some() {
        let pts = render::plan_extent(m, parent);
        pts.first().map(|&first| points_bounds(pts.iter().copied(), first))
    } else {
        let work = render::SectionWork::new(m);
        render::section_extent(m, &work, parent, 1.0, 1.0)
    };
    if let Some([lo, hi]) = parent_box {
        let area = |[a, b]: [P2; 2]| (b.0 - a.0).max(0.0) * (b.1 - a.1).max(0.0);
        let (small, whole) = (area(region), area([lo, hi]));
        if whole > 0.0 && small > whole / 4.0 {
            return Err(bad(
                c,
                format!("`region` is {:.0}% of what its parent shows; a detail is no more than a quarter of it", small / whole * 100.0),
            ));
        }
    }
    let scale = match p.get("scale") {
        v if absent(v) => 5.0,
        Some(v) => match v.as_f64() {
            Some(n) if (1.0..=50.0).contains(&n) => n,
            _ => return Err(bad(c, format!("`scale` is 1 to 50, the n of 1 : n, not {v}"))),
        },
        None => 5.0,
    };
    let number = match string(c, p, "number")? {
        Some(n) => n.trim().to_string(),
        None => {
            let taken: BTreeSet<&str> = m
                .elements
                .values()
                .filter_map(|e| match e {
                    Element::DetailView(v) => Some(v.number.as_str()),
                    _ => None,
                })
                .collect();
            (1..).map(|n| format!("D-{n:02}")).find(|n| !taken.contains(n.as_str())).unwrap_or_default()
        }
    };
    let name = match (string(c, p, "name")?, number.trim().is_empty()) {
        (Some(n), true) => n,
        (Some(n), false) => format!("{number} {n}"),
        (None, false) => number.clone(),
        (None, true) => m.language.word(msg!("Detail")).to_string(),
    };
    let parent_guid = m.guid(parent);
    let id = s.model_mut().insert(Element::DetailView(DetailView {
        name: name.clone(),
        parent: parent_guid,
        region,
        scale,
        number,
        mark: None,
        graphics: Graphics::default(),
    }));
    Ok(json!({"id": id, "name": name, "scale": scale, "parent": parent}))
}

/// The box round `pts`, whose first point is `first`.
pub(super) fn points_bounds(pts: impl Iterator<Item = P2>, first: P2) -> [P2; 2] {
    let (lo, hi) = pts.fold((first, first), |(lo, hi), p| (P2(lo.0.min(p.0), lo.1.min(p.1)), P2(hi.0.max(p.0), hi.1.max(p.1))));
    [lo, hi]
}

pub(super) fn crop(s: &mut Session, p: &Value) -> R {
    let c = "crop";
    let m = &s.model;
    let view = view_param(c, m, p, true)?;
    // Some(corners), or Some(None) to uncrop; none: to what the view shows now.
    let region = match p.get("region") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(_) => match points(c, p, "region")?.as_slice() {
            [a, b] => Some(Some([*a, *b])),
            _ => return Err(bad(c, "`region` is two corners, [[x, y], [x, y]]")),
        },
    };
    match m.elements.get(view) {
        Some(Element::Level(_) | Element::PlanView(_)) => {
            let name = m.view_name(view).unwrap_or_default();
            let crop = match region {
                Some(r) => r,
                None => {
                    let pts = render::plan_shows(m, view);
                    let first = *pts.first().ok_or_else(|| bad(c, format!("{name} shows nothing to crop to")))?;
                    let (lo, hi) =
                        pts.iter().fold((first, first), |(lo, hi), q| (P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1))));
                    Some([micron(lo - P2(1000.0, 1000.0)), micron(hi + P2(1000.0, 1000.0))])
                }
            };
            if let Some(Element::Level(Level { crop: slot, .. }) | Element::PlanView(PlanView { crop: slot, .. })) =
                s.model_mut().elements.get_mut(view)
            {
                *slot = crop;
            }
            Ok(json!({"view": view, "crop": crop}))
        }
        Some(Element::Section(v) | Element::Elevation(v)) => {
            let mut v = v.clone();
            // How far along the line its start moves.
            let mut shift = 0.0;
            match region {
                Some(Some([a, b])) => {
                    if !(a.0 < b.0 - TOL && a.1 < b.1 - TOL) {
                        return Err(bad(
                            c,
                            "a crop region runs from its bottom left corner to its top right one (in a plan, south-west to north-east)",
                        ));
                    }
                    // Its line runs between the region's sides.
                    let u = (v.end - v.start).unit();
                    (v.start, v.end, v.crop, shift) = (micron(v.start + u * a.0), micron(v.start + u * b.0), Some([a.1, b.1]), a.0);
                }
                Some(None) => v.crop = None,
                None => v.crop = Some(render::section_heights(m, view)),
            }
            let crop = v.crop;
            // An elevation's mark stays where it stands while its line changes under it.
            if (shift != 0.0 || region.is_some_and(|r| r.is_some()))
                && let Some(Element::Elevation(old)) = m.elements.get(view)
            {
                v.mark = Some(micron(crate::elevation::mark(old)));
            }
            view_line(s.model_mut(), view, v, shift);
            Ok(json!({"view": view, "crop": crop}))
        }
        _ => Err(bad(c, format!("{} isn't a plan, a section or an elevation; only those crop", view_title(m, view)))),
    }
}

/// Section or elevation `view` becomes `v`, its start having moved `shift` mm along its line: what's noted in the view
/// keeps its spot over the model.
pub(super) fn view_line(m: &mut Model, view: Id, v: Section, shift: f64) {
    let guid = m.guid(view);
    if let Some(Element::Section(old) | Element::Elevation(old)) = m.elements.get_mut(view) {
        *old = v;
    }
    if shift == 0.0 {
        return;
    }
    for e in m.elements.values_mut() {
        match e {
            Element::Text(n) if n.view == guid => {
                n.at.0 -= shift;
                if let Some(l) = &mut n.leader {
                    l.0 -= shift;
                }
            }
            Element::Spot(sp) if sp.view == guid => sp.at.0 -= shift,
            _ => {}
        }
    }
}

/// The plan, section or elevation `p` names, the views that have a scale and a detail level.
pub(super) fn scaled_view(c: &str, m: &Model, p: &Value) -> Result<Id, String> {
    let view = view_param(c, m, p, false)?;
    match m.elements.get(view) {
        Some(Element::Level(_) | Element::PlanView(_) | Element::Section(_) | Element::Elevation(_) | Element::DetailView(_)) => Ok(view),
        _ => Err(bad(c, format!("{} isn't a plan, a section, an elevation or a detail; only those have one", view_title(m, view)))),
    }
}

/// View `view`'s graphics changed by `f`, when it makes a difference: the model stays as it was otherwise, so no undo step.
pub(super) fn change_graphics(s: &mut Session, view: impl Key, f: impl Fn(&mut Graphics)) {
    let mut g = graphics::graphics_of(&s.model, view).cloned().unwrap_or_default();
    let was = g.clone();
    f(&mut g);
    if g != was {
        set_graphics(s.model_mut(), view, g);
    }
}

/// The scale `p` asks for, 1 : n, if it does: a view always has one, so null is refused.
pub(super) fn scale_param(c: &str, p: &Value) -> Result<Option<f64>, String> {
    match p.get("scale") {
        None => Ok(None),
        Some(v) => match v.as_f64() {
            Some(n) if graphics::SCALES.contains(&n) => Ok(Some(n)),
            _ => {
                let (lo, hi) = (graphics::SCALES.start(), graphics::SCALES.end());
                let none = if v.is_null() {
                    ": a view always has a scale (1 : 100, or 1/8\" = 1'-0\" in feet and inches, until it is given one)"
                } else {
                    ""
                };
                Err(bad(c, format!("`scale` is the n of 1 : n, from {lo} to {hi}, not {v}{none}")))
            }
        },
    }
}

/// The detail level `p` asks for, if it does.
pub(super) fn detail_param(c: &str, p: &Value) -> Result<Option<graphics::Detail>, String> {
    match p.get("detail") {
        v if absent(v) => Ok(None),
        Some(v) => Ok(Some(
            v.as_str().and_then(graphics::Detail::parse).ok_or_else(|| bad(c, format!("`detail` is coarse, medium or fine, not {v}")))?,
        )),
        None => Ok(None),
    }
}

/// The visual style `p` asks for, as `key` gives it, if it does.
pub(super) fn style_param(c: &str, p: &Value, key: &str) -> Result<Option<graphics::VisualStyle>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => Ok(Some(
            v.as_str()
                .and_then(graphics::VisualStyle::parse)
                .ok_or_else(|| bad(c, format!("`{key}` is shaded, hidden_line or wireframe, not {v}")))?,
        )),
        None => Ok(None),
    }
}

/// An error unless view `view` may set what `group` holds: its template, if it controls that, sets it.
pub(super) fn own_to_set(c: &str, m: &Model, view: impl Key, group: Group, what: &str) -> Result<(), String> {
    not_dependent(c, m, view, what)?;
    match graphics::graphics_of(m, view).and_then(|g| g.controlled_by(m, group)) {
        Some(t) => {
            Err(bad(c, format!("its {what} follow view template `{t}`; change the template, or `template: null` to stop following it")))
        }
        None => Ok(()),
    }
}

/// Revit's Duplicate View: a new plan view of the same level, or an independent section or elevation (see the catalog entry).
pub(super) fn duplicate_view(s: &mut Session, p: &Value) -> R {
    let c = "duplicate_view";
    let m = &s.model;
    let view = view_param(c, m, p, false)?;
    let source = m.guid(view);
    let mode = string(c, p, "mode")?.unwrap_or_else(|| "duplicate".into());
    if !matches!(mode.as_str(), "duplicate" | "detailing" | "dependent") {
        return Err(bad(c, format!("`mode` is duplicate, detailing or dependent, not `{mode}`")));
    }
    if matches!(m.elements.get(view), Some(Element::Section(_))) && mode != "duplicate" {
        return Err(bad(c, "sections support only `mode: duplicate`; annotation copying and dependent sections aren't supported"));
    }
    if matches!(m.elements.get(view), Some(Element::Elevation(_))) && mode != "duplicate" {
        return Err(bad(c, "elevations support only `mode: duplicate`; annotation copying and dependent elevations aren't supported"));
    }
    let from = m.plan_view(view);
    if mode == "dependent" && from.is_some_and(|v| v.parent.is_some() && !v.primary) {
        return Err(bad(c, format!("{} is a dependent view, which has none of its own: make it of its parent", view_title(m, view))));
    }
    let name = match string(c, p, "name")? {
        Some(n) => n,
        None => {
            let word = m.language.word(if mode == "dependent" { msg!("Dependent") } else { "Copy" });
            m.free_view_name(&format!("{} {word}", view_title(m, view)), true)
        }
    };
    if matches!(m.elements.get(view),Some(Element::View3D(v)) if v.document.is_some()) {
        if mode == "dependent" {
            return Err(bad(c, "a 3D document has no dependent duplicates"));
        }
        let (id, annotations) = view3d::document::duplicate(s.model_mut(), view, name.clone(), mode == "detailing")?;
        return Ok(json!({"id":id,"name":name,"annotations":annotations}));
    }
    if let Some(Element::Section(section)) = m.elements.get(view) {
        let mut new = section.clone();
        new.name = name.clone();
        let id = s.model_mut().insert(Element::Section(new));
        s.model_mut().copy_graphic_assignments(source, id);
        return Ok(json!({"id": id, "name": name, "annotations": 0}));
    }
    if let Some(Element::Elevation(elevation)) = m.elements.get(view) {
        let mut new = elevation.clone();
        new.name = name.clone();
        let id = s.model_mut().insert(Element::Elevation(new));
        s.model_mut().copy_graphic_assignments(source, id);
        return Ok(json!({"id": id, "name": name, "annotations": 0}));
    }
    let Some(level) = m.plan_level(view).map(|l| m.guid(l)) else {
        return Err(bad(
            c,
            format!(
                "{} isn't a plan, a section or an elevation: schedules, sheets and the 3D view aren't duplicated yet",
                view_title(m, view)
            ),
        ));
    };
    // What it starts as: the settings the source is drawn with, a dependent's being its parent's.
    let held = m.elements.get(m.plan_source(view));
    let (view_range, graphics, section_box) = match held {
        Some(Element::Level(l)) => (l.view_range, l.graphics.clone(), l.section_box),
        Some(Element::PlanView(v)) => (v.view_range, v.graphics.clone(), v.section_box),
        _ => Default::default(),
    };
    let dependent = mode == "dependent";
    let new = PlanView {
        level,
        name: name.clone(),
        primary: false,
        level_annotations: !dependent && matches!(held, Some(Element::PlanView(v)) if v.level_annotations),
        ceiling: false,
        view_range: if dependent { Default::default() } else { view_range },
        crop: m.crop_of(view),
        crop_visible: true,
        graphics: if dependent { Graphics::default() } else { graphics },
        parent: dependent.then_some(source),
        section_box: section_box && !dependent,
        // Its underlay as the view's own: a duplicate shows what the source does under it.
        underlay: crate::underlay::of(m, view).cloned(),
        // Cropped to the source's scope box, as Revit's duplicates and dependents are.
        scope_box: match held {
            Some(Element::Level(l)) => l.view_scope_box,
            Some(Element::PlanView(v)) => v.scope_box,
            _ => None,
        },
    };
    // With detailing, what is annotated in the source itself (not in its parent) is copied into the new view.
    let mut notes = Vec::new();
    if mode == "detailing" {
        for (original, e) in m.elements.iter() {
            // A level-wide image already appears in every plan on that level.
            if m.annotation_plan(e) == Some(source) || matches!(e, Element::Image(im) if im.view == Some(source)) {
                let layer = m.project_layers.members.get(&m.guid(original)).copied();
                notes.push((e.clone(), layer));
            }
        }
    }
    let m = s.model_mut();
    let id = m.insert(Element::PlanView(new));
    let guid = m.guid(id);
    m.copy_graphic_assignments(source, id);
    let copied = notes.len();
    for (mut e, layer) in notes {
        match &mut e {
            Element::Dimension(d) => d.view = Some(guid),
            Element::Tag(t) => t.view = Some(guid),
            Element::Text(n) => n.view = guid,
            Element::Annotation(a) => a.view = guid,
            Element::Table(t) => t.view = guid,
            Element::Image(im) => im.view = Some(guid),
            Element::NorthArrow(n) => n.view = guid,
            Element::Spot(sp) => sp.view = guid,
            Element::DetailLine(l) => l.view = guid,
            Element::FilledRegion(r) => r.view = guid,
            Element::DetailGroup(g) => g.view = guid,
            Element::RepeatingDetail(r) => r.view = guid,
            _ => return Err(bad(c, "unsupported plan annotation")),
        }
        let copy = m.insert(e);
        if let Some(layer) = layer {
            let key = m.guid(copy);
            m.project_layers.members.insert(key, layer);
        }
    }
    Ok(json!({"id": id, "name": name, "level": m.elements.id(level), "annotations": copied}))
}

/// An error unless view `view` is no dependent view: it follows its parent in its view range and graphics (`what` it was
/// asked to change among them).
pub(super) fn not_dependent(c: &str, m: &Model, view: impl Key, what: &str) -> Result<(), String> {
    match m.plan_view(view).filter(|v| !v.primary).and_then(|v| v.parent) {
        Some(p) => Err(bad(
            c,
            format!(
                "{} is a dependent view: it follows its parent, `{}`, in its {what}; change them there",
                view_title(m, view),
                view_title(m, p)
            ),
        )),
        None => Ok(()),
    }
}

pub(super) fn underlay_cmd(s: &mut Session, p: &Value) -> R {
    use crate::underlay::{self, Underlay};
    let c = "underlay";
    only(
        c,
        p,
        &["view", "source", "on", "color", "fills", "hide_annotation", "front", "offset", "move", "angle", "rotate", "about", "reset"],
    )?;
    let m = &s.model;
    let view = view_param(c, m, p, false)?;
    if underlay::kind(m, view).is_none() {
        return Err(bad(c, format!("{} isn't a plan, a section or an elevation; only those show an underlay", view_title(m, view))));
    }
    let mut u = underlay::of(m, view).cloned();
    match p.get("source") {
        None => {}
        Some(Value::Null) => u = None,
        Some(v) => {
            let source = view_param(c, m, &json!({"view": v}), false)?;
            if source == view {
                return Err(bad(c, format!("{} can't be its own underlay: pick another view", view_title(m, view))));
            }
            if underlay::kind(m, source).is_none() {
                return Err(bad(c, format!("{} isn't a plan, a section or an elevation, which an underlay is", view_title(m, source))));
            }
            let g = m.guid(source);
            match &mut u {
                Some(u) => {
                    u.view = g;
                    u.on = true;
                }
                None => u = Some(Underlay::of(g)),
            }
        }
    }
    let settings = ["on", "color", "fills", "hide_annotation", "front", "offset", "move", "angle", "rotate", "about", "reset"];
    if let Some(key) = settings.iter().find(|k| !absent(p.get(**k))) {
        let Some(u) = u.as_mut() else {
            return Err(bad(c, format!("{} has no underlay to set `{key}` of: give it a `source` first", view_title(m, view))));
        };
        if !absent(p.get("on")) {
            u.on = flag(c, p, "on")?;
        }
        if let Some(v) = p.get("color").filter(|v| !v.is_null()) {
            u.color = colour(v).ok_or_else(|| bad(c, format!("`color` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {v}")))?;
        }
        u.fills = flag_or(c, p, "fills", u.fills)?;
        u.hide_annotation = flag_or(c, p, "hide_annotation", u.hide_annotation)?;
        u.front = flag_or(c, p, "front", u.front)?;
        if flag(c, p, "reset")? {
            u.offset = P2(0.0, 0.0);
            u.angle = 0.0;
        }
        if let Some(o) = point_opt(c, p, "offset")? {
            u.offset = micron(o);
        }
        if let Some(a) = num(c, p, "angle")? {
            u.angle = underlay::normal(a);
        }
        if let Some(d) = point_opt(c, p, "move")? {
            let o = u.offset + d;
            if o.0.abs() > MAX_COORD || o.1.abs() > MAX_COORD {
                return Err(bad(c, format!("moved by {d:?} the underlay would lie out of reach (within {MAX_COORD} mm each way)")));
            }
            u.offset = micron(o);
        }
        match (num(c, p, "rotate")?, point_opt(c, p, "about")?) {
            (Some(by), about) => {
                let about = match about {
                    Some(a) => a,
                    None => underlay::origin(m, view).unwrap_or_default(),
                };
                u.turned(by, about);
                u.offset = micron(u.offset);
                if u.offset.0.abs() > MAX_COORD || u.offset.1.abs() > MAX_COORD {
                    return Err(bad(c, "turned so, the underlay would lie out of reach: turn it about a nearer point"));
                }
            }
            (None, Some(_)) => return Err(bad(c, "`about` is the point `rotate` turns about: give `rotate` too")),
            (None, None) => {}
        }
    }
    if underlay::of(m, view) != u.as_ref()
        && let Some(slot) = s.model_mut().elements.get_mut(view).and_then(underlay::slot)
    {
        *slot = u;
    }
    let m = &s.model;
    let said = underlay::of(m, view).map(|u| {
        let source = m.elements.id(u.view);
        json!({
            "source": source, "source_name": source.and_then(|v| m.view_name(v)), "on": u.on,
            "color": format!("#{:02x}{:02x}{:02x}", u.color[0], u.color[1], u.color[2]),
            "fills": u.fills, "hide_annotation": u.hide_annotation, "front": u.front,
            "offset": u.offset, "angle": u.angle, "missing": underlay::missing(m, view),
        })
    });
    Ok(json!({"view": view, "name": m.view_name(view), "underlay": said}))
}

pub(super) fn view_scale(s: &mut Session, p: &Value) -> R {
    let c = "scale";
    let view = scaled_view(c, &s.model, p)?;
    if let Some(scale) = scale_param(c, p)? {
        if matches!(s.model.elements.get(view), Some(Element::DetailView(_))) {
            // A detail's scale is its own: 1 : 1 to 1 : 50, as `detail_view` makes it.
            if !(1.0..=50.0).contains(&scale) {
                return Err(bad(c, format!("a detail's scale is 1 to 50, not 1 : {scale}")));
            }
            if let Some(Element::DetailView(v)) = s.model_mut().elements.get_mut(view) {
                v.scale = scale;
            }
        } else {
            own_to_set(c, &s.model, view, Group::Scale, "scale")?;
            change_graphics(s, view, |g| g.scale = Some(scale));
        }
        // Its viewports on sheets follow, when one has their scale to take: a view that already has this
        // scale leaves the model as it was, and is no undo step.
        if sheet::follows_scale(&s.model, view, scale) {
            sheet::follow_scale(s.model_mut(), view, scale);
        }
    }
    let m = &s.model;
    let now = graphics::scale_of(m, view);
    Ok(json!({"view": view, "name": m.view_name(view), "scale": now}))
}

pub(super) fn visual_style(s: &mut Session, p: &Value) -> R {
    let c = "visual_style";
    let m = &s.model;
    // The default 3D view, unless another is named; it is made when something first changes in it.
    let view = match p.get("view") {
        v if absent(v) => m.default_3d(),
        Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D") => m.default_3d(),
        Some(_) => Some(view_param(c, m, p, false)?),
        None => m.default_3d(),
    };
    if let Some(v) = view.filter(|v| !matches!(m.elements.get(v), Some(Element::View3D(_)))) {
        return Err(bad(c, format!("{} isn't a 3D view; only those have a visual style", view_title(m, v))));
    }
    let style = style_param(c, p, "style")?;
    if let (Some(_), Some(v)) = (style, view) {
        own_to_set(c, m, v, Group::Style, "visual style")?;
    }
    let has =
        |view: Option<Id>, m: &Model| view.and_then(|v| graphics::graphics_of(m, v)).map_or_else(Default::default, |g| g.resolved(m).style);
    let view = match (style, view) {
        (Some(style), view) if style != has(view, m) => {
            let v = view.unwrap_or_else(|| s.model_mut().insert(Element::View3D(View3D::default_view())));
            change_graphics(s, v, |g| g.style = style);
            Some(v)
        }
        (_, view) => view,
    };
    Ok(json!({"view": view, "style": has(view, &s.model)}))
}

pub(super) fn view_detail(s: &mut Session, p: &Value) -> R {
    let c = "detail";
    // A 3D view's (F8: which of an object's forms it draws): `{3D}` is the default 3D view, made when its level first changes.
    let three_d = match p.get("view") {
        Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D") => Some(s.model.default_3d()),
        Some(_) => view_param(c, &s.model, p, false).ok().filter(|v| matches!(s.model.elements.get(v), Some(Element::View3D(_)))).map(Some),
        None => None,
    };
    if let Some(view) = three_d {
        let level = detail_param(c, p)?;
        if let (Some(_), Some(v)) = (level, view) {
            own_to_set(c, &s.model, v, Group::Detail, "detail level")?;
        }
        let has = |view: Option<Id>, m: &Model| {
            view.and_then(|v| graphics::graphics_of(m, v)).map_or_else(Default::default, |g| g.resolved(m).detail)
        };
        let view = match (level, view) {
            (Some(level), view) if level != has(view, &s.model) => {
                let v = view.unwrap_or_else(|| s.model_mut().insert(Element::View3D(View3D::default_view())));
                change_graphics(s, v, |g| g.detail = level);
                Some(v)
            }
            (_, view) => view,
        };
        let m = &s.model;
        return Ok(json!({"view": view, "name": view.and_then(|v| m.view_name(v)), "detail": has(view, m)}));
    }
    let view = scaled_view(c, &s.model, p)?;
    if let Some(level) = detail_param(c, p)? {
        own_to_set(c, &s.model, view, Group::Detail, "detail level")?;
        change_graphics(s, view, |g| g.detail = level);
    }
    let m = &s.model;
    let now = graphics::graphics_of(m, view).map(|g| g.resolved(m).detail).unwrap_or_default();
    Ok(json!({"view": view, "name": m.view_name(view), "detail": now}))
}

pub(super) fn stair_storeys(s: &mut Session, p: &Value) -> R {
    let c = "stair_storeys";
    only(c, p, &["id"])?;
    let m = &s.model;
    let id = id_opt(c, p, "id")?.and_then(|g| m.elements.id(g)).ok_or_else(|| bad(c, "`id`, a stair, is required"))?;
    let Some(Element::Stair(st)) = m.elements.get(id) else { return Err(bad(c, format!("{id} is not a stair"))) };
    let storeys = m.storeys(st);
    if !st.multistorey || storeys.len() < 2 {
        return Err(bad(c, format!("stair {id} climbs one storey: there is nothing to separate")));
    }
    let levels: Vec<Guid> = storeys.iter().map(|(g, ..)| *g).collect();
    let mut each: Vec<Stair> = Vec::new();
    for (i, (level, _, _)) in storeys.iter().enumerate() {
        let top = levels.get(i + 1).copied().or(st.top_level);
        let last = i + 1 == storeys.len();
        each.push(Stair {
            level: *level,
            top_level: top,
            multistorey: false,
            base_offset: if i == 0 { st.base_offset } else { 0.0 },
            top_offset: if last { st.top_offset } else { 0.0 },
            ..st.clone()
        });
    }
    let mut made = Vec::new();
    let mut it = each.into_iter();
    if let (Some(first), Some(Element::Stair(old))) = (it.next(), s.model_mut().elements.get_mut(id)) {
        *old = first;
    }
    for st in it {
        made.push(s.model_mut().insert(Element::Stair(st)));
    }
    Ok(json!({"id": id, "made": made}))
}

pub(super) fn stair_display(s: &mut Session, p: &Value) -> R {
    let c = "stair_display";
    let view = scaled_view(c, &s.model, p)?;
    let by_type = match p.get("by_type") {
        v if absent(v) => false,
        _ => flag(c, p, "by_type")?,
    };
    let given: Vec<(&str, &Value)> =
        ["below", "same", "above"].into_iter().filter_map(|k| p.get(k).filter(|v| !v.is_null()).map(|v| (k, v))).collect();
    if by_type || !given.is_empty() {
        own_to_set(c, &s.model, view, Group::Stairs, "stair display")?;
    }
    if by_type {
        change_graphics(s, view, |g| g.stairs = None);
    } else if !given.is_empty() {
        let was = graphics::graphics_of(&s.model, view).and_then(|g| g.stairs).unwrap_or_default();
        let mut all = serde_json::to_value(was).map_err(|e| bad(c, e))?;
        for (k, v) in given {
            all[k] = v.clone();
        }
        let now: crate::model::PlanShows = serde_json::from_value(all).map_err(|_| {
            bad(c, "`below`, `same` and `above` are each break_visible_hidden, no_break_visible, below_visible, above_visible, no_break_hidden, above_hidden, below_hidden, break_all_visible, break_hidden_visible or not_shown")
        })?;
        change_graphics(s, view, |g| g.stairs = Some(now));
    }
    let m = &s.model;
    let now = graphics::graphics_of(m, view).and_then(|g| g.resolved(m).stairs);
    Ok(json!({"view": view, "name": m.view_name(view), "stairs": now.map_or(json!("by type"), |w| json!(w))}))
}

/// What to call element `id` in a message: a view's or a sheet's name, else its category and id.
pub(super) fn view_title(m: &Model, id: impl Key) -> String {
    match (m.view_name(id), m.sheet(id)) {
        (Some(n), _) => n.to_string(),
        (_, Some(sh)) => format!("sheet {}", sh.number),
        _ => format!("{} {}", m.elements.get(id).map_or("element", Element::category), m.shown(id)),
    }
}

pub(super) fn new_sheet(s: &mut Session, p: &Value) -> R {
    sheet_with_guid(s, p, None)
}

pub fn sheet_with_guid(s: &mut Session, p: &Value, guid: Option<Guid>) -> R {
    let c = "sheet";
    only(c, p, &["number", "name", "size", "orientation", "title_block", "params", "master", "subset", "info"])?;
    let m = &s.model;
    let number = match string(c, p, "number")? {
        Some(n) => n,
        None => {
            let taken: BTreeSet<&str> = m.rare("sheet").into_iter().filter_map(|id| m.sheet(id).map(|sh| sh.number.as_str())).collect();
            (101..).map(|n| format!("A{n}")).find(|n| !taken.contains(n.as_str())).unwrap_or_default()
        }
    };
    let name = string(c, p, "name")?.unwrap_or_else(|| m.language.word(msg!("Unnamed")).into());
    let sized = p.get("size").is_some_and(|v| !v.is_null()) || p.get("orientation").is_some_and(|v| !v.is_null());
    let size = string(c, p, "size")?.map_or_else(|| "A3".into(), |z| z.trim().to_ascii_uppercase());
    let orientation = match p.get("orientation") {
        Some(v) if !matches!(v, Value::Null) => sheet_orientation(c, v)?,
        _ => SheetOrientation::Landscape,
    };
    let params: BTreeMap<String, Value> = match p.get("params") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(Value::Object(o)) => o.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        Some(v) => return Err(bad(c, format!("`params` is {{parameter: value}}, not {v}"))),
    };
    let which = TitleChoice::of(c, p.get("title_block"))?;
    let info = serde_json::from_value(p["info"].clone()).map_err(|e| bad(c, e.to_string()))?;
    let default_master = (!sized && p.get("master").is_none() && p.get("title_block").is_none())
        .then(|| m.browser.masters.iter().find(|(_, d)| d.settings.default_master).map(|(n, _)| n.clone()))
        .flatten();
    let sheet = Sheet { number: number.clone(), name, size, orientation, params, info, ..Sheet::default() };
    let paper = sheet.paper().filter(|_| sized);
    let id = if let Some(guid) = guid {
        let id = s.model_mut().fresh_id();
        s.model_mut().elements.insert_as(id, guid, Element::Sheet(sheet))?;
        id
    } else {
        s.model_mut().insert(Element::Sheet(sheet))
    };
    let placed = if let Some(name) = string(c, p, "master")?.or(default_master) {
        apply_master(s.model_mut(), id, &name)?
    } else {
        put_title_block(s.model_mut(), id, which, paper).map_err(|e| bad(c, e))?
    };
    if let Some(folder) = p.get("subset").filter(|v| !v.is_null()) {
        crate::browser::run::browser_move(s, &json!({"tree":"sheets","to":folder,"views":[s.model.guid(id)]}))?;
    }
    crate::browser::layouts::renumber(s.model_mut());
    Ok(json!({"id": id, "number": s.model.sheet(id).map(|sh|&sh.number), "title_block": placed}))
}

/// What `sheet`'s `title_block` and `title_block`'s `type` say: the project's first title block object (left out, "" or
/// true), none (`none`, or false), or an object by name, and a type of it (`Object: Type`).
pub(super) enum TitleChoice {
    First,
    None,
    Named(String, Option<String>),
}

impl TitleChoice {
    pub(super) fn of(c: &str, v: Option<&Value>) -> Result<TitleChoice, String> {
        match v {
            None | Some(Value::Null) | Some(Value::Bool(true)) => Ok(TitleChoice::First),
            Some(Value::Bool(false)) => Ok(TitleChoice::None),
            Some(Value::String(n)) if crate::titleblock::means_none(n) => Ok(TitleChoice::None),
            Some(Value::String(n)) if n.trim().is_empty() => Ok(TitleChoice::First),
            Some(Value::String(n)) => Ok(match n.split_once(':') {
                Some((f, t)) if !t.trim().is_empty() => TitleChoice::Named(f.trim().to_string(), Some(t.trim().to_string())),
                _ => TitleChoice::Named(n.trim().trim_end_matches(':').trim().to_string(), None),
            }),
            Some(v) => Err(bad(c, format!("a title block is \"Object: Type\", an object's name, or \"none\" (or false), not {v}"))),
        }
    }
}

/// Sheet `sheet` given the title block `which` says at its paper's origin, in place of the one it has (keeping its values
/// the new one has a parameter for), or none: of `paper` where that's given, the object's type of that paper, made where it
/// has none. A project with no title block object gets the Default Title Block for [`TitleChoice::First`]. What it has now,
/// `Object: Type`, or null.
pub(super) fn put_title_block(m: &mut Model, sheet: Id, which: TitleChoice, paper: Option<P2>) -> Result<Value, String> {
    use crate::object::title_block as tb;
    let had = m.title_block_on(sheet).map(|(id, a)| (id, a.params.clone()));
    let (object, ty) = match which {
        TitleChoice::None => {
            if let Some((id, _)) = had {
                m.elements.remove(id);
            }
            return Ok(Value::Null);
        }
        TitleChoice::Named(object, ty) => {
            let f = m.objects.get(&object).ok_or_else(|| {
                let there: Vec<&str> = m.objects.iter().filter(|(_, f)| f.is_title_block()).map(|(n, _)| n.as_str()).collect();
                format!("there's no title block object `{object}` (there are: {})", there.join(", "))
            })?;
            if !f.is_title_block() {
                return Err(format!("object `{object}` isn't a title block's"));
            }
            if let Some(t) = &ty
                && !f.types.contains_key(t)
            {
                let names: Vec<&str> = f.types.keys().map(String::as_str).collect();
                return Err(format!("title block `{object}` has no type `{t}` (there are: {})", names.join(", ")));
            }
            (object, ty)
        }
        TitleChoice::First => {
            let default = m.language.word(tb::DEFAULT).to_string();
            let first = m
                .objects
                .get_key_value(&default)
                .filter(|(_, f)| f.is_title_block())
                .map(|(n, _)| n.clone())
                .or_else(|| m.objects.iter().find(|(_, f)| f.is_title_block()).map(|(n, _)| n.clone()));
            match first {
                Some(n) => (n, None),
                None => {
                    let (name, f) = tb::default_object(m)?;
                    let mut named = name.clone();
                    let mut k = 2;
                    while m.objects.contains_key(&named) {
                        named = format!("{name} {k}");
                        k += 1;
                    }
                    m.objects.insert(named.clone(), f);
                    (named, None)
                }
            }
        }
    };
    let ty = match (ty, paper) {
        (Some(t), _) => t,
        (None, Some(paper)) => {
            let f = m.objects.get(&object).ok_or("the title block object went")?;
            match tb::type_of_paper(f, paper) {
                Some(t) => t,
                None => {
                    let size = m.sheet(sheet).map(|sh| sh.size.clone()).unwrap_or_default();
                    let mut f = f.clone();
                    let t = tb::add_paper_type(&mut f, paper, &tb::type_name(&size, paper));
                    f.check(&|_| true)?;
                    m.objects.insert(object.clone(), f);
                    t
                }
            }
        }
        (None, None) => {
            let f = m.objects.get(&object).ok_or("the title block object went")?;
            // The type of the standard's paper, else the first.
            let size = m.standard().default_sheet_size();
            crate::model::paper(size)
                .and_then(|p| tb::type_of_paper(f, p))
                .or_else(|| f.types.keys().next().cloned())
                .ok_or_else(|| format!("title block `{object}` has no type"))?
        }
    };
    let f = m.objects.get(&object).ok_or("the title block object went")?;
    let params: BTreeMap<String, Value> = had
        .as_ref()
        .map(|(_, p)| p.iter().filter(|(k, _)| f.parameters.iter().any(|q| q.name == **k)).map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let a = crate::model::Annotation {
        view: m.guid(sheet),
        object: object.clone(),
        type_name: ty.clone(),
        at: P2(0.0, 0.0),
        angle: 0.0,
        mirrored: false,
        params,
    };
    match had {
        Some((id, _)) => {
            if let Some(e) = m.elements.get_mut(id) {
                *e = Element::Annotation(a);
            }
        }
        None => {
            m.insert(Element::Annotation(a));
        }
    }
    Ok(json!(format!("{object}: {ty}")))
}

/// A sheet's `orientation` as `sheet` and `modify` take it: `landscape` (the default) or `portrait`.
pub(super) fn sheet_orientation(c: &str, v: &Value) -> Result<SheetOrientation, String> {
    match v {
        Value::Null => Ok(SheetOrientation::Landscape),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "landscape" => Ok(SheetOrientation::Landscape),
            "portrait" => Ok(SheetOrientation::Portrait),
            _ => Err(bad(c, format!("`orientation` is landscape or portrait, not {v}"))),
        },
        _ => Err(bad(c, format!("`orientation` is landscape or portrait, not {v}"))),
    }
}

pub(super) fn place_title_block(s: &mut Session, c: &str, v: &Value, which: TitleChoice, fit: bool) -> R {
    let m = &s.model;
    let sheet = match v {
        Value::String(n) => m.sheet_numbered(n).ok_or_else(|| bad(c, format!("no sheet numbered `{n}`")))?,
        v => v.as_u64().filter(|id| m.sheet(*id).is_some()).ok_or_else(|| bad(c, format!("`sheet`: {v} is not a sheet")))?,
    };
    let paper = if fit { m.sheet(sheet).and_then(|sh| sh.paper()) } else { None };
    if let Some(Element::Sheet(sh)) = s.model_mut().elements.get_mut(sheet) {
        sh.master = None;
    }
    let placed = put_title_block(s.model_mut(), sheet, which, paper).map_err(|e| bad(c, e))?;
    let id = s.model.title_block_on(sheet).map(|(id, _)| id);
    Ok(json!({"sheet": sheet, "title_block": placed, "id": id}))
}

pub(super) fn title_block(s: &mut Session, p: &Value) -> R {
    use crate::object::title_block as tb;
    let c = "title_block";
    only(c, p, &["sheet", "type", "name", "starter", "path", "units", "sizes", "fit"])?;
    // On a sheet: put one there, change it, or take it off.
    if let Some(v) = p.get("sheet").filter(|v| !v.is_null()) {
        if p.get("type").is_none_or(Value::is_null) {
            return Err(bad(c, "`type` is the title block to put on the sheet, \"Object: Type\", or \"none\" to take it off"));
        }
        let which = TitleChoice::of(c, p.get("type"))?;
        return place_title_block(s, c, v, which, flag(c, p, "fit")?);
    }
    // A starter's object is named for it unless told otherwise.
    let starter = string(c, p, "starter")?
        .map(|n| crate::title_starters::names().into_iter().find(|s| s.eq_ignore_ascii_case(n.trim())).map_or(n.clone(), str::to_string));
    let Some(name) = name_param(c, p, "name")?.or_else(|| starter.clone()) else {
        let m = &s.model;
        let objects: Map<String, Value> = m
            .objects
            .iter()
            .filter(|(_, f)| f.is_title_block())
            .map(|(n, f)| {
                let types: Map<String, Value> = f.types.keys().map(|t| (t.clone(), json!(f.paper(t)))).collect();
                (n.clone(), json!({"types": types}))
            })
            .collect();
        return Ok(json!({
            "title_blocks": objects,
            "built_in": tb::BUILT_IN.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            "starters": crate::title_starters::names(),
        }));
    };
    if s.model.objects.contains_key(&name) {
        return Err(bad(c, format!("there's an object `{name}` already; give another `name`, or change it with `object`")));
    }
    // Its papers: each a type; a starter's, those it is for.
    let listed = starter.as_deref().and_then(|n| crate::title_starters::make(n, s.model.language)).map(|t| t.sizes);
    let sizes: Vec<String> = match p.get("sizes") {
        None | Some(Value::Null) => listed.filter(|l| !l.is_empty()).unwrap_or_else(|| vec!["A3".into()]),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| v.as_str().map(str::to_string).ok_or_else(|| bad(c, format!("`sizes` are papers' names, not {v}"))))
            .collect::<Result<_, _>>()?,
        Some(v) => return Err(bad(c, format!("`sizes` is [\"A3\", …], not {v}"))),
    };
    let mut papers: Vec<(String, P2)> = Vec::new();
    for z in sizes.iter().take(crate::titleblock::MAX_SIZES) {
        let paper = crate::model::paper(z).ok_or_else(|| bad(c, format!("`{z}` isn't a paper size")))?;
        let n = tb::type_name(z, paper);
        if !papers.iter().any(|(m, _)| *m == n) {
            papers.push((n, paper));
        }
    }
    let mut notes = Vec::new();
    let mut left_out = BTreeMap::new();
    let old = match (starter, string(c, p, "path")?) {
        (Some(_), Some(_)) => return Err(bad(c, "`starter` or `path`: what the title block is made from, not both")),
        (Some(n), None) => crate::title_starters::make(&n, s.model.language)
            .ok_or_else(|| bad(c, format!("there's no starter `{n}`; the starters are {}", crate::title_starters::names().join(", "))))?,
        (None, Some(path)) => {
            let units = match string(c, p, "units")? {
                None => None,
                Some(u) if u.trim().eq_ignore_ascii_case("auto") => None,
                Some(u) => Some(cloud::unit(&u).ok_or_else(|| bad(c, format!("`units` is auto, mm, cm, m, in or ft, not {u}")))?),
            };
            let (bytes, read_notes) = read_dxf_file(s, &path).map_err(|e| bad(c, e))?;
            notes = read_notes;
            let crate::titleblock::Read { title_block: read, left_out: out, note } =
                crate::titleblock::read_dxf(&bytes, units).map_err(|e| bad(c, format!("{path}: {e}")))?;
            notes.extend(note);
            if read.lines.is_empty() && read.fills.is_empty() && read.texts.is_empty() {
                return Err(bad(c, format!("{path} draws nothing in its model space; draw the title block there, at full size")));
            }
            left_out = out;
            read
        }
        (None, None) => {
            if p.get("units").is_some_and(|v| !v.is_null()) {
                return Err(bad(c, "`units` is the unit of the DXF `path` names"));
            }
            crate::titleblock::TitleBlock::default()
        }
    };
    old.check(&name).map_err(|e| bad(c, e))?;
    let f = tb::from_old(&s.model, &old, &papers, &BTreeMap::new()).map_err(|e| bad(c, e))?;
    let types: Vec<String> = f.types.keys().cloned().collect();
    s.model_mut().objects.insert(name.clone(), f);
    let mut out = json!({"name": name, "types": types});
    if !old.logos.is_empty() {
        notes.push("its pictures are left out: a title block object holds none yet".into());
    }
    if !left_out.is_empty() {
        out["left_out"] = json!(left_out);
    }
    if !notes.is_empty() {
        out["notes"] = json!(notes);
    }
    Ok(out)
}

pub(super) fn place(s: &mut Session, p: &Value) -> R {
    let c = "place";
    let detail_number = p
        .get("detail_number")
        .map(|v| v.as_u64().filter(|n| *n > 0).ok_or_else(|| bad(c, "`detail_number` must be a positive integer")))
        .transpose()?;
    let m = &s.model;
    let sheet = match p.get("sheet") {
        Some(Value::String(n)) if Guid::parse(n).is_none() => {
            m.sheet_numbered(n).ok_or_else(|| bad(c, format!("no unique sheet `{n}`; use the sheet ID or GUID")))?
        }
        Some(v) => serde_json::from_value::<Guid>(v.clone())
            .ok()
            .and_then(|g| m.elements.id(g))
            .filter(|id| m.sheet(*id).is_some())
            .ok_or_else(|| bad(c, format!("`sheet`: {v} is not a sheet")))?,
        None => return Err(bad(c, "`sheet`, a sheet's number or id, is required")),
    };
    let scale = num(c, p, "scale")?;
    let angle = angle_param(c, p, "angle")?.map_or(0.0, crate::model::normalize_angle);
    let at = point_opt(c, p, "at")?;
    let view = match p.get("view") {
        Some(Value::String(n)) => match m.view_named(n) {
            Some(id) => id,
            // A schedule, or the 3D view, comes to be as it's first placed: a schedule by its name in
            // English or in the project's language, named in the latter.
            None => {
                let builtin = schedule::builtin(Some(n), None);
                match (builtin, builtin.and_then(|(_, name)| schedule::named(m, name))) {
                    (_, Some(id)) => id,
                    (Some((of, name)), None) => {
                        let name = m.language.word(name).to_string();
                        s.model_mut().insert(Element::Schedule(Schedule { name, of: of.to_string(), ..Schedule::default() }))
                    }
                    (None, _) if n == "{3D}" => s.model_mut().insert(Element::View3D(View3D {
                        name: n.clone(),
                        azimuth: num(c, p, "azimuth")?.unwrap_or(view3d::AZIMUTH),
                        elevation: num(c, p, "elevation")?.unwrap_or(view3d::ELEVATION),
                        ..View3D::default_view()
                    })),
                    (None, _) => return Err(bad(c, format!("no level, section, elevation, schedule or 3D view named `{n}`"))),
                }
            }
        },
        Some(v) => serde_json::from_value::<Guid>(v.clone())
            .ok()
            .and_then(|g| m.elements.id(g))
            .filter(|id| m.view_name(*id).is_some())
            .ok_or_else(|| bad(c, format!("`view`: {v} is not a plan, a section, an elevation, a schedule or a 3D view")))?,
        None => return Err(bad(c, "`view`, a level's, section's, elevation's, schedule's or 3D view's name or id, is required")),
    };
    // The view's own scale, unless told another; an unscaled 3D view's, one that fits the paper.
    let own = scale.is_none();
    let scale = scale.unwrap_or_else(|| sheet::default_scale(&s.model, sheet, view, angle));
    let crop = p
        .get("crop")
        .filter(|v| !v.is_null())
        .map(|v| serde_json::from_value::<[P2; 2]>(v.clone()).map_err(|e| bad(c, format!("crop: {e}"))))
        .transpose()?;
    let anchor = u8::try_from(count_opt(c, p, "anchor", 4)?).map_err(|_| bad(c, "invalid anchor"))?;
    let mut placement = Viewport {
        manual_update: false,
        external_only: true,
        drawing: None,
        polygon: p
            .get("polygon")
            .map(|v| serde_json::from_value(v.clone()).map_err(|e| bad(c, e.to_string())))
            .transpose()?
            .unwrap_or_default(),
        sheet: s.model.guid(sheet),
        view: s.model.guid(view),
        at: P2(0., 0.),
        scale,
        angle,
        follow_scale: own,
        detail_number,
        crop,
        anchor,
        transparent: flag(c, p, "transparent")?,
        hide_title: flag(c, p, "hide_title")?,
        title_layout: p
            .get("title_layout")
            .filter(|v| !v.is_null())
            .map(|v| serde_json::from_value(v.clone()).map_err(|e| bad(c, e.to_string())))
            .transpose()?,
        border: flag(c, p, "border")?,
    };
    let at = match at {
        Some(at) => at,
        None => sheet::placement_centre(&s.model, &placement).map_err(|why| bad(c, why))?,
    };
    placement.at = at;
    // Off the paper, by hand or for want of room on it, it goes there all the same, and the reply says so. A detail placed
    // at another scale than its own is drawn so, but its callout says the detail's scale: say that too.
    let own_detail = match s.model.elements.get(view) {
        Some(Element::DetailView(v)) if (v.scale - scale).abs() > 1e-9 => {
            Some(format!("the detail is 1 : {}, and its viewport is placed at 1 : {scale}", v.scale))
        }
        _ => None,
    };
    let warning = own_detail.or_else(|| sheet::placement_warning(&s.model, &placement));
    let id = s.model_mut().insert(Element::Viewport(placement));
    let mut out = json!({"id": id, "at": at, "scale": scale, "angle": angle});
    if let Some(w) = warning {
        out["warning"] = json!(w);
    }
    Ok(out)
}

/// A master is applied inside the same transaction as the layout edit. The
/// existing placement keeps its id and its compatible title block values.
pub(super) fn apply_master(m: &mut Model, id: Id, name: &str) -> Result<Value, String> {
    let master = m.browser.masters.get(name).cloned().ok_or_else(|| format!("unknown master layout {name}"))?;
    let Some(Element::Sheet(sh)) = m.elements.get_mut(id) else {
        return Err(format!("no sheet {id}"));
    };
    let old = sh.paper();
    sh.master = Some(name.to_owned());
    sh.size = master.size;
    sh.orientation = master.orientation;
    let paper = sh.paper();
    if let (Some(a), Some(b)) = (old, paper)
        && a != b
    {
        let k = master.settings.anchor.min(8);
        let shift = P2((b.0 - a.0) * f64::from(k % 3) / 2., (b.1 - a.1) * f64::from(2 - k / 3) / 2.);
        for v in m.on_sheet(id) {
            if let Some(Element::Viewport(vp)) = m.elements.get_mut(v) {
                vp.at = vp.at + shift;
            }
        }
    }
    let choice = match master.title_block {
        None => TitleChoice::None,
        Some(block) => match TitleChoice::of("master_layout", Some(&json!(block)))? {
            TitleChoice::Named(f, Some(ty)) if m.objects.get(&f).and_then(|b| b.paper(&ty)) != paper => TitleChoice::Named(f, None),
            other => other,
        },
    };
    put_title_block(m, id, choice, paper)
}

pub(super) fn master_layout(s: &mut Session, p: &Value) -> R {
    let c = "master_layout";
    only(c, p, &["name", "definition", "previous", "delete", "sheets"])?;
    let name = string(c, p, "name")?.unwrap_or_default().trim().to_owned();
    let previous = string(c, p, "previous")?;
    let remove = flag(c, p, "delete")?;
    let m = s.model_mut();
    let mut ids: BTreeSet<Id> =
        serde_json::from_value(p.get("sheets").cloned().unwrap_or_else(|| json!([]))).map_err(|e| bad(c, e.to_string()))?;
    if remove || p.get("definition").is_some() {
        if name.is_empty() || remove && p.get("definition").is_some() {
            return Err(bad(c, "invalid master layout"));
        }
        let old = if remove { Some(name.clone()) } else { previous };
        if let Some(before) = old {
            if m.browser.masters.remove(&before).is_none() {
                return Err(bad(c, "unknown master layout"));
            }
            ids.extend(m.sheets().into_iter().filter(|id| m.sheet(*id).and_then(|sh| sh.master.as_ref()) == Some(&before)));
        }
        if !remove {
            if m.browser.masters.contains_key(&name) {
                return Err(bad(c, "a master layout already has this name"));
            }
            let def: crate::browser::MasterLayout = serde_json::from_value(p["definition"].clone()).map_err(|e| bad(c, e.to_string()))?;
            if def.settings.default_master {
                for other in m.browser.masters.values_mut() {
                    other.settings.default_master = false;
                }
            }
            m.browser.masters.insert(name.clone(), def);
        }
    }
    for &id in &ids {
        if remove || name.is_empty() {
            let Some(Element::Sheet(sh)) = m.elements.get_mut(id) else {
                return Err(bad(c, "invalid layout"));
            };
            sh.master = None;
        } else {
            apply_master(m, id, &name).map_err(|e| bad(c, e))?;
        }
    }
    Ok(json!({"name":name,"sheets":ids}))
}

pub(super) fn layout_settings(s: &mut Session, p: &Value) -> R {
    let c = "layout_settings";
    only(c, p, &["book", "folder", "subset", "sheet", "info"])?;
    let m = s.model_mut();
    let invalid = |e: serde_json::Error| bad(c, e.to_string());
    if let Some(book) = p.get("book") {
        m.browser.book = serde_json::from_value(book.clone()).map_err(invalid)?;
    } else if let Some(folder) = p.get("folder") {
        let g: Guid = serde_json::from_value(folder.clone()).map_err(invalid)?;
        let (tree, path) = m.browser.find(g).ok_or("missing subset")?;
        if tree != crate::browser::Tree::Sheets {
            return Err("not a layout subset".into());
        }
        let f = m.browser.at_mut(tree, &path).ok_or("missing subset")?;
        f.subset = serde_json::from_value(p["subset"].clone()).map_err(invalid)?;
    } else if let Some(id) = p["sheet"].as_u64()
        && let Some(Element::Sheet(sh)) = m.elements.get_mut(id)
    {
        sh.info = serde_json::from_value(p["info"].clone()).map_err(invalid)?;
    } else {
        return Err("missing layout, subset or book".into());
    }
    crate::browser::layouts::renumber(m);
    Ok(json!({"updated":true}))
}
