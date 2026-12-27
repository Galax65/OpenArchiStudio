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

pub(super) fn ordered(m: &Model, w: &Wall, at: &[Arm], plain: impl Fn(&Wall) -> bool) -> Option<MeasuredEnd> {
    let [skin] = m.type_layers("wall", &w.type_name) else { return None };
    let valid = |a: &Arm| {
        m.wall(a.id).is_some_and(|o| {
            !a.butts
                && o.join
                && plain(o)
                && o.location == Location::ExteriorFinish
                && o.takeoff_order.is_some()
                && o.start.dist(o.end) > a.thick + EPS
                && o.solid_cuts.is_empty()
                && o.contacts.iter().all(|&g| m.elements.get(g).is_some_and(|e| e.column().is_some()))
                && matches!(m.type_layers("wall",&o.type_name),[layer] if layer.material==skin.material)
        })
    };
    let me = at.iter().find(|a| a.mine)?;
    if !at.iter().all(&valid) {
        return None;
    }
    let Some((a, b)) = neighbours(at) else {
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
