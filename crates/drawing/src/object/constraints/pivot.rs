//! What `object::constraints::pivot` has beside its part in `openarchistudio-parametric`.

use super::*;
use crate::geom::P2;
use crate::ids::Guid;
use crate::view3d::add;
use crate::view3d::cross;
use crate::view3d::mul;
pub use openarchistudio_model::object::constraints::pivot::*;
use std::collections::BTreeMap;
use std::collections::HashMap;

/// The pivots of `flexed` (`values` the type's) as view `which` of `st` draws them.
pub fn pivot_marks(flexed: &ObjectDefinition, values: &BTreeMap<String, Val>, st: &views::Staged, which: views::Which) -> Vec<PivotMark> {
    let eye = DimView::of(which).eye();
    let mut out = Vec::new();
    for (e, piv) in flexed.pivots() {
        let (Some(element), Ok(r)) = (flexed.pivoted_guid(e), flexed.rotation(e)) else { continue };
        let swing = flexed.swing_value(piv, values);
        let swing = flexed.swing_now(e, swing).unwrap_or(swing);
        let centre = st.to_view(which, r.frame.origin);
        let along = parallel(r.frame.z, eye);
        let grip = along.then(|| st.to_view(which, add(r.frame.origin, mul(r.arm, r.reach))));
        let mut range = Vec::new();
        if along && (piv.min.is_some() || piv.max.is_some()) && r.reach > 1e-6 {
            let (lo, hi) = piv.range();
            let arm = dot(r.arm, r.frame.y).atan2(dot(r.arm, r.frame.x));
            let base = arm - swing.to_radians();
            let steps = (((hi - lo).abs() / 3.0).ceil() as usize).clamp(2, 240);
            for k in 0..=steps {
                let t = base + (lo + (hi - lo) * k as f64 / steps as f64).to_radians();
                let p = add(r.frame.origin, add(mul(r.frame.x, r.reach * t.cos()), mul(r.frame.y, r.reach * t.sin())));
                range.push(st.to_view(which, p));
            }
        }
        out.push(PivotMark { element, centre, grip, range, swing });
    }
    out
}

/// The points of `flexed` a pivot may be pinned to in view `which` (the view's mm): where the traces of two planes that
/// hold the way the view looks cross, each reference line's ends and each point of a sketch seen flat.
pub fn pivot_targets(
    flexed: &ObjectDefinition,
    values: &BTreeMap<String, Val>,
    st: &views::Staged,
    which: views::Which,
) -> Vec<(PivotPoint, P2)> {
    let eye = DimView::of(which).eye();
    let mut out = Vec::new();
    let traces: Vec<(Guid, Frame)> =
        flexed.planes.iter().map(|p| (p.guid, p.frame())).filter(|(_, f)| dot(f.z, eye).abs() <= 1e-6).collect();
    for (i, (a, fa)) in traces.iter().enumerate() {
        for (b, fb) in traces.iter().skip(i + 1) {
            if parallel(fa.z, fb.z) {
                continue;
            }
            // Where they cross: on both, in the view's plane through the object's origin.
            let (na, nb) = (fa.z, fb.z);
            let (ca, cb) = (dot(na, fa.origin), dot(nb, fb.origin));
            let d = cross(na, nb);
            let k = dot(d, d);
            if k < 1e-12 {
                continue;
            }
            let p = mul(add(mul(cross(nb, d), ca), mul(cross(d, na), cb)), 1.0 / k);
            if p.iter().all(|x| x.is_finite()) {
                out.push((PivotPoint::Crossing(*a, *b), st.to_view(which, p)));
            }
        }
    }
    for l in flexed.lines.iter().filter(|l| !l.guid.is_nil()) {
        out.push((PivotPoint::LineEnd(l.guid, Spot::Start), st.to_view(which, l.start)));
        out.push((PivotPoint::LineEnd(l.guid, Spot::End), st.to_view(which, l.end)));
    }
    let mut read = HashMap::new();
    for form in flexed.forms.iter().filter(|f| !f.faceted() && !f.guid.is_nil()) {
        let Ok(frame) = flexed.frame(&form.host) else { continue };
        if !parallel(frame.z, eye) {
            continue;
        }
        for l in form.sketch.iter().filter(|l| !l.guid.is_nil()) {
            let mut num = |e| number(e, values, &mut read);
            match &l.curve {
                FormCurve::Line { start, end, .. } => {
                    let (Ok(ax), Ok(ay), Ok(bx), Ok(by)) = (num(&start[0]), num(&start[1]), num(&end[0]), num(&end[1])) else { continue };
                    out.push((PivotPoint::Sketch(form.guid, l.guid, Spot::Start), st.to_view(which, frame.point(P2(ax, ay), 0.0))));
                    out.push((PivotPoint::Sketch(form.guid, l.guid, Spot::End), st.to_view(which, frame.point(P2(bx, by), 0.0))));
                }
                FormCurve::Circle { centre, .. } => {
                    let (Ok(x), Ok(y)) = (num(&centre[0]), num(&centre[1])) else { continue };
                    out.push((PivotPoint::Sketch(form.guid, l.guid, Spot::Centre), st.to_view(which, frame.point(P2(x, y), 0.0))));
                }
            }
        }
    }
    out
}
