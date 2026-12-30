//! An ordered extension entirely enclosed by a taller continuation and
//! a deep cross wall. The two owners overlap too. Partition that corner
//! once at the foot and keep the two upper stops at their actual heights.

use super::{EndBand, MeasuredEnd, Purpose, arms, end_across, hole, opening_cuts, openings_of};
use crate::derived::axis_box;
use crate::geom::P2;
use crate::model::{Element, Id, Location, Model, TOL, Wall};

const EPS: f64 = 0.001;

fn unique<T>(mut matches: impl Iterator<Item = T>) -> Option<T> {
    let item = matches.next()?;
    matches.next().is_none().then_some(item)
}

fn direction(w: &Wall) -> P2 {
    (w.end - w.start).unit()
}

fn plain(w: &Wall) -> bool {
    w.join
        && w.takeoff_order.is_some()
        && w.location == Location::ExteriorFinish
        && w.reference_offset == 0.
        && w.arc == 0.
        && w.slant == 0.
        && w.panel_of.is_none()
        && w.attach_base.is_none()
        && w.attach_top.is_none()
        && w.profile.is_empty()
        && w.plan_profile.is_empty()
        && w.contacts.is_empty()
        && w.solid_cuts.is_empty()
}

/// The opposite end is square only when all other arms stay on
/// the flanks, outside the full thickness of the upright.
fn clear_start(m: &Model, id: Id, w: &Wall) -> bool {
    let axis = w.axis();
    let (near, through) = arms(m, id, false, None, &|_| true, true, None);
    !through
        && near.iter().filter(|a| !a.mine).all(|a| {
            let (p, q) = (axis.station(a.cw).1, axis.station(a.ccw).1);
            let side = direction(w).cross(a.way);
            (p.min(q) >= -EPS && side >= -1e-6) || (p.max(q) <= -m.thickness(w) + EPS && side <= 1e-6)
        })
}

pub(super) fn takeoff(m: &Model, id: Id) -> Option<Purpose> {
    let w = m.wall(id)?;
    if !plain(w) {
        return None;
    }
    let short = |o: &Wall| o.start.dist(o.end) + TOL < m.thickness(o);
    let lo = m.base_z(w);
    let nearby = |box_, hi| m.lookup().walls_near_at(&[(box_, lo, hi)], TOL);
    let cross_id = if short(w) {
        id
    } else {
        let axis = w.axis();
        unique(nearby(axis_box(w), m.top_z(w)).into_iter().filter(|&k| {
            m.wall(k).is_some_and(|o| {
                if o.level != w.level
                    || !short(o)
                    || !plain(o)
                    || (m.base_z(o) - lo).abs() > EPS
                    || o.start.dist(o.end) <= m.thickness(w) + TOL
                {
                    return false;
                }
                let (s, off) = axis.station(o.end);
                off.abs() <= EPS && s > TOL && s < axis.length() - TOL && direction(w).cross(direction(o)) > 1. - 1e-10
            })
        }))?
    };
    let cross = m.wall(cross_id)?;
    let height = m.top_z(cross);
    let p = cross.end;
    let far = end_across(m, cross, true).0;
    let mut runs = nearby([p.0, p.1, p.0, p.1], height).into_iter().filter_map(|k| {
        let o = m.wall(k)?;
        if o.level != cross.level
            || !plain(o)
            || short(o)
            || (m.base_z(o) - lo).abs() > EPS
            || direction(o).cross(direction(cross)) < 1. - 1e-10
            || !m.layers_join(0, cross_id, k)
        {
            return None;
        }
        let (s, off) = o.axis().station(p);
        (s > TOL && s < o.start.dist(o.end) - TOL && off.abs() <= EPS).then_some((k, o))
    });
    let (a, b) = (runs.next()?, runs.next()?);
    if runs.next().is_some() {
        return None;
    }
    let ((tall_id, tall), (inside_id, inside)) = if m.top_z(a.1) > m.top_z(b.1) { (a, b) } else { (b, a) };
    let hi = m.top_z(tall);
    let width = m.thickness(tall);
    let axis = tall.axis();
    let (begin, gap) = axis.station(inside.start);
    let depth = axis.length() - axis.station(p).0;
    if ![cross_id, tall_id, inside_id].contains(&id)
        || tall.type_name != inside.type_name
        || (m.top_z(inside) - height).abs() > EPS
        || hi <= height + TOL
        || inside.end.dist(far) > EPS
        || begin <= TOL
        || gap.abs() > EPS
        || width + TOL >= cross.start.dist(cross.end)
        || depth <= TOL
        || depth + TOL >= m.thickness(cross)
        || openings_of(m, cross_id, None).next().is_some()
        || openings_of(m, inside_id, None).next().is_some()
    {
        return None;
    }
    // Both upper runs face the same way, the near one starts later.
    let q = tall.end;
    let mut upper = nearby([q.0, q.1, q.0, q.1], hi).into_iter().filter_map(|k| {
        let o = m.wall(k)?;
        (o.join && m.layers_join(0, tall_id, k) && m.top_z(o) > height + EPS && o.start.dist(q).min(o.end.dist(q)) <= EPS && k != tall_id)
            .then_some(o)
    });
    let (a, b) = (upper.next()?, upper.next()?);
    if upper.next().is_some() {
        return None;
    }
    let (first, second) = if a.end.dist(q) <= EPS { (a, b) } else { (b, a) };
    if first.end.dist(q) > EPS
        || second.start.dist(q) > EPS
        || (m.base_z(first) - height).abs() > EPS
        || m.base_z(second) <= height + TOL
        || m.base_z(second) >= hi - TOL
        || [first, second].iter().any(|o| {
            !plain(o)
                || (m.top_z(o) - hi).abs() > EPS
                || direction(o).dot(direction(cross)) > -1. + 1e-10
                || m.thickness(o) <= width + TOL
                || m.thickness(o) >= depth - TOL
                || short(o)
        })
    {
        return None;
    }
    let [skin] = m.types.wall.get(&tall.type_name)?.layers.as_slice() else { return None };
    for o in [tall, cross, first, second] {
        let ty = m.types.wall.get(&o.type_name)?;
        if ty.curtain.is_some() || ty.wall_section.is_some() || !matches!(ty.layers.as_slice(), [layer] if layer.material==skin.material) {
            return None;
        }
    }
    // An opening inside the joint can expose the otherwise buried run.
    if !clear_start(m, tall_id, tall)
        || openings_of(m, tall_id, None).any(|e| {
            let (Element::Window(o) | Element::Door(o)) = e else { return true };
            hole(m, tall, e, o).is_none_or(|h| h.s1 >= begin - EPS)
        })
        || opening_cuts(m, tall_id, None).iter().flatten().flatten().any(|p| axis.station(P2(p[0], p[1])).0 >= begin - EPS)
    {
        return None;
    }
    let ends = if id == inside_id {
        [Some(MeasuredEnd::new(m, inside, inside.start.dist(inside.end))), None]
    } else if id == cross_id {
        [None, Some(MeasuredEnd::Lining { strip: EndBand::new(m, cross, width), depth, add: false })]
    } else {
        [
            Some(MeasuredEnd::new(m, tall, 0.)),
            Some(MeasuredEnd::Inset {
                primary: EndBand::new(m, second, m.thickness(second)),
                alternate: Some(EndBand::new(m, first, m.thickness(first))),
            }),
        ]
    };
    Some(Purpose::Takeoff { ends, envelopes: false })
}
