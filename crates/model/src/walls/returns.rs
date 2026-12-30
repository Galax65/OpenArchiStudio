//! End allocation for single-material walls set out on their outside face.
//! A drawn mitre is not necessarily a division of material: a backing can
//! touch a cap on one side and another wall start on the opposite side.
use super::{Arm, Location, MeasuredEnd, Model, P2, Wall, along_arm, arms, reference_segments_meet};

const EPS: f64 = 0.001;
const SQUARE: f64 = 1e-8;

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= EPS
}

fn tip(w: &Wall, arm: &Arm) -> P2 {
    if arm.at_end { w.end } else { w.start }
}

// At a through run both directions describe one body. Use the complete
// cross-section of the incoming wall to reject a partial bearing.
fn across(me: &Arm, run: &Arm, wall: &Wall) -> bool {
    let line = wall.axis();
    me.way.dot(run.way).abs() <= SQUARE
        && [me.ccw, me.cw].iter().all(|p| {
            let s = line.station(*p).0;
            s > EPS && s < line.length() - EPS
        })
}

fn same_height(m: &Model, a: &Wall, b: &Wall) -> bool {
    same(m.base_z(a), m.base_z(b)) && same(m.top_z(a), m.top_z(b))
}

// Opposite tees inside the same through walls can leave the entire
// start cap beyond the end, and the end cap behind the start. Taking
// the unsigned area of that reversed ring would add material.
fn enclosed(m: &Model, me: &Arm, at: &[Arm]) -> Option<MeasuredEnd> {
    let w = m.wall(me.id)?;
    let len = w.start.dist(w.end);
    for a in at.iter().filter(|a| !a.mine) {
        let run = m.wall(a.id)?;
        let (near, far) = along_arm(me, a);
        if !a.through
            || !across(me, a, run)
            || near > EPS
            || far < len - EPS
            || m.base_z(run) > m.base_z(w) + EPS
            || m.top_z(run) < m.top_z(w) - EPS
        {
            return None;
        }
    }
    let inside = |end: bool| {
        let p = if end { w.end } else { w.start };
        let way = (if end { w.start - w.end } else { w.end - w.start }).unit();
        let cap = super::cap(m, me.id, end);
        !cap.is_empty() && cap.iter().all(|q| (*q - p).dot(way) >= len - EPS)
    };
    if !inside(false) || !inside(true) || super::has_inserts(m, m.guid(me.id)) {
        return None;
    }
    let (others, through) = arms(m, me.id, !me.at_end, None, &|_| true, true, None);
    (through && others.len() == at.len() && others.iter().all(|b| b.mine || b.through && at.iter().any(|a| a.id == b.id)))
        .then(|| MeasuredEnd::new(m, w, len))
}

fn through(m: &Model, me: &Arm, run: &Arm, other: Option<&Arm>) -> Option<MeasuredEnd> {
    let w = m.wall(me.id)?;
    let support = m.wall(run.id)?;
    let rank = w.takeoff_order?;
    if !across(me, run, support) || support.takeoff_order?[0] != rank[0] {
        return None;
    }
    let (near, far) = along_arm(me, run);
    if let Some(other) = other {
        // The support and backing meet exactly on the reference line.
        // Mixing one face from each would insert half a backing thickness.
        let lining = m.wall(other.id)?;
        if !other.through
            || !across(me, other, lining)
            || lining.takeoff_order?[0] == rank[0]
            || me.thick <= run.thick + EPS
            || run.thick <= other.thick + EPS
            || !same(far, 0.)
            || !same(along_arm(me, other).0, 0.)
            || !same(m.top_z(w), m.top_z(support))
            || !same(m.base_z(w), m.base_z(lining))
            || m.top_z(lining) <= m.base_z(support) + EPS
        {
            return None;
        }
        return Some(MeasuredEnd::new(m, w, 0.));
    }
    if near >= -EPS
        || far <= EPS
        || rank >= support.takeoff_order?
        || !same(m.top_z(w), m.top_z(support))
        || m.base_z(w) >= m.base_z(support) - EPS
    {
        return None;
    }
    // A wider, earlier stem that stops short of the through axis keeps
    // its complete length. When a thinner one crosses it, the wider run
    // removes the overlap only within their common height.
    let crosses = reference_segments_meet(w, support);
    if me.thick > run.thick + EPS && !crosses {
        Some(MeasuredEnd::new(m, w, 0.))
    } else if me.thick + EPS < run.thick && crosses {
        Some(MeasuredEnd::new(m, support, far))
    } else {
        None
    }
}

fn tangent(m: &Model, me: &Arm, run: &Arm, bend: &Arm) -> Option<MeasuredEnd> {
    let w = m.wall(me.id)?;
    let through = m.wall(run.id)?;
    let turn = m.wall(bend.id)?;
    let group = w.takeoff_order?[0];
    // Both solids lie outside the measured rectangle. The return is on
    // the opposite side and the through backing ends at the near face.
    if across(me, run, through)
        && bend.way.dot(me.way).abs() <= SQUARE
        && turn.takeoff_order?[0] == group
        && through.takeoff_order?[0] != group
        && tip(w, me).dist(tip(turn, bend)) <= EPS
        && me.thick > bend.thick + EPS
        && bend.thick > run.thick + EPS
        && same(along_arm(me, run).1, 0.)
        && same(along_arm(bend, me).1, 0.)
        && same(along_arm(me, bend).0, 0.)
        && same_height(m, w, through)
    {
        return Some(MeasuredEnd::new(m, w, 0.));
    }
    None
}

fn flush(m: &Model, me: &Arm, run: &Arm, stem: &Arm) -> Option<MeasuredEnd> {
    let w = m.wall(me.id)?;
    let other = m.wall(run.id)?;
    let branch = m.wall(stem.id)?;
    let rank = w.takeoff_order?;
    // Two aligned outside faces meet a transverse wall of the same
    // thickness as the covered arm. The earlier stem owns this square.
    if me.way.dot(stem.way).abs() <= SQUARE
        && me.way.dot(run.way) < 0.
        && me.way.cross(run.way).abs() <= SQUARE
        && tip(w, me).dist(tip(other, run)) <= EPS
        && tip(w, me).dist(tip(branch, stem)) <= EPS
        && same(me.thick, stem.thick)
        && me.thick > run.thick + EPS
        && rank[0] == other.takeoff_order?[0]
        && branch.takeoff_order?[0] < rank[0]
        && same(along_arm(me, stem).0, 0.)
        && same(along_arm(stem, me).0, 0.)
        && same_height(m, w, other)
        && same_height(m, w, branch)
    {
        return Some(MeasuredEnd::new(m, branch, stem.thick));
    }
    None
}

// An equal transverse wall can own the full square on the earlier
// end and yield it at the other. The drawing's two half-mitres can
// give the same total length but put an opening on the wrong side.
fn branch(m: &Model, me: &Arm, a: &Arm, b: &Arm) -> Option<MeasuredEnd> {
    let (broad, small) = if a.thick > b.thick { (a, b) } else { (b, a) };
    let w = m.wall(me.id)?;
    let wide = m.wall(broad.id)?;
    let thin = m.wall(small.id)?;
    let rank = w.takeoff_order?;
    let first = wide.takeoff_order?;
    let other = thin.takeoff_order?;
    if me.way.dot(a.way).abs() > SQUARE
        || me.way.dot(b.way).abs() > SQUARE
        || !same(me.thick, broad.thick)
        || small.thick >= me.thick - EPS
        || !same_height(m, w, wide)
        || !same(along_arm(me, broad).0, 0.)
        || !same(along_arm(me, small).0, 0.)
        || !same(along_arm(broad, me).0, 0.)
        || tip(w, me).dist(tip(wide, broad)) > EPS
        || tip(w, me).dist(tip(thin, small)) > EPS
    {
        return None;
    }
    if broad.way.dot(small.way) < 0. && first[0] == other[0] && rank[0] < first[0] && same_height(m, w, thin) {
        // Counterpart of flush(): only the broad run overlaps this stem.
        return Some(MeasuredEnd::new(m, w, 0.));
    }
    if broad.way.dot(small.way) > 0.
        && first[0] == rank[0]
        && first < rank
        && other[0] != rank[0]
        && same(m.base_z(w), m.base_z(thin))
        && m.top_z(thin) >= m.top_z(w) - EPS
    {
        // Two layers continue in the same direction. The wider, earlier
        // run already includes the thinner one over the full common band.
        return Some(MeasuredEnd::new(m, wide, broad.thick));
    }
    None
}

fn neighbours(at: &[Arm]) -> Option<(&Arm, &Arm)> {
    let mut peers = at.iter().filter(|a| !a.mine);
    let a = peers.next()?;
    let b = peers.find(|b| b.id != a.id)?;
    peers.all(|c| c.id == a.id || c.id == b.id).then_some((a, b))
}

// One broad wall ends on a thinner continuation and the two inner
// faces align. The return crosses the seam and enters the broad wall.
// Verify all four members before changing any end, including the band
// above the broad wall where a diagonal would lose half a corner.
fn stepped(m: &Model, local: &[Arm], me: &Arm, stem: &Arm, valid: impl Fn(&Arm) -> bool) -> Option<MeasuredEnd> {
    // At each of the three nodes the same participant can be seen as a
    // different kind of arm. Reuse the current node, ask only for the others.
    let here = |a: &Arm| me.id == a.id && me.at_end == a.at_end;
    let other = |a: &Arm| (!here(a)).then(|| arms(m, a.id, a.at_end, None, &|_| true, true, None).0);
    let ends = other(stem);
    let at = ends.as_deref().unwrap_or(local);
    if at.len() != 3 || (ends.is_some() && !at.iter().all(&valid)) {
        return None;
    }
    // Two distinct neighbours in three arms exclude a through run,
    // which would supply both directions of the same wall.
    let (a, b) = neighbours(at)?;
    let (run, back) = if a.thick > b.thick { (a, b) } else { (b, a) };
    let w = m.wall(run.id)?;
    let s = m.wall(stem.id)?;
    let r = m.wall(back.id)?;
    let group = w.takeoff_order?[0];
    if s.takeoff_order?[0] != group
        || r.takeoff_order?[0] != group
        || !(run.thick > back.thick + EPS && back.thick > stem.thick + EPS)
        || run.way.dot(stem.way).abs() > SQUARE
        || run.way.dot(back.way) >= 0.
        || run.way.cross(back.way).abs() > SQUARE
        || !same(m.base_z(w), m.base_z(s))
        || !same(m.top_z(s), m.top_z(r))
        || m.top_z(w) >= m.top_z(s) - EPS
        || m.base_z(r) < m.base_z(s) - EPS
    {
        return None;
    }
    let seam = tip(w, run);
    let (near, overlap) = along_arm(stem, run);
    let (base, inner) = along_arm(stem, back);
    if !same(near, base)
        || near >= -EPS
        || inner <= EPS
        || overlap <= inner + EPS
        || !same(along_arm(run, stem).0, 0.)
        || tip(r, back).dist(seam + run.way * stem.thick - stem.way * run.thick) > EPS
        || tip(s, stem).dist(seam + run.way * stem.thick - stem.way * overlap) > EPS
    {
        return None;
    }
    let front = other(run);
    let front = front.as_deref().unwrap_or(local);
    let (x, y) = neighbours(front)?;
    let (side, lining) = if x.id == stem.id { (x, y) } else { (y, x) };
    let strip = m.wall(lining.id)?;
    if front.len() != 3
        || side.id != stem.id
        || !valid(lining)
        || strip.takeoff_order?[0] == group
        || lining.way.dot(run.way) >= 0.
        || lining.way.cross(run.way).abs() > SQUARE
        || tip(strip, lining).dist(seam) > EPS
        || !same(lining.thick + back.thick, run.thick)
        || !same(m.base_z(strip), m.base_z(w))
        || m.top_z(strip) > m.top_z(w) + EPS
        || m.top_z(strip) <= m.base_z(r) + EPS
    {
        return None;
    }
    let rear = other(back);
    let rear = rear.as_deref().unwrap_or(local);
    if rear.len() != 4
        || rear.iter().filter(|a| a.through && a.id == run.id).count() != 2
        || !rear.iter().any(|a| a.id == stem.id && !a.through)
    {
        return None;
    }
    if here(stem) {
        Some(MeasuredEnd::new(m, w, overlap))
    } else if here(run) || here(back) {
        Some(MeasuredEnd::new(m, w, 0.))
    } else {
        None
    }
}

// A short, deeper return can end with its *inside* face on the end
// of the run's outside face. It lies wholly behind the seam. The stem
// leaves on this run's side, so its overlap belongs to the wider run.
fn reversed_back(m: &Model, me: &Arm, at: &[Arm]) -> Option<MeasuredEnd> {
    let (a, b) = neighbours(at)?;
    let (back, stem) = if me.way.dot(a.way) < me.way.dot(b.way) { (a, b) } else { (b, a) };
    let w = m.wall(me.id)?;
    let cap = m.wall(back.id)?;
    let branch = m.wall(stem.id)?;
    if at.len() != 3
        || back.at_end != me.at_end
        || me.way.cross(back.way).abs() > SQUARE
        || me.way.dot(back.way) >= 0.
        || me.way.dot(stem.way).abs() > SQUARE
        || me.thick <= stem.thick + EPS
        || back.thick <= me.thick + EPS
        || cap.start.dist(cap.end) >= back.thick - EPS
        || w.start.dist(w.end) <= me.thick + EPS
        || w.level != cap.level
        || w.level != branch.level
        || !same_height(m, w, cap)
        || !same_height(m, w, branch)
        || branch.takeoff_order?[0] != cap.takeoff_order?[0]
        || w.takeoff_order?[0] >= branch.takeoff_order?[0]
        || at.iter().any(|a| a.through || m.wall(a.id).is_none_or(|o| !o.contacts.is_empty()))
    {
        return None;
    }
    let seam = tip(w, me);
    let inside = if back.at_end { back.ccw } else { back.cw };
    if seam.dist(inside) > EPS
        || seam.dist(tip(branch, stem)) > EPS
        || !same(along_arm(me, stem).0, 0.)
        || !same(along_arm(stem, me).0, 0.)
        || super::geom::dist_to_segment(tip(cap, back), branch.start, branch.end) > EPS
    {
        return None;
    }
    Some(MeasuredEnd::new(m, w, 0.))
}

// Two thinner walls may continue one thick run beyond its end.
// Check both outside faces, their shared seam and the total depth.
// A backing that reaches past the inside corner can claim it instead.
fn split_back(m: &Model, me: &Arm, at: &[Arm]) -> Option<MeasuredEnd> {
    if at.len() != 4 || at.iter().any(|a| a.through || m.wall(a.id).is_none_or(|o| !o.contacts.is_empty())) {
        return None;
    }
    let w = m.wall(me.id)?;
    let seam = tip(w, me);
    let inward = (me.centre - seam).unit();
    let mut across = None;
    let mut parts = Vec::new();
    for a in at.iter().filter(|a| !a.mine) {
        let o = m.wall(a.id)?;
        if o.level != w.level {
            return None;
        }
        let origin = tip(o, a);
        let direction = me.way.dot(a.way);
        if direction.abs() <= SQUARE {
            if across.replace(a).is_some()
                || origin.dist(seam) > EPS
                || a.thick >= me.thick - EPS
                || !same(along_arm(me, a).0, 0.)
                || !same(along_arm(a, me).0, 0.)
                || m.base_z(o) > m.base_z(w) + EPS
                || m.top_z(o) < m.top_z(w) - EPS
            {
                return None;
            }
        } else if direction < 0.
            && me.way.cross(a.way).abs() <= SQUARE
            && a.at_end != me.at_end
            && same_height(m, w, o)
            && same((origin - seam).dot(me.way), 0.)
        {
            parts.push(((origin - seam).dot(inward), a.thick));
        } else {
            return None;
        }
    }
    let stem = across?;
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let &[(start, face), (next, back)] = parts.as_slice() else { return None };
    // Use the same 0.01 mm alignment tolerance as ends_meet at a tee.
    const LINE: f64 = 0.01;
    if start.abs() > LINE
        || (next - start - face).abs() > LINE
        || next + back >= me.thick - LINE
        || face >= stem.thick - EPS
        || back <= stem.thick + EPS
    {
        return None;
    }
    Some(MeasuredEnd::new(m, w, 0.))
}

pub(super) fn ordered(m: &Model, w: &Wall, at: &[Arm], plain: impl Fn(&Wall) -> bool) -> Option<MeasuredEnd> {
    let [skin] = m.type_layers("wall", &w.type_name) else { return None };
    let plain_arm = |a: &Arm| {
        m.wall(a.id).is_some_and(|o| {
            !a.butts
                && o.join
                && plain(o)
                && o.location == Location::ExteriorFinish
                && o.takeoff_order.is_some()
                && o.solid_cuts.is_empty()
                && o.contacts.iter().all(|&g| m.elements.get(g).is_some_and(|e| e.column().is_some()))
                && matches!(m.type_layers("wall",&o.type_name),[layer] if layer.material==skin.material)
        })
    };
    let me = at.iter().find(|a| a.mine)?;
    if !at.iter().all(&plain_arm) {
        return None;
    }
    let long = |a: &Arm| m.wall(a.id).is_some_and(|o| o.start.dist(o.end) > a.thick + EPS);
    if !at.iter().all(&long) {
        return reversed_back(m, me, at);
    }
    let valid = |a: &Arm| plain_arm(a) && long(a);
    if let Some(cap) = enclosed(m, me, at) {
        return Some(cap);
    }
    let Some((a, b)) = neighbours(at) else {
        if at.len() == 4 {
            return split_back(m, me, at);
        }
        let run = at.iter().find(|a| !a.mine)?;
        return if at.len() == 3 && run.through { through(m, me, run, None) } else { None };
    };
    let (a, b) = if b.through && !a.through { (b, a) } else { (a, b) };
    if b.through {
        return through(m, me, a, Some(b)).or_else(|| through(m, me, b, Some(a)));
    }
    if a.through
        && let Some(cap) = tangent(m, me, a, b)
    {
        return Some(cap);
    }
    if !a.through
        && let Some(cap) = flush(m, me, a, b).or_else(|| flush(m, me, b, a)).or_else(|| branch(m, me, a, b))
    {
        return Some(cap);
    }
    let normal = |s: &Arm| s.way.dot(me.way).abs() <= SQUARE;
    let parallel = |s: &Arm| s.way.cross(me.way).abs() <= SQUARE;
    let stem = match (normal(a), normal(b)) {
        (true, true) if !a.through => me,
        (false, true) if parallel(a) && b.thick < me.thick => b,
        (true, false) if !a.through && parallel(b) && a.thick < me.thick => a,
        _ => return None,
    };
    stepped(m, at, me, stem, valid)
}
