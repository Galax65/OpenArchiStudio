//! Dimensions, tags, text notes, legends and tables on a drawing.

use super::*;

/// The elements whose reference lines may come within `reach` mm of `p` in a plan of `level`, by id: the walls near it
/// that span the plan's cut height (a wall's faces and caps stay within twice the thickest wall's thickness of its location
/// line: a cap runs on no farther than the thickest wall meeting it, [`walls::cap`]), the doors and windows in them, the
/// grids, and the columns (and structural columns) near it that the plan cuts, from whatever level they stand on.
pub(super) fn near_point(m: &Model, level: Guid, p: P2, reach: f64) -> BTreeSet<Id> {
    let look = m.lookup();
    let thickest = m.types.wall.values().map(|t| t.thickness).filter(|t| t.is_finite()).fold(0.0, f64::max);
    // Of the walls the plan cuts: those that span its cut height.
    let cut = m.plan_range(level).cut;
    let walls = look.walls_near_at(&[([p.0, p.1, p.0, p.1], cut, cut)], reach + 2.0 * thickest + 1.0);
    let mut out = BTreeSet::new();
    for &w in &walls {
        let g = m.guid(w);
        out.extend(
            look.referrers(&g).filter(|id| matches!(m.elements.get(*id), Some(Element::Door(o) | Element::Window(o)) if o.host == g)),
        );
    }
    out.extend(walls);
    out.extend(look.grids());
    // A column's lines stay within its width or depth, the greater, of its centre.
    out.extend(look.rare("column").chain(look.rare("structuralcolumn")).filter(|&id| match m.elements.get(id) {
        Some(e @ (Element::Column(c) | Element::StructuralColumn(c))) => {
            let size = m.column_type(e).map_or(0.0, |t| t.width.max(t.depth));
            // (Near first: whether the plan cuts it asks for the plan's range, which sorts the levels.)
            c.at.dist(p) <= reach + size && m.column_cut_by(e, level)
        }
        _ => false,
    }));
    // A component's reference planes stay within [`COMPONENT_REACH`] of where it stands, the most an object's planes are
    // drawn out: those on the level.
    // (Those the lookup keeps on the level in the plan tiles near, not every component of the project.)
    out.extend(look.components_near(level, p, reach + COMPONENT_REACH).into_iter().filter(
        |&id| matches!(m.elements.get(id), Some(Element::Component(c)) if c.level == level && c.at.dist(p) <= reach + COMPONENT_REACH),
    ));
    out
}

/// How far a component's reference planes may reach from its insertion point in plan, mm, for finding the one near a point.
pub(super) const COMPONENT_REACH: f64 = 5000.0;

/// Of the lines a plan of `level` shows that `keep` takes (walls' faces, centre lines and ends,
/// doors' and windows' centres and jambs, grids, the centre lines and faces of the columns it cuts), the nearest `p`,
/// within 100 mm.
pub fn reference_near(m: &Model, level: impl Key, p: P2, keep: impl Fn(Line) -> bool) -> Option<Reference> {
    let level = m.guid(level);
    nearest_reference(m, level, p, keep, near_point(m, level, p, 100.0).into_iter())
}

/// [`reference_near`] among every element: its twin, which tests hold it to.
#[cfg(any(test, feature = "oracles"))]
pub fn reference_near_everywhere(m: &Model, level: impl Key, p: P2, keep: impl Fn(Line) -> bool) -> Option<Reference> {
    let level = m.guid(level);
    nearest_reference(m, level, p, keep, m.elements.iter().map(|(id, _)| *id))
}

pub(super) fn nearest_reference(
    m: &Model,
    level: Guid,
    p: P2,
    keep: impl Fn(Line) -> bool,
    ids: impl Iterator<Item = Id>,
) -> Option<Reference> {
    let cut = |w: Option<&Wall>| w.is_some_and(|w| m.cut_by(w, level));
    ids.filter(|id| match m.elements.get(*id) {
        Some(Element::Wall(w)) => cut(Some(w)),
        Some(Element::Door(o) | Element::Window(o)) => cut(m.wall(o.host)),
        Some(e @ (Element::Column(_) | Element::StructuralColumn(_))) => m.column_cut_by(e, level),
        Some(Element::Grid(_)) => true,
        Some(Element::Stair(st)) => st.level == level || st.top_level == Some(level),
        Some(Element::Component(c)) => c.level == level,
        _ => false,
    })
    .filter_map(|id| m.reference_at(id, p, &keep))
    .filter(|(_, d)| *d <= 100.0)
    .min_by(|a, b| a.1.total_cmp(&b.1))
    .map(|(r, _)| r)
}

/// Of the ends of the lines a plan of `level` (`view`, when not the level's own) shows (walls' centre lines and faces,
/// doors' and windows' jambs, grids, the corners and centre lines of the columns it cuts, its detail lines), the nearest
/// `p`, within 100 mm.
pub fn endpoint_near(m: &Model, level: Guid, view: Option<Guid>, p: P2) -> Option<Reference> {
    let plan = view.unwrap_or(level);
    let mut ids = near_point(m, level, p, 100.0);
    // The view's detail lines: what points at it.
    ids.extend(m.lookup().referrers(&m.guid(plan)).filter(|id| matches!(m.elements.get(*id), Some(Element::DetailLine(_)))));
    nearest_end(m, level, view, p, ids.into_iter())
}

/// [`endpoint_near`] among every element: its twin, which tests hold it to.
#[cfg(any(test, feature = "oracles"))]
pub fn endpoint_near_everywhere(m: &Model, level: Guid, view: Option<Guid>, p: P2) -> Option<Reference> {
    nearest_end(m, level, view, p, m.elements.iter().map(|(id, _)| *id))
}

pub(super) fn nearest_end(m: &Model, level: Guid, view: Option<Guid>, p: P2, ids: impl Iterator<Item = Id>) -> Option<Reference> {
    let cut = |w: Option<&Wall>| w.is_some_and(|w| m.cut_by(w, level));
    let plan = view.unwrap_or(level);
    ids.filter(|id| match m.elements.get(*id) {
        Some(Element::Wall(w)) => cut(Some(w)),
        Some(Element::Door(o) | Element::Window(o)) => cut(m.wall(o.host)),
        Some(e @ (Element::Column(_) | Element::StructuralColumn(_))) => m.column_cut_by(e, level),
        Some(Element::Grid(_)) => true,
        Some(Element::DetailLine(l)) => m.same(l.view, plan),
        _ => false,
    })
    .filter_map(|id| m.endpoint_at(id, p))
    .filter(|(_, d)| *d <= 100.0)
    .min_by(|a, b| a.1.total_cmp(&b.1))
    .map(|(r, _)| r)
}

/// Of the arcs a plan of `level` (`view`, when not the level's own) shows (its curved walls' centre lines and faces, its
/// detail lines that are arcs), the one passing nearest `p`, within 100 mm.
pub(super) fn sweep_near(m: &Model, level: Guid, view: Option<Guid>, p: P2) -> Option<Reference> {
    let plan = view.unwrap_or(level);
    m.elements
        .with_guids()
        .flat_map(|(_, id, e)| {
            match e {
                Element::Wall(w) if w.arc != 0.0 && m.cut_by(w, level) => vec![Face::Centre, Face::Left, Face::Right],
                Element::DetailLine(l) if m.same(l.view, plan) => vec![Face::Centre],
                _ => Vec::new(),
            }
            .into_iter()
            .map(move |face| Reference::line(id, face))
        })
        .filter_map(|r| {
            let (c, radius, a0, sweep) = m.reference_sweep(&r).ok()?;
            // How far round from its start `p` lies, the way it sweeps: within it, the distance off it; else from its ends.
            let t = (sweep.signum() * ((p.1 - c.1).atan2(p.0 - c.0) - a0)).rem_euclid(std::f64::consts::TAU);
            let gap = if t <= sweep.abs() {
                (p.dist(c) - radius).abs()
            } else {
                let end = |a: f64| c + P2(a.cos(), a.sin()) * radius;
                p.dist(end(a0)).min(p.dist(end(a0 + sweep)))
            };
            Some((r, gap))
        })
        .filter(|(_, d)| *d <= 100.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(r, _)| r)
}

/// Of what a plan of `level` (`view`, when not the level's own) shows round (the round columns it cuts, its round footings,
/// its curved walls' centre lines and faces, its detail lines that are circles or arcs), the one whose edge passes nearest
/// `p`, within 100 mm.
pub(super) fn arc_near(m: &Model, level: Guid, view: Option<Guid>, p: P2) -> Option<Reference> {
    let plan = view.unwrap_or(level);
    m.elements
        .with_guids()
        .flat_map(|(_, id, e)| {
            match e {
                Element::Column(_) | Element::StructuralColumn(_) if m.column_cut_by(e, level) => vec![Face::Centre],
                Element::Footing(f) if f.level == level => vec![Face::Centre],
                Element::Wall(w) if w.arc != 0.0 && m.cut_by(w, level) => vec![Face::Centre, Face::Left, Face::Right],
                Element::DetailLine(l) if m.same(l.view, plan) => vec![Face::Centre],
                _ => Vec::new(),
            }
            .into_iter()
            .map(move |face| Reference::line(id, face))
        })
        .filter_map(|r| {
            let (c, radius) = m.reference_arc(&r).ok()?;
            Some((r, (p.dist(c) - radius).abs()))
        })
        .filter(|(_, d)| *d <= 100.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(r, _)| r)
}

/// A dimension in a 3D view: see its params doc.
pub(super) fn dimension_3d(s: &mut Session, p: &Value) -> R {
    let c = "dimension_3d";
    let m = &s.model;
    let default = absent(p.get("view"))
        || matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    let view = if default {
        m.default_3d()
    } else {
        let v = view_param(c, m, p, false)?;
        if !matches!(m.elements.get(v), Some(Element::View3D(_))) {
            return Err(bad(
                c,
                format!("{} isn't a 3D view; a dimension of points and edges in space goes in a 3D view", view_title(m, v)),
            ));
        }
        Some(v)
    };
    let refs = match p.get("refs") {
        Some(Value::Array(a)) if a.len() == 2 => a,
        _ => return Err(bad(c, "`refs` is two references [{at: [x, y, z], edge?: [[x, y, z], [x, y, z]]}, …]")),
    };
    let one = |v: &Value| -> Result<Ref3, String> {
        let r = serde_json::from_value::<Ref3>(v.clone()).map_err(|e| bad(c, format!("a ref is {{at: [x, y, z], edge?}}: {e}")))?;
        let fine = |q: [f64; 3]| q.iter().all(|x| x.is_finite() && x.abs() <= MAX_COORD);
        if !fine(r.at) || r.edge.is_some_and(|[a, b]| !fine(a) || !fine(b)) {
            return Err(bad(c, format!("a ref's points must be [x, y, z] in mm within ±{MAX_COORD}, got {v}")));
        }
        Ok(r)
    };
    let refs = [one(&refs[0])?, one(&refs[1])?];
    let at = point3_req(c, p, "at")?;
    let type_name = match string(c, p, "type")? {
        Some(t) => t,
        None => m.dimension_type_for_new(DimKind::Aligned),
    };
    let view = match view {
        Some(v) => v,
        None => s.model_mut().insert(Element::View3D(View3D::default_view())),
    };
    let d = Dimension3D { chain: None, view: s.model.guid(view), refs, at, type_name };
    let length = crate::dims3d::length(&d);
    let id = s.model_mut().insert(Element::Dimension3D(d));
    Ok(json!({"id": id, "view": view, "length": hundredth(length)}))
}

pub(super) fn dimension(s: &mut Session, p: &Value) -> R {
    let c = "dimension";
    // With an id, it edits the dimension there rather than making one.
    if let Some(g) = id_opt(c, p, "id")? {
        return dimension_edit(s, p, g);
    }
    let m = &s.model;
    let (level, view) = if !absent(p.get("view")) {
        let id = view_param(c, m, p, false)?;
        if m.section_geometry(id).is_some() {
            (m.guid(id), Some(m.guid(id)))
        } else if matches!(m.elements.get(id), Some(Element::DetailView(_))) {
            // A detail of a plan is a plan of its own: its annotation is in the detail.
            let level = m.plan_level(id).map(|l| m.guid(l)).ok_or_else(|| bad(c, "a detail of a plan needs its parent plan"))?;
            (level, Some(m.guid(id)))
        } else {
            plan_param(c, m, &json!({"level":id}), "level")?
        }
    } else {
        annotation_plan_param(c, m, p, "level")?
    };
    let at = point_req(c, p, "at")?;
    let kind = match string(c, p, "kind")? {
        None => DimKind::Aligned,
        Some(k) => serde_json::from_value(json!(k))
            .map_err(|_| bad(c, format!("`kind` is aligned, linear, angular, radial, diameter or arc_length, not `{k}`")))?,
    };
    let mut orient: Option<Orient> = match string(c, p, "orient")? {
        None => None,
        Some(o) => Some(serde_json::from_value(json!(o)).map_err(|_| bad(c, format!("`orient` is horizontal or vertical, not `{o}`")))?),
    };
    let given = p.get("refs").and_then(Value::as_array).ok_or_else(|| bad(c, "`refs` [ref, …] is required"))?;
    let refs = dimension_refs(c, m, &s.views, level, view, kind, given)?;
    if kind == DimKind::Linear && orient.is_none() {
        // East or west of everything it measures, vertical; else horizontal.
        let xs: Vec<f64> =
            refs.iter().filter_map(|r| crate::drawing_plane::reference(m, view, r).ok()).flat_map(|(a, b)| [a.0, b.0]).collect();
        let beside = xs.iter().all(|&x| x < at.0) || xs.iter().all(|&x| x > at.0);
        orient = Some(if beside && !xs.is_empty() { Orient::Vertical } else { Orient::Horizontal });
    }
    let type_name = match name_param(c, p, "type")? {
        Some(t) => t,
        None => m.dimension_type_for_new(kind),
    };
    let text = |key: &str| string(c, p, key).map(Option::unwrap_or_default);
    let d = Dimension {
        level,
        view,
        ceiling: ceiling_param(c, m, p, view.unwrap_or(level))?,
        kind,
        orient,
        refs,
        at,
        type_name,
        prefix: text("prefix")?,
        suffix: text("suffix")?,
        above: text("above")?,
        below: text("below")?,
        replace: text("replace")?,
        equality: flag(c, p, "equality")?,
        texts: Vec::new(),
        equal: false,
        locked: Vec::new(),
        alignment: false,
    };
    let values: Vec<f64> = m.dimension_values(&d).into_iter().map(hundredth).collect();
    let id = s.model_mut().insert(Element::Dimension(d));
    Ok(json!({"id": id, "values": values}))
}

/// `refs` of a dimension being made or edited: references, `{endpoint}`, or points near what the plan shows.
pub(super) fn dimension_refs(
    c: &str,
    m: &Arc<Model>,
    views: &crate::link::Views,
    level: Guid,
    view: Option<Guid>,
    kind: DimKind,
    given: &[Value],
) -> Result<Vec<Reference>, String> {
    if given.len() > MAX_POINTS {
        return Err(bad(c, format!("`refs` has more than {MAX_POINTS} references")));
    }
    let mut refs: Vec<Reference> = Vec::new();
    if view.is_some_and(|v| m.section_geometry(v).is_some()) {
        return given
            .iter()
            .map(|v| {
                let r: Reference = serde_json::from_value(v.clone())
                    .map_err(|_| bad(c, "a section/elevation dimension needs explicit {id, face?, point?} references"))?;
                let r = resolved_reference(m, r);
                crate::drawing_plane::reference(m, view, &r).map_err(|e| bad(c, e))?;
                Ok(r)
            })
            .collect();
    }
    // What the plan draws, the links' elements with the project's: a point finds a linked wall as it finds one of its own.
    let seen = views.of(m);
    for v in given {
        let near = |q: P2, what: &str| bad(c, format!("no {what} at [{}, {}] on {}", q.0, q.1, level_name(m, level)));
        let endpoint = v.get("endpoint").filter(|_| v.as_object().is_some_and(|o| o.len() == 1));
        if let Some(e) = endpoint {
            let q = point(e).ok_or_else(|| bad(c, format!("`endpoint` is a point [x, y], not {e}")))?;
            refs.push(
                endpoint_near(&seen, level, view, q)
                    .ok_or_else(|| near(q, "end of a wall, a wall face, a door, a window, a column, a grid or a detail line"))?,
            );
            continue;
        }
        let r = match point(v) {
            Some(q) if matches!(kind, DimKind::Radial | DimKind::Diameter) => {
                arc_near(m, level, view, q).ok_or_else(|| near(q, "round column's, curved wall's, circle's or arc's edge"))?
            }
            Some(q) if kind == DimKind::ArcLength => sweep_near(m, level, view, q).ok_or_else(|| near(q, "curved wall or arc"))?,
            Some(q) => {
                // After the first: one parallel to it, or for an angle, one across it.
                let first = refs.first().and_then(|r| seen.reference_line(r).ok());
                let keep = |l: Line| first.is_none_or(|(a, b)| geom::parallel(a, b, l.0, l.1) == (kind == DimKind::Aligned));
                reference_near(&seen, level, q, keep)
                    .ok_or_else(|| near(q, "wall face, wall centre line, wall end, door, window, column, grid line or component's plane"))?
            }
            None => serde_json::from_value::<Reference>(v.clone())
                .map_err(|e| bad(c, format!("{v} is not a reference {{id, face?}} or a point [x, y]: {e}")))?,
        };
        refs.push(r);
    }
    Ok(refs.into_iter().map(|r| resolved_reference(m, kept_reference(m, views, &seen, r))).collect())
}

/// Reference `r` as this project keeps it: to an element the views bring in from a link (by its id there, from
/// [`crate::ids::LINKED`] up, or by its GUID there), it names the link and the element's GUID in the linked file, which never
/// change ([`crate::link::origin_of`]); to the project's own, as it is.
pub(super) fn kept_reference(m: &Arc<Model>, views: &crate::link::Views, seen: &Model, mut r: Reference) -> Reference {
    if r.link.is_some() {
        return r;
    }
    let shown = match r.id.pending() {
        Some(id) => Some(id),
        None if m.elements.id(r.id).is_none() => seen.elements.id(r.id),
        None => None,
    };
    if let Some(id) = shown.filter(|id| crate::link::is_linked(*id))
        && let Some((link, g)) = views.origin_of(m, id)
    {
        r.id = g;
        r.link = Some(m.guid(link));
    }
    r
}

/// Whether two stations' references are one segment's two ends, in either order.
pub(super) fn segment_pair_is(a: &Reference, b: &Reference, c: &Reference, d: &Reference) -> bool {
    (same_reference(a, c) && same_reference(b, d)) || (same_reference(a, d) && same_reference(b, c))
}

/// Where the segment between references `a` and `b` lies in `stations`: its index, when they are two neighbours there.
pub(super) fn segment_of(stations: &[(f64, Line, Reference)], a: &Reference, b: &Reference) -> Option<usize> {
    stations.windows(2).position(|w| segment_pair_is(a, b, &w[0].2, &w[1].2))
}

/// Edits dimension `g`: its references, line, kind, orientation, type, text and equality; its locks and segment texts
/// follow the pairs of references they were on.
pub(super) fn dimension_edit(s: &mut Session, p: &Value, g: Guid) -> R {
    let c = "dimension";
    let m = &s.model;
    let id = m.elements.id(g).ok_or_else(|| bad(c, format!("no element {g}")))?;
    let Some(Element::Dimension(old)) = m.elements.get(id) else {
        return Err(bad(c, format!("{} {id} isn't a dimension", m.elements.get(id).map_or("nothing", |e| e.category()))));
    };
    if old.alignment {
        return Err(bad(c, "an alignment lock's dimension can't be edited: unlock it first"));
    }
    let old = old.clone();
    let mut d = old.clone();
    if let Some(k) = string(c, p, "kind")? {
        d.kind = serde_json::from_value(json!(k))
            .map_err(|_| bad(c, format!("`kind` is aligned, linear, angular, radial, diameter or arc_length, not `{k}`")))?;
    }
    if let Some(o) = string(c, p, "orient")? {
        d.orient = Some(serde_json::from_value(json!(o)).map_err(|_| bad(c, format!("`orient` is horizontal or vertical, not `{o}`")))?);
    }
    if let Some(t) = name_param(c, p, "type")? {
        d.type_name = t;
    }
    if let Some(at) = point_opt(c, p, "at")? {
        d.at = at;
    }
    for (key, slot) in [
        ("prefix", &mut d.prefix),
        ("suffix", &mut d.suffix),
        ("above", &mut d.above),
        ("below", &mut d.below),
        ("replace", &mut d.replace),
    ] {
        if let Some(t) = string(c, p, key)? {
            *slot = t;
        }
    }
    if !absent(p.get("equality")) {
        d.equality = flag(c, p, "equality")?;
    }
    let mut remap = false;
    if let Some(given) = p.get("refs").filter(|v| !v.is_null()) {
        let given = given.as_array().ok_or_else(|| bad(c, format!("`refs` is [ref, …], not {given}")))?;
        let refs = dimension_refs(c, m, &s.views, old.level, old.view, d.kind, given)?;
        if refs.len() < 2 {
            return Err(bad(c, "`refs` is at least two references"));
        }
        if let Some((i, j)) =
            (0..refs.len()).find_map(|i| (i + 1..refs.len()).find(|&j| same_reference(&refs[i], &refs[j])).map(|j| (i, j)))
        {
            return Err(bad(c, format!("`refs` has a duplicate: {} at {i} and {j}", reference_way(&refs[i]))));
        }
        d.refs = refs;
        remap = true;
    }
    if !matches!(d.kind, DimKind::Aligned | DimKind::Linear) {
        d.equal = false;
        d.locked.clear();
    }
    let old_st = m.stations(&old).1;
    if remap {
        let new_st = m.stations(&d).1;
        if d.equal && new_st.len() < 3 {
            return Err(bad(c, "an equal dimension needs two segments at least"));
        }
        d.locked = old
            .locked
            .iter()
            .filter_map(|l| {
                let (a, b) = (old_st.get(l.segment)?.2, old_st.get(l.segment + 1)?.2);
                Some(crate::model::Lock { segment: segment_of(&new_st, &a, &b)?, length: l.length })
            })
            .collect();
        let numbers = m.dimension_labels(&old).len();
        d.texts = old
            .texts
            .iter()
            .filter_map(|t| {
                let segment = if t.segment + 1 < old_st.len() {
                    let (a, b) = (old_st.get(t.segment)?.2, old_st.get(t.segment + 1)?.2);
                    segment_of(&new_st, &a, &b)?
                } else if t.segment < numbers {
                    t.segment.min(new_st.len().saturating_sub(1))
                } else {
                    return None;
                };
                Some(crate::model::SegmentText { segment, ..t.clone() })
            })
            .collect();
        d.texts.sort_by_key(|t| t.segment);
    }
    let values: Vec<f64> = s.model.dimension_values(&d).into_iter().map(hundredth).collect();
    let refs = d.refs.clone();
    s.model_mut().elements.insert(id, Element::Dimension(d));
    Ok(json!({"id": id, "values": values, "refs": refs}))
}

pub(super) fn tag(s: &mut Session, p: &Value) -> R {
    let c = "tag";
    let m = &s.model;
    let offset = point_opt(c, p, "offset")?;
    let leader = flag(c, p, "leader")?;
    let label = string(c, p, "label")?.filter(|l| !l.trim().is_empty());
    let (level, view) = annotation_plan_param(c, m, p, "level")?;
    let ceiling = ceiling_param(c, m, p, view.unwrap_or(level))?;
    let hosts = if absent(p.get("ids")) && absent(p.get("id")) {
        // Tag All: the plan's doors and windows, or its `category`, that have no tag in it.
        let of = string(c, p, "category")?.map(|s| category(&s));
        let kind = of.clone().unwrap_or_else(|| "door and window".into());
        let plan = view.unwrap_or(level);
        let tagged: BTreeSet<Guid> = m
            .elements
            .values()
            .filter_map(|e| match e {
                Element::Tag(t) if m.annotation_in(e, plan, ceiling) => Some(t.host),
                _ => None,
            })
            .collect();
        // What the plan hides isn't tagged: its tag would hang there on nothing.
        let look = Look::of(m, level);
        let open: Vec<Id> = m
            .elements
            .iter()
            .filter(|(id, e)| {
                of.as_deref().map_or(matches!(e, Element::Door(_) | Element::Window(_)), |cat| e.category() == cat)
                    && !tagged.contains(&m.guid(*id))
                    && m.level_of(e) == Some(level)
                    && look.shows(**id)
            })
            .map(|(id, _)| *id)
            .collect();
        if open.is_empty() {
            return Err(bad(c, format!("nothing to tag: {} has no {kind} without a tag", level_name(m, level))));
        }
        open
    } else {
        ids_param(c, m, p)?
    };
    let tags: Vec<Tag> = hosts
        .iter()
        .map(|&host| Tag {
            host: m.guid(host),
            view,
            ceiling,
            offset: offset.unwrap_or_else(|| m.tag_offset(host)),
            leader,
            label: label.clone(),
        })
        .collect();
    let m = s.model_mut();
    let ids: Vec<Id> = tags.into_iter().map(|t| m.insert(Element::Tag(t))).collect();
    Ok(json!({"ids": ids}))
}

pub(super) fn text_note(s: &mut Session, p: &Value) -> R {
    let c = "text";
    if p.get("size").is_some() {
        return Err(bad(c, "a note's size is in its `lettering`: {size: 5}, or its text type's: give `type` (`text_type` lists them)"));
    }
    only(
        c,
        p,
        &[
            "text",
            "at",
            "view",
            "ceiling",
            "type",
            "lettering",
            "angle",
            "align",
            "alignment_width",
            "wrap",
            "anchor",
            "readable",
            "leader",
            "leader_kind",
            "override_format",
            "runs",
        ],
    )?;
    let m = &s.model;
    let text = note_text(c, p)?.ok_or_else(|| bad(c, "`text` is required"))?;
    let at = point_req(c, p, "at")?;
    let view = view_param(c, m, p, true)?;
    let type_name = match name_param(c, p, "type")? {
        Some(n) => n,
        None => crate::text::default_type(&m.text_types).cloned().ok_or_else(|| bad(c, "the project has no text type; make one first"))?,
    };
    let lettering = match p.get("lettering") {
        None | Some(Value::Null) => None,
        Some(v) => Some(Box::new(super::note_types::own_lettering(c, v, &m.text_types.get(&type_name).cloned().unwrap_or_default())?)),
    };
    let leader_kind = match name_param(c, p, "leader_kind")? {
        None => LeaderKind::Straight,
        Some(n) => serde_json::from_value(Value::String(n.clone()))
            .map_err(|_| bad(c, format!("`leader_kind` is straight, two_segment or curved, not `{n}`")))?,
    };
    let runs = match p.get("runs") {
        v if absent(v) => Vec::new(),
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`runs`: {e}")))?,
        None => Vec::new(),
    };
    let n = Note {
        alignment_width: num(c, p, "alignment_width")?,
        align: match name_param(c, p, "align")? {
            None => Default::default(),
            Some(v) => serde_json::from_value(Value::String(v)).map_err(|_| bad(c, "align must be left, center, right or justify"))?,
        },
        wrap: flag(c, p, "wrap")?,
        anchor: match name_param(c, p, "anchor")? {
            None => Default::default(),
            Some(v) => serde_json::from_value(Value::String(v.clone())).map_err(|_| {
                bad(c, format!("`anchor` is top_left, top, top_right, left, center, right, bottom_left, bottom or bottom_right, not `{v}`"))
            })?,
        },
        readable: flag(c, p, "readable")?,
        lettering,
        view: m.guid(view),
        ceiling: ceiling_param(c, m, p, view)?,
        at,
        text,
        type_name,
        size: None,
        angle: num(c, p, "angle")?.unwrap_or(0.0),
        leader: point_opt(c, p, "leader")?,
        leader_kind,
        override_format: flag(c, p, "override_format")?,
        runs,
    };
    let id = s.model_mut().insert(Element::Text(n));
    Ok(json!({"id": id}))
}

pub(super) fn annotation(s: &mut Session, p: &Value) -> R {
    let c = "annotation";
    only(c, p, &["object", "variant", "sheet", "view", "at", "angle", "mirrored", "values"])?;
    let m = &s.model;
    let object = placement_key(c, m, p)?.ok_or_else(|| bad(c, "`object` is required"))?;
    let f = m.objects.get(&object).ok_or_else(|| {
        let names: Vec<&str> = m.objects.keys().map(String::as_str).collect();
        bad(c, format!("object `{object}` doesn't exist (there are: {})", names.join(", ")))
    })?;
    if f.is_title_block() {
        return Err(bad(c, format!("object `{object}` is a title block: put it on a sheet with `title_block {{sheet, type}}`")));
    }
    if !f.is_annotation() {
        return Err(bad(c, format!("object `{object}` is a component: place it with `component`, or make its category `annotation`")));
    }
    let type_name = match string(c, p, "variant")? {
        Some(t) => t,
        None => f.types.keys().next().cloned().ok_or_else(|| bad(c, format!("object `{object}` has no variant")))?,
    };
    let sheet = match p.get("sheet").filter(|v| !v.is_null()) {
        None => None,
        Some(Value::String(n)) => Some(m.sheet_numbered(n).ok_or_else(|| bad(c, format!("no sheet numbered `{n}`")))?),
        Some(v) => Some(v.as_u64().filter(|id| m.sheet(*id).is_some()).ok_or_else(|| bad(c, format!("`sheet`: {v} is not a sheet")))?),
    };
    let view = match p.get("view").filter(|v| !v.is_null()) {
        None => None,
        Some(_) if sheet.is_some() => return Err(bad(c, "`sheet` or `view`, not both: where the symbol goes")),
        Some(_) => Some(view_param(c, m, p, false)?),
    };
    let (view, sheet_number) = match (sheet, view) {
        (Some(sh), None) => (sh, Some(m.sheet(sh).map_or_else(String::new, |s| s.number.clone()))),
        (None, Some(v)) => {
            if !matches!(m.elements.get(v), Some(Element::Level(_) | Element::PlanView(_) | Element::Section(_) | Element::Elevation(_))) {
                return Err(bad(c, "`view` is a sheet, a plan, a ceiling plan, a section, an elevation or a detail view"));
            }
            (v, None)
        }
        (None, None) => return Err(bad(c, "`sheet` or `view` is required: where the symbol goes")),
        (Some(_), Some(_)) => return Err(bad(c, "`sheet` or `view`, not both: where the symbol goes")),
    };
    let view_guid = m.guid(view);
    let at = point_req(c, p, "at")?;
    let params: BTreeMap<String, Value> = match p.get("values") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(Value::Object(o)) => o.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        Some(v) => return Err(bad(c, format!("`values` is {{parameter: value}}, not {v}"))),
    };
    if let Some(k) = params.keys().find(|k| !f.parameters.iter().any(|p| p.name == **k)) {
        let names: Vec<&str> = f.parameters.iter().map(|p| p.name.as_str()).collect();
        return Err(bad(c, format!("`values`: `{k}` isn't a parameter of `{object}` (there are: {})", names.join(", "))));
    }
    f.check_input_edits(&type_name, &BTreeMap::new(), &params).map_err(|why| bad(c, why))?;
    let values = f.values(&type_name, &params).map_err(|e| bad(c, e))?;
    crate::object::annotation::marks(f, &values).map_err(|e| bad(c, e))?;
    let size = crate::object::annotation::bounds(f, &values)
        .map_err(|e| bad(c, e))?
        .map_or(json!([0.0, 0.0]), |[lo, hi]| json!([hi.0 - lo.0, hi.1 - lo.1]));
    let scale = f.scale_with_view;
    let upright = f.text_upright;
    let rotates = f.text_rotates;
    let id = s.model_mut().insert(Element::Annotation(Annotation {
        view: view_guid,
        object: object.clone(),
        type_name: type_name.clone(),
        at,
        angle: num(c, p, "angle")?.unwrap_or(0.0),
        mirrored: flag(c, p, "mirrored")?,
        params,
    }));
    let mut out = json!({"id": id, "object": object, "variant": type_name, "view": view_guid, "at": at, "size": size,
        "scale_with_view": scale, "text_upright": upright, "text_rotates": rotates});
    if let Some(n) = sheet_number {
        out["sheet"] = json!(n);
    }
    Ok(out)
}

/// A note's `text`: up to [`crate::text::MAX_NOTE`] characters.
pub(super) fn note_text(c: &str, p: &Value) -> Result<Option<String>, String> {
    match p.get("text") {
        v if absent(v) => Ok(None),
        Some(Value::String(t)) if t.chars().count() <= crate::text::MAX_NOTE => Ok(Some(t.clone())),
        Some(v) => Err(bad(c, format!("`text` must be text of at most {} characters, got {v}", crate::text::MAX_NOTE))),
        None => Ok(None),
    }
}

/// The sheet or view a table annotation is in: `sheet` by number, name or id, else `view`.
pub(super) fn table_view(c: &str, m: &Model, p: &Value) -> Result<Guid, String> {
    if let Some(v) = p.get("sheet").filter(|v| !absent(Some(v))) {
        let id = match v {
            Value::String(n) if Guid::parse(n).is_none() => m.sheet_numbered(n).ok_or_else(|| bad(c, format!("there's no sheet `{n}`")))?,
            _ => element_id(c, m, v)?,
        };
        if m.sheet(id).is_none() {
            return Err(bad(c, format!("{id} isn't a sheet")));
        }
        return Ok(m.guid(id));
    }
    let view = view_param(c, m, p, true)?;
    Ok(m.guid(view))
}

/// The table a table command edits, when it gives an `id`.
pub(super) fn table_edit(c: &str, m: &Model, p: &Value) -> Result<Option<TableAnnotation>, String> {
    match p.get("id") {
        v if absent(v) => Ok(None),
        Some(v) => {
            let id = element_id(c, m, v)?;
            match m.elements.get(id) {
                Some(Element::Table(t)) => Ok(Some(t.clone())),
                Some(e) => Err(bad(c, format!("{id} is a {}, not a table", e.category()))),
                None => Err(bad(c, format!("there's no element {id}"))),
            }
        }
        None => Ok(None),
    }
}

/// The columns a table command gives: names alone, or in full.
pub(super) fn table_columns(c: &str, p: &Value) -> Result<Option<Vec<TableColumn>>, String> {
    match p.get("columns") {
        v if absent(v) => Ok(None),
        Some(Value::Array(list)) => list
            .iter()
            .map(|v| match v {
                Value::String(s) => Ok(TableColumn { heading: s.clone(), ..TableColumn::default() }),
                v => serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`columns`: {e}"))),
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Some(v) => Err(bad(c, format!("`columns` is a list, not {v}"))),
        None => Ok(None),
    }
}

/// A table command's rows: literal text, or `{value, source}`.
pub(super) fn table_rows(c: &str, p: &Value) -> Result<Option<Vec<Vec<Cell>>>, String> {
    match p.get("rows") {
        v if absent(v) => Ok(None),
        Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|e| bad(c, format!("`rows`: {e}"))),
        None => Ok(None),
    }
}

pub(super) fn table_merges(c: &str, p: &Value) -> Result<Option<Vec<Merge>>, String> {
    match p.get("merges") {
        v if absent(v) => Ok(None),
        Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|e| bad(c, format!("`merges`: {e}"))),
        None => Ok(None),
    }
}

pub(super) fn table_style(c: &str, p: &Value) -> Result<Option<TableStyle>, String> {
    match p.get("style") {
        v if absent(v) => Ok(None),
        Some(Value::String(name)) if name == "KD" => Ok(Some(TableStyle { heading_fill: true, row_height: 6.0, ..TableStyle::default() })),
        Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|e| bad(c, format!("`style`: {e}"))),
        None => Ok(None),
    }
}

/// Text items of a note block.
pub(super) fn table_items(c: &str, p: &Value) -> Result<Option<Vec<String>>, String> {
    match p.get("items") {
        v if absent(v) => Ok(None),
        Some(Value::Array(list)) => list
            .iter()
            .map(|v| v.as_str().map(String::from).ok_or_else(|| bad(c, format!("`items` is a list of text, not {v}"))))
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Some(v) => Err(bad(c, format!("`items` is a list of text, not {v}"))),
        None => Ok(None),
    }
}

/// Apply what a table command gives to `t`.
pub(super) fn table_apply(c: &str, p: &Value, t: &mut TableAnnotation) -> Result<(), String> {
    if let Some(at) = point_opt(c, p, "at")? {
        t.at = at;
    }
    if let Some(columns) = table_columns(c, p)? {
        t.columns = columns;
    }
    if let Some(rows) = table_rows(c, p)? {
        t.rows = rows;
    }
    if let Some(merges) = table_merges(c, p)? {
        t.merges = merges;
    }
    if let Some(style) = table_style(c, p)? {
        t.style = style;
    }
    if let Some(title) = string(c, p, "title")? {
        t.title = title;
    }
    if let Some(width) = num(c, p, "width")? {
        t.width = width;
    }
    if let Some(category) = string(c, p, "category")? {
        t.category = category;
    }
    if let Some(types) = p.get("types").filter(|v| !absent(Some(v))) {
        t.types = serde_json::from_value(types.clone()).map_err(|e| bad(c, format!("`types`: {e}")))?;
    }
    if let Some(items) = table_items(c, p)? {
        t.items = items;
    }
    Ok(())
}

pub(super) fn table_note(s: &mut Session, p: &Value) -> R {
    let c = "table";
    only(c, p, &["id", "sheet", "view", "at", "columns", "rows", "merges", "style", "title", "width"])?;
    let m = &s.model;
    let edit_id = p.get("id").filter(|v| !absent(Some(v))).map(|v| element_id(c, m, v)).transpose()?;
    let mut t = match table_edit(c, m, p)? {
        Some(t) => t,
        None => TableAnnotation {
            view: table_view(c, m, p)?,
            at: point_req(c, p, "at")?,
            kind: TableKind::Table,
            columns: vec![
                TableColumn { heading: String::new(), ..TableColumn::default() },
                TableColumn { heading: String::new(), ..TableColumn::default() },
            ],
            rows: vec![vec![Cell::literal(""), Cell::literal("")]],
            ..TableAnnotation::default()
        },
    };
    table_apply(c, p, &mut t)?;
    if p.get("sheet").is_some() || p.get("view").is_some() {
        t.view = table_view(c, m, p)?;
    }
    if t.columns.is_empty() {
        t.columns = vec![TableColumn { heading: String::new(), ..TableColumn::default() }];
    }
    if t.rows.is_empty() {
        t.rows = vec![vec![Cell::literal(""); t.columns.len()]];
    }
    crate::table::check(m, &t).map_err(|e| bad(c, e))?;
    let (w, h) = crate::table::size(m, &t);
    let id = match edit_id {
        Some(id) => {
            s.model_mut().elements.insert(id, Element::Table(t));
            id
        }
        None => s.model_mut().insert(Element::Table(t)),
    };
    Ok(json!({"id": id, "kind": "table", "size": [w, h]}))
}

pub(super) fn legend_note(s: &mut Session, p: &Value) -> R {
    let c = "legend";
    only(c, p, &["id", "sheet", "view", "at", "category", "types", "columns", "title", "width", "style", "merges"])?;
    let m = &s.model;
    let edit_id = p.get("id").filter(|v| !absent(Some(v))).map(|v| element_id(c, m, v)).transpose()?;
    let edited = table_edit(c, m, p)?;
    let mut t = match edited.clone() {
        Some(t) => t,
        None => TableAnnotation {
            view: table_view(c, m, p)?,
            at: point_req(c, p, "at")?,
            kind: TableKind::Legend,
            columns: vec![
                TableColumn { heading: "Type".into(), ..TableColumn::default() },
                TableColumn { heading: "Thickness".into(), ..TableColumn::default() },
            ],
            ..TableAnnotation::default()
        },
    };
    t.kind = TableKind::Legend;
    table_apply(c, p, &mut t)?;
    if p.get("sheet").is_some() || p.get("view").is_some() {
        t.view = table_view(c, m, p)?;
    }
    if t.category.trim().is_empty() {
        return Err(bad(c, "`category` is required: a legend shows one category's types"));
    }
    // A new legend, or one whose category, types or columns changed, reads its types again.
    if edited.is_none() || p.get("category").is_some() || p.get("types").is_some() || p.get("columns").is_some() {
        t.rows = crate::table::legend_rows(m, &t.category, &t.types, &t.columns);
    }
    crate::table::check(m, &t).map_err(|e| bad(c, e))?;
    let (w, h) = crate::table::size(m, &t);
    let id = match edit_id {
        Some(id) => {
            s.model_mut().elements.insert(id, Element::Table(t));
            id
        }
        None => s.model_mut().insert(Element::Table(t)),
    };
    Ok(json!({"id": id, "kind": "legend", "size": [w, h]}))
}

pub(super) fn note_block(s: &mut Session, p: &Value) -> R {
    let c = "note_block";
    only(c, p, &["id", "sheet", "view", "at", "width", "items", "title", "style", "columns", "rows"])?;
    let m = &s.model;
    let edit_id = p.get("id").filter(|v| !absent(Some(v))).map(|v| element_id(c, m, v)).transpose()?;
    let edited = table_edit(c, m, p)?;
    let mut t = match edited.clone() {
        Some(t) => t,
        None => TableAnnotation {
            view: table_view(c, m, p)?,
            at: point_req(c, p, "at")?,
            kind: TableKind::Notes,
            columns: vec![TableColumn { heading: String::new(), ..TableColumn::default() }],
            ..TableAnnotation::default()
        },
    };
    t.kind = TableKind::Notes;
    table_apply(c, p, &mut t)?;
    if p.get("sheet").is_some() || p.get("view").is_some() {
        t.view = table_view(c, m, p)?;
    }
    if t.columns.is_empty() {
        t.columns = vec![TableColumn { heading: String::new(), ..TableColumn::default() }];
    }
    t.rows = t.items.iter().enumerate().map(|(i, item)| vec![Cell::literal(format!("{}. {item}", i + 1))]).collect();
    if t.rows.is_empty() {
        return Err(bad(c, "`items` is required: a note block needs at least one item"));
    }
    crate::table::check(m, &t).map_err(|e| bad(c, e))?;
    let (w, h) = crate::table::size(m, &t);
    let id = match edit_id {
        Some(id) => {
            s.model_mut().elements.insert(id, Element::Table(t));
            id
        }
        None => s.model_mut().insert(Element::Table(t)),
    };
    Ok(json!({"id": id, "kind": "notes", "size": [w, h]}))
}

pub(super) fn refresh_table(s: &mut Session, p: &Value) -> R {
    let c = "refresh_table";
    only(c, p, &["id", "ids"])?;
    let ids = ids_param(c, &s.model, p)?;
    let mut kept: Vec<(Id, TableAnnotation)> = Vec::new();
    for id in ids {
        let Some(Element::Table(t)) = s.model.elements.get(id) else {
            return Err(bad(c, format!("{id} isn't a table")));
        };
        let mut t = t.clone();
        crate::table::refresh(&s.model, &mut t).map_err(|e| bad(c, e))?;
        kept.push((id, t));
    }
    let mut out = Vec::new();
    for (id, t) in kept {
        let (w, h) = crate::table::size(&s.model, &t);
        let shown = crate::table::shown(&s.model, &t);
        out.push(json!({"id": id, "kind": t.kind.category(), "columns": shown.headings, "rows": shown.rows, "size": [w, h]}));
        s.model_mut().elements.insert(id, Element::Table(t));
    }
    Ok(json!({"tables": out}))
}
