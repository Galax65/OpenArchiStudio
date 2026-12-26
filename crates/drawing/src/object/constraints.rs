//! What `object::constraints` has beside its part in `openarchistudio-parametric`.

pub use openarchistudio_model::object::constraints::*;
// Not the `Transform` that comes in with `super`.
use super::sketch::FormCurve;
use super::*;
use crate::geom::P2;
use crate::view3d::add;
use crate::view3d::cross;
use crate::view3d::dot;
use crate::view3d::mul;
pub use openarchistudio_model::object::constraints::Transform;
pub use pivot::pivot_marks;
pub use pivot::pivot_targets;
use std::collections::BTreeMap;
use std::collections::HashMap;

pub mod pivot;

/// The dimensions of `flexed` (`drawn`, the object as drawn, flexed for `values`) drawn in view `which` of `st`. An angular
/// one measures the sector it was drawn in, whichever way its lines have turned since.
pub fn marks(
    drawn: &ObjectDefinition,
    flexed: &ObjectDefinition,
    values: &BTreeMap<String, Val>,
    st: &views::Staged,
    which: views::Which,
) -> Vec<DimMark> {
    let view = DimView::of(which);
    let mut out = Vec::new();
    let mut read = HashMap::new();
    let shown = flexed.dimensions.iter().filter(|d| d.view == view).flat_map(|d| d.refs.iter().copied());
    let Ok(problem) = Problem::new(flexed, shown, values, &mut read, &mut Meter::default()) else { return out };
    let mut drawn_read = HashMap::new();
    let angular = drawn.dimensions.iter().filter(|d| d.view == view && d.kind == DimKind::Angular).flat_map(|d| d.refs.iter().copied());
    let as_drawn = Problem::new(drawn, angular, values, &mut drawn_read, &mut Meter::default()).ok();
    for (index, d) in flexed.dimensions.iter().enumerate().filter(|(_, d)| d.view == view) {
        let (points, lengths) = if d.kind == DimKind::Angular {
            // The sector as drawn (a dimension being placed, which the drawn object hasn't, as it is now).
            let signs = match drawn.dimensions.get(index).filter(|x| x.guid == d.guid && x.refs == d.refs) {
                Some(x) => as_drawn.as_ref().and_then(|p| p.angle_signs(x).ok()),
                None => problem.angle_signs(d).ok(),
            };
            let Some(signs) = signs else { continue };
            let Ok(angles) = problem.angles(d, &signs) else { continue };
            let mut seen = Vec::new();
            for r in &d.refs {
                let Ok((p, w)) = problem.in_view(r, view) else { break };
                seen.push((P2(p.0.v, p.1.v), P2(w.0.v, w.1.v)));
            }
            let Ok(now) = ray_signs(&seen, P2(0.0, 0.0)) else { continue };
            let (a, b) = view_axes(view);
            let eye = view.eye();
            let depth = mul(eye, dot(d.at, eye));
            let to3 = |p: P2| add(add(mul(a, p.0), mul(b, p.1)), depth);
            let radius = (P2(dot(d.at, a), dot(d.at, b)) - now.vertex).length();
            if !(radius > 1e-6 && radius.is_finite()) {
                continue;
            }
            let mut points = vec![st.to_view(which, to3(now.vertex))];
            for ((_, w), s) in seen.iter().zip(&signs.rays) {
                points.push(st.to_view(which, to3(now.vertex + (*w * *s).unit() * radius)));
            }
            (points, angles.iter().map(|x| degrees(x.v)).collect::<Vec<f64>>())
        } else if d.kind.is_aligned() {
            let Ok((m, p)) = problem.stations(d, values, &mut read) else { continue };
            let base = dot(d.at, m);
            let points: Vec<P2> = p.iter().map(|s| st.to_view(which, add(d.at, mul(m, s - base)))).collect();
            (points, p.windows(2).map(|w| (w[1] - w[0]).abs()).collect::<Vec<f64>>())
        } else {
            let Ok((c, r, frame)) = problem.circle(d) else { continue };
            // Toward where it is placed, in the circle's plane.
            let (centre, _) = frame.local(c);
            let (toward, _) = frame.local(d.at);
            let way = (toward - centre).unit();
            let way = if way.length() > 0.5 { way } else { P2(1.0, 0.0) };
            let rim = |k: f64| st.to_view(which, frame.point(centre + way * (r * k), 0.0));
            let points = if d.kind == DimKind::Radial { vec![st.to_view(which, c), rim(1.0)] } else { vec![rim(-1.0), rim(1.0)] };
            (points, vec![r * d.kind.times()])
        };
        let (Some(&a), Some(&b)) = (points.first(), points.last()) else { continue };
        let along = if d.kind.is_aligned() {
            let m = problem.way(d).unwrap_or([1.0, 0.0, 0.0]);
            st.to_view(which, add(d.at, m)) - st.to_view(which, d.at)
        } else if d.kind == DimKind::Angular {
            points.get(1).map_or(b - a, |p| *p - a)
        } else {
            b - a
        };
        let len = along.dot(along).sqrt();
        if len < 1e-9 || !len.is_finite() {
            continue;
        }
        let along = along * (1.0 / len);
        let across = P2(-along.1, along.0);
        let locked = (0..lengths.len()).map(|i| d.is_locked(i)).collect();
        out.push(DimMark {
            index,
            points,
            along,
            across,
            lengths,
            label: d.label.clone(),
            locked,
            equal: d.equal,
            alignment: d.alignment,
            kind: d.kind,
        });
    }
    out
}

/// The extrusion ends of `flexed` view `which` sees edge on, each as the segment it is drawn as (the view's mm): what a
/// dimension or Align may pick besides the planes.
pub fn end_faces(
    flexed: &ObjectDefinition,
    values: &BTreeMap<String, Val>,
    st: &views::Staged,
    which: views::Which,
) -> Vec<(DimRef, P2, P2)> {
    let eye = DimView::of(which).eye();
    let mut out = Vec::new();
    let mut read = HashMap::new();
    for (i, form) in flexed.forms.iter().enumerate() {
        if form.faceted() || form.axis().is_some() || form.kind().swept() || form.guid.is_nil() {
            continue;
        }
        let Ok(frame) = flexed.frame(&form.host) else { continue };
        let z = frame.z;
        if dot(z, eye).abs() > PARALLEL {
            continue;
        }
        let Some(dir) = unit3(cross(z, eye)) else { continue };
        let ring = views::outline(flexed, values, st, which, i);
        if ring.is_empty() {
            continue;
        }
        for end in [Extent::Start, Extent::End] {
            let Ok(t) = number(end_expr(form, end), values, &mut read) else { continue };
            let base = add(frame.origin, mul(z, t));
            let (o, step) = (st.to_view(which, base), st.to_view(which, add(base, dir)));
            let dv = step - o;
            let l2 = dv.dot(dv);
            if l2 < 1e-12 {
                continue;
            }
            let ts: Vec<f64> = ring.iter().map(|q| (*q - o).dot(dv) / l2).collect();
            let (lo, hi) = ts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), t| (a.min(*t), b.max(*t)));
            if lo.is_finite() && hi.is_finite() {
                out.push((DimRef::Form(form.guid, end), o + dv * lo, o + dv * hi));
            }
        }
    }
    out
}

/// The straight lines of `flexed`'s sketches view `which` sees edge on (F7b), each as the segment it is drawn as (the view's
/// mm): a line of a sketch on a plane the view sees flat, where it is drawn; and an extrusion's side where its line runs the
/// way the view looks, from its start to its end (Revit's face of the extrusion). What a dimension or Align picks of a form.
pub fn sketch_faces(
    flexed: &ObjectDefinition,
    values: &BTreeMap<String, Val>,
    st: &views::Staged,
    which: views::Which,
) -> Vec<(DimRef, P2, P2)> {
    let eye = DimView::of(which).eye();
    let mut out = Vec::new();
    let mut read = HashMap::new();
    for form in &flexed.forms {
        if form.faceted() || form.guid.is_nil() {
            continue;
        }
        let Ok(host) = flexed.frame(&form.host) else { continue };
        let profiles = super::forms::profile_frames(form, &host, &mut |e| number(e, values, &mut read));
        let host_flat = parallel(host.z, eye);
        // A side face seen edge on is an extrusion's alone: a blend's sides lean, a sweep's follow its path.
        let edge = dot(host.z, eye).abs() <= PARALLEL && form.kind() == super::forms::FormKind::Extrusion;
        if !host_flat && !edge && !profiles.iter().any(|p| parallel(p.z, eye)) {
            continue;
        }
        let ends = if edge {
            match (number(&form.from, values, &mut read), number(&form.to, values, &mut read)) {
                (Ok(a), Ok(b)) => (a, b),
                _ => continue,
            }
        } else {
            (0.0, 0.0)
        };
        for (k, l) in form.plane_lines().enumerate().filter(|(_, l)| !l.guid.is_nil()) {
            // A profile's line on its own plane, seen flat or not at all.
            let group = form.plane_group(k);
            let (frame, flat, edge) = match group {
                0 | 1 => (host, host_flat, edge),
                _ => match profiles.get(group - 2) {
                    Some(p) => (*p, parallel(p.z, eye), false),
                    None => continue,
                },
            };
            if !flat && !edge {
                continue;
            }
            let FormCurve::Line { start, end, turn } = &l.curve else { continue };
            let mut num = |e| number(e, values, &mut read);
            let (Ok(ax), Ok(ay), Ok(bx), Ok(by)) = (num(&start[0]), num(&start[1]), num(&end[0]), num(&end[1])) else { continue };
            if turn.as_ref().is_some_and(|t| num(t) != Ok(0.0)) {
                continue;
            }
            let (a, b) = (P2(ax, ay), P2(bx, by));
            if a.dist(b) < 1e-6 {
                continue;
            }
            let r = DimRef::Sketch(form.guid, l.guid);
            if flat {
                out.push((r, st.to_view(which, frame.point(a, 0.0)), st.to_view(which, frame.point(b, 0.0))));
            } else if parallel(frame.dir((b - a).unit()), eye) {
                out.push((r, st.to_view(which, frame.point(a, ends.0)), st.to_view(which, frame.point(a, ends.1))));
            }
        }
    }
    out
}

/// The circles and arcs of `flexed`'s sketches on planes view `which` sees flat (F7b, arcs F7c): what a radial dimension
/// picks, and whose centre a dimension or Align picks.
pub fn sketch_circles(flexed: &ObjectDefinition, values: &BTreeMap<String, Val>, st: &views::Staged, which: views::Which) -> Vec<Round> {
    let eye = DimView::of(which).eye();
    let mut out = Vec::new();
    let mut read = HashMap::new();
    for form in &flexed.forms {
        if form.faceted() || form.guid.is_nil() {
            continue;
        }
        let Ok(host) = flexed.frame(&form.host) else { continue };
        let profiles = super::forms::profile_frames(form, &host, &mut |e| number(e, values, &mut read));
        for (k, l) in form.plane_lines().enumerate().filter(|(_, l)| !l.guid.is_nil()) {
            // On its host, or a profile's line on its own plane: seen flat.
            let group = form.plane_group(k);
            let Some(frame) = (if group < 2 { Some(host) } else { profiles.get(group - 2).copied() }) else { continue };
            if !parallel(frame.z, eye) {
                continue;
            }
            let at = |p: P2| st.to_view(which, frame.point(p, 0.0));
            let r = DimRef::Sketch(form.guid, l.guid);
            let mut num = |e| number(e, values, &mut read);
            match &l.curve {
                FormCurve::Circle { centre, radius } => {
                    let (Ok(x), Ok(y), Ok(radius)) = (num(&centre[0]), num(&centre[1]), num(radius)) else { continue };
                    out.push(Round { r, centre: at(P2(x, y)), radius, arc: None });
                }
                FormCurve::Line { start, end, turn: Some(t) } => {
                    let (Ok(ax), Ok(ay), Ok(bx), Ok(by), Ok(t)) = (num(&start[0]), num(&start[1]), num(&end[0]), num(&end[1]), num(t))
                    else {
                        continue;
                    };
                    let (a, b, t) = (P2(ax, ay), P2(bx, by), t.to_radians());
                    if t == 0.0 || a.dist(b) < 1e-9 || !t.is_finite() {
                        continue;
                    }
                    let c = arc_centre(a, b, t);
                    let from = (a.1 - c.1).atan2(a.0 - c.0) + t / 2.0;
                    let radius = arc_radius(a, b, t);
                    let m = c + P2(from.cos(), from.sin()) * radius;
                    out.push(Round { r, centre: at(c), radius, arc: Some([at(a), at(m), at(b)]) });
                }
                FormCurve::Line { .. } => {}
            }
        }
    }
    out
}

/// The reference lines of `flexed` view `which` sees a face of edge on, each by that face and the segment the line is drawn
/// as (the view's mm): what a dimension or Align picks of a reference line (its vertical face in a plan of a line drawn on
/// a level, its horizontal one in an elevation that sees it along).
pub fn line_faces(flexed: &ObjectDefinition, st: &views::Staged, which: views::Which) -> Vec<(DimRef, P2, P2)> {
    let eye = DimView::of(which).eye();
    let mut out = Vec::new();
    for l in flexed.lines.iter().filter(|l| !l.guid.is_nil()) {
        let (a, b) = (st.to_view(which, l.start), st.to_view(which, l.end));
        if a.dist(b) < 1e-6 {
            continue;
        }
        for face in [Face::Vertical, Face::Horizontal] {
            if let Ok(fr) = flexed.frame(&PlaneRef::Line(l.guid, face))
                && dot(fr.z, eye).abs() <= PARALLEL
            {
                out.push((DimRef::Line(l.guid, face), a, b));
                break;
            }
        }
    }
    out
}
