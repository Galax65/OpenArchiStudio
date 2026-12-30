//! An outer run with a deep return at either end against a parallel
//! wall. The outside edge reaches past both reference ends. Allocate
//! its two mitres together, leaving a triangle for each return.

use super::{MeasuredEnd, Purpose, end_across, openings_of, reference_segments_meet};
use crate::derived::axis_box;
use crate::geom::P2;
use crate::model::{Id, Location, Model, TOL, Wall};

const EPS: f64 = 0.001;

fn unique<T>(mut matches: impl Iterator<Item = T>) -> Option<T> {
    let item = matches.next()?;
    matches.next().is_none().then_some(item)
}

fn direction(w: &Wall) -> P2 {
    (w.end - w.start).unit()
}

pub(super) fn takeoff(m: &Model, id: Id) -> Option<Purpose> {
    let w = m.wall(id)?;
    let group = w.takeoff_order?[0];
    if w.location != Location::ExteriorFinish || w.reference_offset != 0. || !w.join || w.arc != 0. || w.slant != 0. || w.panel_of.is_some()
    {
        return None;
    }
    let short = |o: &Wall| o.start.dist(o.end) + TOL < m.thickness(o);
    let same = |o: &Wall| o.takeoff_order.is_some_and(|rank| rank[0] == group) && o.level == w.level && o.reference_offset == 0.;
    let (lo, hi) = (m.base_z(w), m.top_z(w));
    let near = |o: &Wall, margin| m.lookup().walls_near_at(&[(axis_box(o), lo, hi)], margin);
    // Each long wall meets the two short reference lines. Starting on
    // either return leads to the same back wall by its far inner corner.
    let seed = if short(w) {
        w
    } else {
        let mut turns = near(w, TOL).into_iter().filter_map(|k| m.wall(k)).filter(|o| same(o) && short(o) && reference_segments_meet(w, o));
        let turn = turns.next()?;
        turns.next()?;
        if turns.next().is_some() {
            return None;
        }
        turn
    };
    if seed.arc != 0. || seed.slant != 0. || seed.location != Location::ExteriorFinish || seed.reference_offset != 0. {
        return None;
    }
    let span = seed.start.dist(seed.end);
    let a = end_across(m, seed, false).0;
    let b = end_across(m, seed, true).0;
    let (back_id, back) = unique(near(seed, m.thickness(seed) + TOL).into_iter().filter_map(|k| {
        let o = m.wall(k)?;
        (same(o)
            && !short(o)
            && m.thickness(o) + TOL < span
            && (o.start.dist(b) <= EPS || o.end.dist(a) <= EPS)
            && direction(o).dot(direction(seed)).abs() <= 1e-6)
            .then_some((k, o))
    }))?;
    if !back.join || !m.layers_join(0, back_id, id) {
        return None;
    }
    let along = direction(back);
    let outside = along.perp();
    let local: Vec<_> = near(back, span + TOL)
        .into_iter()
        .filter_map(|k| {
            let o = m.wall(k)?;
            (o.join && o.level == w.level && m.layers_join(0, back_id, k) && super::stacked(m, back, o)).then_some((k, o))
        })
        .collect();
    let turn = |end: bool| {
        unique(local.iter().copied().filter(|(_, o)| {
            if !same(o) || !short(o) || (o.start.dist(o.end) - span).abs() > EPS {
                return false;
            }
            let point = if end { back.end - along * m.thickness(o) } else { back.start + along * m.thickness(o) };
            let (inside, outer) = if end { (o.start, o.end) } else { (o.end, o.start) };
            inside.dist(point) <= EPS && outer.dist(point + outside * span) <= EPS
        }))
    };
    let (left_id, left) = turn(false)?;
    let (right_id, right) = turn(true)?;
    let (front_id, front) = unique(
        local.iter().copied().filter(|(_, o)| same(o) && !short(o) && o.start.dist(left.start) <= EPS && o.end.dist(right.end) <= EPS),
    )?;
    if ![back_id, front_id, left_id, right_id].contains(&id)
        || front.takeoff_order?.max(back.takeoff_order?) >= left.takeoff_order?.min(right.takeoff_order?)
        || direction(front).dot(along) <= 0.
        || direction(front).cross(along).abs() > 1e-6
        || openings_of(m, left_id, None).next().is_some()
        || openings_of(m, right_id, None).next().is_some()
    {
        return None;
    }
    let width = m.thickness(front);
    // A reference line can stop just inside the nominal face. Intersect
    // the true diagonal with the back line rather than snapping either.
    if !(0.0..=0.05).contains(&(width - span)) {
        return None;
    }
    let cross = |end: bool| {
        let node = if end { back.end } else { back.start };
        let (_, wall) =
            unique(local.iter().copied().filter(|(k, o)| *k != back_id && (o.start.dist(node) <= EPS || o.end.dist(node) <= EPS)))?;
        let (corner, other) = if end { (wall.start, wall.end) } else { (wall.end, wall.start) };
        let depth = m.thickness(wall);
        let limit = m.thickness(if end { right } else { left });
        (corner.dist(node) <= EPS
            && (corner - other).dot(outside) > depth + TOL
            && direction(wall).dot(along).abs() <= 1e-6
            && depth > m.thickness(back) + TOL
            && depth + TOL < limit)
            .then_some(wall)
    };
    let (start, finish) = (cross(false)?, cross(true)?);
    let [skin] = m.types.wall.get(&front.type_name)?.layers.as_slice() else { return None };
    let [core] = m.types.wall.get(&back.type_name)?.layers.as_slice() else { return None };
    // The aligned outer run can have its own finish. Its two mitres
    // still require equal intersection priority with the returns.
    if skin.material != core.material
        && super::construction_priority(m, m.elements.get(front_id)?)? != super::construction_priority(m, m.elements.get(back_id)?)?
    {
        return None;
    }
    for (o, expected) in [(front, skin), (left, core), (right, core), (back, core), (start, core), (finish, core)] {
        let ty = m.types.wall.get(&o.type_name)?;
        if o.arc != 0.
            || o.slant != 0.
            || o.panel_of.is_some()
            || o.location != Location::ExteriorFinish
            || o.reference_offset != 0.
            || !o.profile.is_empty()
            || !o.plan_profile.is_empty()
            || o.takeoff_order.is_none()
            || o.attach_base.is_some()
            || o.attach_top.is_some()
            || !o.contacts.is_empty()
            || !o.solid_cuts.is_empty()
            || (m.base_z(o) - lo).abs() > EPS
            || (m.top_z(o) - hi).abs() > EPS
            || ty.wall_section.is_some()
            || ty.curtain.is_some()
            || !matches!(ty.layers.as_slice(), [layer] if layer.material == expected.material)
        {
            return None;
        }
    }
    let from = back.start + outside * span;
    let to = back.end + outside * span;
    if id == back_id {
        let ends = [start, finish].map(|o| Some(MeasuredEnd::new(m, o, m.thickness(o))));
        return Some(Purpose::Takeoff { ends, envelopes: false });
    }
    let ring = if id == front_id {
        [from, front.start - outside * width, front.end - outside * width, to]
    } else if id == left_id {
        let tip = back.start + along * (m.thickness(left) * span / width);
        [from, back.start, tip, tip]
    } else {
        let tip = back.end - along * (m.thickness(right) * span / width);
        [to, tip, back.end, back.end]
    };
    Some(Purpose::Splay(ring))
}
