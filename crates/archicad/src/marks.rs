//! User-visible instance marks are independent of the database GUID.
//! An assembly identifier can be shared by hundreds of different parts.
use super::{Project, Result, native_guid};
use openarchistudio_core::ids::Guid;
use openarchistudio_core::model::{Element, Function, Location, MAX_TEXT, Model, ProjectParameter, Wall};
use openarchistudio_core::solid_operations::Kind;
use std::collections::BTreeSet;

mod solid;

pub(super) const ELEMENT_ID: &str = "Element ID";

pub(super) fn element_id(v: super::Data<'_>, pos: usize) -> Option<String> {
    v.text(pos).ok().filter(|s| s.chars().count() <= MAX_TEXT && !s.chars().any(char::is_control))
}

// A pair-only junction resolves which of two identical runs owns
// their common body. A third arm at either end cannot decide this:
// its place in a multi-way junction describes the turn instead.
fn link_equal_runs(m: &mut Model, pair: &BTreeSet<(Guid, Guid)>, nodes: usize, owner: Guid, target: Guid) -> bool {
    if nodes < 2 || !pair.contains(&(owner, target)) || pair.contains(&(target, owner)) {
        return false;
    }
    let (Some(a), Some(b)) = (m.wall(owner), m.wall(target)) else { return false };
    if a.type_name != b.type_name
        || a.level != b.level
        || a.location != b.location
        || a.reference_offset != b.reference_offset
        || a.start != b.start
        || a.end != b.end
        || m.own_base(a) != m.own_base(b)
        || m.own_top(a) != m.own_top(b)
        || !m.can_cut_wall(owner)
        || !m.can_cut_wall(target)
        || [a, b].iter().any(|w| {
            !w.join
                || w.trim_top
                || w.panel_of.is_some()
                || !w.plan_profile.is_empty()
                || !w.contacts.is_empty()
                || !w.solid_cuts.is_empty()
        })
    {
        return false;
    }
    // Keep both GUIDs and the relationship. Moving either wall,
    // changing the joining layers or disabling Join can expose it.
    let Some(Element::Wall(current)) = m.elements.get_mut(target) else { return false };
    current.contacts.push(owner);
    true
}

/// A cap can overlap a taller profiled wall along its entire declared
/// finish. Use the actual edge (not a bounding box or a reference line)
/// with the body to its left. A chain of finishes needs a separate rule.
fn covered_front(owner: &Wall, cap: &Wall) -> bool {
    let front = |w: &Wall| {
        let edges = w.exterior_edges.as_ref()?;
        if edges.len() != 1 {
            return None;
        }
        let i = edges.first()?.checked_sub(1)?;
        let (a, b) = openarchistudio_core::geom::ring_edges(&w.plan_profile).nth(i)?;
        let d = w.end - w.start;
        let at = |q: openarchistudio_core::geom::P2| w.start + d * q.0 + d.unit().perp() * q.1;
        Some(if openarchistudio_core::geom::area(&w.plan_profile) < 0. { (at(b), at(a)) } else { (at(a), at(b)) })
    };
    let (Some((a, b)), Some((p, q))) = (front(owner), front(cap)) else { return false };
    let u = (b - a).unit();
    const EPS: f64 = 0.001;
    u.dot(q - p) > EPS && u.cross(p - a).abs() <= EPS && u.cross(q - a).abs() <= EPS && u.dot(p - a) >= -EPS && u.dot(q - b) <= EPS
}

/// Only an unambiguous two-wall junction assigns the overlap. The wall
/// rising from below keeps its body up to their common top. An explicit
/// operation or another wall cutting that body takes precedence. Hosted
/// inserts remain live through the normal shaped cutter path.
fn link_profile_caps(m: &mut Model, pairs: &BTreeSet<(Guid, Guid)>, explicit: &BTreeSet<Guid>) {
    let mut caps = std::collections::BTreeMap::new();
    for &(owner, target) in pairs {
        let (Some(a), Some(b)) = (m.wall(owner), m.wall(target)) else { continue };
        if a.plan_profile.is_empty()
            || b.plan_profile.is_empty()
            || !a.contacts.is_empty()
            || b.contacts.iter().any(|&g| m.wall(g).is_some())
            || !a.solid_cuts.is_empty()
            || !b.solid_cuts.is_empty()
            || explicit.contains(&owner)
            || explicit.contains(&target)
            || pairs.contains(&(target, owner))
            || !m.can_cut_wall(owner)
            || !m.can_cut_wall(target)
            || m.own_base(a) >= m.own_base(b) - 0.001
            || (m.own_top(a) - m.own_top(b)).abs() > 0.001
            || !covered_front(a, b)
        {
            continue;
        }
        caps.entry(target).and_modify(|g| *g = None).or_insert(Some(owner));
    }
    for (&target, &owner) in &caps {
        if let Some(owner) = owner
            && !caps.contains_key(&owner)
            && let Some(Element::Wall(w)) = m.elements.get_mut(target)
        {
            w.contacts.push(owner);
        }
    }
}

pub(super) struct WallJunctions {
    pairs: BTreeSet<(Guid, Guid)>,
    crossings: BTreeSet<(u128, [Guid; 2])>,
    triples: Vec<(u128, [Guid; 3])>,
}

/// Only the upper return is a full cutter. The parallel wall shares
/// its seat over that return's height, not down to its own base.
fn link_profile_heads(m: &mut Model, pairs: &BTreeSet<(u128, [Guid; 2])>, triples: &[(u128, [Guid; 3])], explicit: &BTreeSet<Guid>) {
    let mut caps = std::collections::BTreeMap::new();
    for &(node, [run, panel, head]) in triples {
        if ![run, panel, head].iter().any(|g| explicit.contains(g))
            && pairs.contains(&(node, [run, panel]))
            && pairs.contains(&(node, [panel, head]))
            && !pairs.contains(&(node, [panel, run]))
            && !pairs.contains(&(node, [head, panel]))
            && openarchistudio_core::walls::covers_profile_head(m, run, panel, head)
        {
            caps.entry(panel).and_modify(|g| *g = None).or_insert(Some(head));
        }
    }
    for (&target, &candidate) in &caps {
        if let Some(head) = candidate
            && !caps.contains_key(&head)
            && let Some(Element::Wall(w)) = m.elements.get_mut(target)
        {
            w.contacts.push(head);
        }
    }
}

/// A point on a straight reference segment, and its clearance to the nearer end.
/// A T has only one through run. At an X the order in the junction decides.
fn crossing_clearance(a: &Wall, b: &Wall) -> Option<(f64, f64)> {
    let (u, v) = ((a.end - a.start).unit(), (b.end - b.start).unit());
    if u.dot(v).abs() > 1e-8 {
        return None;
    }
    let margin = |w: &Wall, offset: f64| offset.min(w.start.dist(w.end) - offset);
    let x = margin(a, (b.start - a.start).dot(u));
    let y = margin(b, (a.start - b.start).dot(v));
    (x >= -0.001 && y >= -0.001).then_some((x, y))
}

/// Keep the cut between the actual elements. A cut mask uses the original
/// construction envelope even when another participant also cuts its owner.
fn link_crossings(m: &mut Model, pairs: &BTreeSet<(u128, [Guid; 2])>, triples: &[(u128, [Guid; 3])]) {
    let plain = |g: Guid| {
        let w = m.wall(g)?;
        (w.location == Location::Centre
            && w.reference_offset == 0.
            && w.takeoff_order.is_some()
            && w.join
            && !w.trim_top
            && w.plan_profile.is_empty()
            && w.panel_of.is_none()
            && w.contacts.is_empty()
            && w.solid_cuts.is_empty()
            && m.can_cut_wall(g)
            && m.type_layers("wall", &w.type_name).len() == 1
            && openarchistudio_core::walls::openings_of(m, m.elements.id(g)?, None).next().is_none())
        .then_some(w)
    };
    let same_base = |a: &Wall, b: &Wall| {
        a.level == b.level
            && (m.own_base(a) - m.own_base(b)).abs() < 0.001
            && matches!((a.takeoff_order, b.takeoff_order), (Some([g, i]), Some([h, j])) if g == h && i != j)
    };
    let mut links = BTreeSet::new();
    let direct = pairs.iter().map(|(_, pair)| (*pair, None));
    let layered = triples.iter().map(|(_, [a, b, c])| ([*a, *b], Some(*c)));
    for ([first, second], third) in direct.chain(layered) {
        let (Some(a), Some(b)) = (plain(first), plain(second)) else { continue };
        if a.type_name != b.type_name || !same_base(a, b) || (m.own_top(a) - m.own_top(b)).abs() >= 0.001 {
            continue;
        }
        let Some((x, y)) = crossing_clearance(a, b) else { continue };
        // A three-way vertex need not be a crossing. Accept a third
        // participant here only when it follows one of the two axes.
        if let Some(id) = third {
            let Some(other) = plain(id) else { continue };
            if !same_base(a, other)
                || !same_base(b, other)
                || ![(a, b), (b, a)].into_iter().any(|(run, cross)| {
                    let axis = (run.end - run.start).unit();
                    [other.start, other.end].iter().all(|p| axis.cross(*p - run.start).abs() <= 0.001)
                        && crossing_clearance(other, cross).is_some()
                })
            {
                continue;
            }
        }
        let half = m.thickness(a) / 2. - 0.001;
        if x >= half {
            links.insert((first, second));
        } else if y >= half {
            links.insert((second, first));
        }
    }
    for &(node, [strip, through, run]) in triples {
        // The separate pair at the same node identifies the junction that
        // remains above the short strip. A parallel pair alone is insufficient.
        if !pairs.contains(&(node, [through, run])) || !links.contains(&(through, run)) || links.contains(&(run, through)) {
            continue;
        }
        let (Some(low), Some(cross), Some(high)) = (plain(strip), plain(through), plain(run)) else { continue };
        let axis = (high.end - high.start).unit();
        if !same_base(low, high)
            || m.own_top(low) >= m.own_top(high) - 0.001
            || m.thickness(low) >= m.thickness(high) - 0.001
            || m.type_layers("wall", &low.type_name)[0].material != m.type_layers("wall", &high.type_name)[0].material
            || [low.start, low.end].iter().any(|p| axis.cross(*p - high.start).abs() > 0.001)
            || crossing_clearance(low, cross).is_none()
        {
            continue;
        }
        links.insert((strip, through));
        links.insert((strip, run));
    }
    // Install every operator of a wall together, in dependency order.
    // Contradictory directions and chains beyond the wall cut depth stay out.
    for _ in 1..32 {
        if links.is_empty() {
            break;
        }
        let targets = links.iter().map(|&(_, to)| to).collect::<BTreeSet<_>>();
        let pending = links.iter().filter_map(|&(from, to)| targets.contains(&from).then_some(to)).collect::<BTreeSet<_>>();
        if pending == targets {
            break;
        }
        links.retain(|&(from, to)| {
            if pending.contains(&to) {
                return true;
            }
            if let Some(Element::Wall(w)) = m.elements.get_mut(to) {
                w.contacts.push(from);
            }
            false
        });
    }
}

/// Whether the load-bearing skin of roof `over` cuts every skin of the wall:
/// the higher priority of two building materials wins where they meet.
fn outranks(m: &Model, wall: &Wall, over: Guid) -> bool {
    let Some(Element::Roof(roof)) = m.elements.get(over) else { return false };
    let priority = |name: &str| m.materials.get(name)?.building.as_ref().map(|b| b.priority);
    let (Some(roof), Some(wall)) = (m.types.roof.get(&roof.type_name), m.types.wall.get(&wall.type_name)) else { return false };
    let core = roof.layers.iter().filter(|l| l.function == Function::Structure).filter_map(|l| priority(&l.material)).max();
    let skins: Option<Vec<_>> = wall.layers.iter().map(|l| priority(&l.material)).collect();
    core.zip(skins).is_some_and(|(core, skins)| !skins.is_empty() && skins.iter().all(|&skin| skin < core))
}

/// Whether the wall's own top reaches the underside of what trims it all
/// along, so that ending there only takes material away.
fn reaches(m: &Model, wall: &Wall, over: Guid) -> bool {
    const STEPS: u32 = 64;
    let Some(key) = m.elements.id(over) else { return false };
    let top = m.own_top(wall);
    let way = wall.end - wall.start;
    let (left, right) = openarchistudio_core::walls::faces(m, wall);
    wall.arc == 0.
        && (0..=STEPS).all(|i| {
            let on = wall.start + way * (f64::from(i) / f64::from(STEPS));
            let side = way.unit().perp();
            [on + side * left, on + side * right]
                .into_iter()
                .all(|q| openarchistudio_core::walls::underside(m, key, q).is_none_or(|z| z <= top + 0.001))
        })
}

impl Project<'_> {
    pub(super) fn element_marks(&mut self) -> Result<()> {
        let db = self.db;
        let m = self.session.model_mut();
        let mut categories = std::collections::BTreeSet::new();
        // AC27 instance headers. The fixed prefix ends in a counted UTF-16
        // string, including on an unnamed item or one with a numeric mark.
        for (role, pos) in [
            ("wall", 122),
            ("floor", 110),
            ("stair", 110),
            ("railing", 106),
            ("roof", 122),
            ("multi-roof", 122),
            ("column", 658),
            ("beam", 662),
            ("object", 212),
            ("morph", 106),
            ("curtain-wall", 106),
            ("shell", 118),
            ("opening", 110),
            ("window", 207),
            ("skylight", 203),
            ("door", 207),
        ] {
            for &id in db.ids(role) {
                self.progress.check()?;
                let Some(e) = m.elements.get_mut(native_guid(id)) else { continue };
                let Some(mark) = element_id(db.get(id), pos) else {
                    self.report.partial(id, "unreadable element ID");
                    continue;
                };
                if let Element::Door(o) | Element::Window(o) = e {
                    o.mark = mark;
                    continue;
                }
                let category = e.category().to_owned();
                if let Some(params) = e.params_mut() {
                    categories.insert(category);
                    if !mark.is_empty() {
                        params.insert(ELEMENT_ID.to_owned(), mark.into());
                    }
                } else {
                    self.report.partial(id, "element ID without instance parameters");
                }
            }
        }
        // Drawing planes are available only after reading saved views.
        // Make the field available to their schemes before placing the fills.
        if !db.ids("hatch").is_empty() {
            categories.insert("region".to_owned());
        }
        if !categories.is_empty() {
            m.parameters.insert(ELEMENT_ID.into(), ProjectParameter { categories: categories.into_iter().collect(), ..Default::default() });
        }
        Ok(())
    }

    /// Vertical intersections. A pair of shared end nodes also occurs
    /// on stacked walls with coincident axes underneath a trimming body.
    /// Record the lower envelope only when both junctions agree.
    pub(super) fn wall_joins(&mut self) -> Result<WallJunctions> {
        let db = self.db;
        let m = self.session.model_mut();
        // The beam junction references the two segments, not the
        // parent elements. For a transverse tie the second is continuous.
        for &id in db.ids("beam-junction") {
            self.progress.check()?;
            let segments = db.many(db.get(id), "beamseg");
            if let [a, b] = segments.as_slice()
                && let (Ok(x), Ok(y)) = (db.link(db.get(*a), "beam"), db.link(db.get(*b), "beam"))
                && let (target, through) = (native_guid(x), native_guid(y))
                && target != through
                && matches!(m.elements.get(through), Some(Element::Beam(s)) if !s.contacts.contains(&target))
                && let Some(Element::Beam(r)) = m.elements.get_mut(target)
            {
                if !r.contacts.contains(&through) {
                    r.contacts.push(through);
                }
            } else {
                self.report.partial(id, "unresolved beam junction");
            }
        }
        for &id in db.ids("wall-column") {
            self.progress.check()?;
            let junction = db.get(id);
            if let Ok(wall) = db.link(junction, "wall")
                && let Ok(segment) = db.one(junction, "colseg")
                && let Ok(column) = db.link(segment, "column")
                && let col = native_guid(column)
                && m.can_cut_wall(col)
                && let Some(Element::Wall(w)) = m.elements.get_mut(native_guid(wall))
            {
                if !w.contacts.contains(&col) {
                    w.contacts.push(col);
                }
            } else {
                self.report.partial(id, "unresolved wall-column connection or unsupported column section");
            }
        }
        // A node contains an ordered list of walls, then a link to the
        // junction. At a tee there may be more than one pair at that node.
        let mut nodes = std::collections::BTreeMap::new();
        let mut pairs = BTreeSet::new();
        let mut crossings = BTreeSet::new();
        let mut triples = Vec::new();
        for &id in db.ids("wall-junction") {
            self.progress.check()?;
            let link = db.get(id);
            // The participants may be stored in either one or two groups.
            let Ok(node) = link.id(link.0.len().saturating_sub(17)) else { continue };
            let walls = db.many(link, "wall");
            if !(2..=4).contains(&walls.len()) {
                continue;
            }
            match walls.as_slice() {
                [a, b] => {
                    crossings.insert((node, [native_guid(*a), native_guid(*b)]));
                }
                [a, b, c] => triples.push((node, [native_guid(*a), native_guid(*b), native_guid(*c)])),
                _ => {}
            }
            if let [a, b] = walls.as_slice() {
                pairs.insert((native_guid(*a), native_guid(*b)));
            } else {
                let leader = native_guid(walls[0]);
                for &other in &walls[1..] {
                    let target = native_guid(other);
                    if openarchistudio_core::walls::covers_return(m, leader, target)
                        && let Some(Element::Wall(current)) = m.elements.get_mut(target)
                        && !current.contacts.contains(&leader)
                    {
                        current.contacts.push(leader);
                    }
                }
            }
            for (i, &a) in walls.iter().enumerate() {
                for &b in &walls[i + 1..] {
                    if a != b {
                        nodes.entry((a.min(b), a.max(b))).or_insert_with(std::collections::BTreeSet::new).insert(node);
                    }
                }
            }
        }
        for ((a, b), ends) in nodes {
            for (base, target) in [(native_guid(a), native_guid(b)), (native_guid(b), native_guid(a))] {
                if link_equal_runs(m, &pairs, ends.len(), base, target) {
                    continue;
                }
                let (Some(op), Some(w)) = (m.wall(base), m.wall(target)) else { continue };
                if op.type_name != w.type_name || w.contacts.contains(&base) || !m.can_cut_wall(base) {
                    continue;
                }
                let same_base = (m.own_base(w) - m.own_base(op)).abs() < 0.001;
                let stacked = ends.len() >= 2
                    && same_base
                    && w.trim_top
                    && w.level == op.level
                    && w.location == op.location
                    && w.reference_offset == op.reference_offset
                    && w.start.dist(op.start) < 0.001
                    && w.end.dist(op.end) < 0.001
                    && m.own_top(w) > m.own_top(op);
                // The smaller wall owns its whole footprint inside a larger
                // wall on the same storey. Where a pier runs into a wall
                // above it, the upper wall instead owns the overlap.
                let nested = if !w.plan_profile.is_empty() && !op.plan_profile.is_empty() {
                    let body = openarchistudio_core::walls::footprint(w);
                    let mask = openarchistudio_core::walls::footprint(op);
                    if same_base && ends.len() >= 2 && (m.own_top(w) - m.own_top(op)).abs() < 0.001 {
                        openarchistudio_core::geom::area(&body) > openarchistudio_core::geom::area(&mask) + 1.
                            && openarchistudio_core::walls::minus(&[mask], &body).is_empty()
                    } else {
                        m.own_base(op) > m.own_base(w) + 0.001
                            && m.own_base(op) < m.own_top(w) - 0.001
                            && m.own_top(op) >= m.own_top(w)
                            && openarchistudio_core::walls::minus(&[body], &mask).is_empty()
                    }
                } else {
                    false
                };
                if (stacked || nested)
                    && let Some(Element::Wall(current)) = m.elements.get_mut(target)
                {
                    current.contacts.push(base);
                }
            }
        }
        link_crossings(m, &crossings, &triples);
        Ok(WallJunctions { pairs, crossings, triples })
    }

    /// Every link identifies one wall and the top surface that trims it.
    /// Keep a live reference. A trim can only remove material.
    pub(super) fn wall_trims(&mut self) -> Result<()> {
        let db = self.db;
        let m = self.session.model_mut();
        let mut trimmed = Vec::new();
        for &id in db.ids("wall-trim") {
            self.progress.check()?;
            let link = db.get(id);
            if let (Ok(a), Ok(b)) = (link.id(91), link.id(107))
                && db.is(a, "wall")
                && (db.is(b, "multi-roof") || db.is(b, "roof") || db.is(b, "shell"))
                && let Some(key) = m.elements.id(native_guid(b))
                && m.can_trim_wall(key)
                && let Some(Element::Wall(w)) = m.elements.get_mut(native_guid(a))
                && w.attach_top.is_none()
                && w.profile.is_empty()
                && w.top_cuts.is_empty()
            {
                w.attach_top = Some(native_guid(b));
                w.trim_top = true;
                trimmed.push((native_guid(a), native_guid(b)));
            } else {
                self.report.partial(id, "unresolved wall trim or unsupported cutting surface");
            }
        }
        // A roof of a higher priority runs on over the wall, which stops below it.
        trimmed.retain(|&(wall, roof)| m.wall(wall).is_some_and(|w| outranks(m, w, roof) && reaches(m, w, roof)));
        for (wall, _) in trimmed {
            if let Some(Element::Wall(w)) = m.elements.get_mut(wall) {
                w.trim_top = false;
            }
        }
        if !db.ids("wall-gable").is_empty() {
            for &id in db.ids("wall") {
                self.progress.check()?;
                if let Err(reason) = super::wall_data::apply_gables(db, id, m) {
                    self.report.partial(id, &reason);
                }
            }
        }
        Ok(())
    }

    // The pair is directional. The first GUID is the target, the second is
    // the operator. Other operation codes must not become plain subtraction.
    pub(super) fn solid_joins(&mut self, nodes: &WallJunctions) -> Result<()> {
        let db = self.db;
        let m = self.session.model_mut();
        let mut targets = std::collections::BTreeMap::new();
        let mut beams = std::collections::BTreeMap::new();
        let mut operations = solid::Pending::default();
        let mut explicit_walls = BTreeSet::new();
        for &id in db.ids("solid-operation") {
            self.progress.check()?;
            let (target, op) = match solid::read(db.get(id)) {
                Ok(link) => link,
                Err(why) => {
                    self.report.partial(id, &why);
                    continue;
                }
            };
            let operator = op.operator;
            if m.wall(target).is_some() {
                explicit_walls.insert(target);
            }
            if op.operation == Kind::SubtractUp {
                if matches!(m.elements.get(operator), Some(Element::Component(c)) if c.host.is_none() && c.adaptive.is_none())
                    && let Some(Element::Floor(f)) = m.elements.get_mut(target)
                    && f.imported.is_none()
                    && f.shape.is_empty()
                {
                    if !f.upward_cuts.contains(&operator) {
                        f.upward_cuts.push(operator)
                    }
                } else {
                    operations.add(id, target, op);
                }
            } else if op.operation != Kind::Subtract {
                operations.add(id, target, op);
            } else if m.can_cut_wall(operator)
                && let Some(key) = m.elements.id(target)
                && let Some(Element::Wall(w)) = m.elements.get_mut(target)
            {
                if !w.solid_cuts.contains(&operator) {
                    w.contacts.retain(|&g| g != operator);
                    w.solid_cuts.push(operator);
                    if let Err(why) = openarchistudio_core::walls::wall_cut_order(m, key) {
                        if let Some(Element::Wall(w)) = m.elements.get_mut(key) {
                            w.solid_cuts.retain(|&g| g != operator);
                        }
                        self.report.partial(id, &why);
                    }
                }
            } else if matches!(
                m.elements.get(operator),
                Some(Element::Wall(_) | Element::Floor(_) | Element::Column(_) | Element::StructuralColumn(_))
            ) && let Some(key) = m.elements.id(target)
                && let Some(Element::Floor(f)) = m.elements.get_mut(key)
            {
                if !f.solid_cuts.contains(&operator) {
                    f.contacts.retain(|&g| g != operator);
                    f.solid_cuts.push(operator);
                    if let Some(Element::Floor(f)) = m.elements.get(key)
                        && let Err(why) = m.floor_cut_order(f)
                    {
                        if let Some(Element::Floor(f)) = m.elements.get_mut(key) {
                            f.solid_cuts.retain(|&g| g != operator);
                        }
                        self.report.partial(id, &why);
                    }
                }
            } else if m.elements.get(operator).is_some_and(openarchistudio_core::solid_cuts::operator)
                && let Some(key) = m.elements.id(target)
                && let Some(Element::Beam(r)) = m.elements.get_mut(key)
            {
                if !r.solid_cuts.contains(&operator) {
                    r.solid_cuts.push(operator);
                    beams.entry(key).or_insert_with(Vec::new).push(id);
                }
            } else if let Some(key) = m.elements.id(target)
                && m.elements.get(operator).is_some_and(openarchistudio_core::solid_cuts::operator)
                && let Some(cuts) = m.elements.get_mut(target).and_then(body_cuts)
            {
                if !cuts.contains(&operator) {
                    cuts.push(operator);
                    targets.entry(key).or_insert_with(Vec::new).push(id);
                }
            } else {
                operations.add(id, target, op);
            }
        }
        // Segment junctions refer to editable parent members. Explicit
        // subtraction takes precedence over a material-dependent contact.
        for &id in db.ids("beam-column") {
            self.progress.check()?;
            let junction = db.get(id);
            if let Ok(beam) = db.one(junction, "beamseg").and_then(|seg| db.link(seg, "beam"))
                && let Ok(column) = db.one(junction, "colseg").and_then(|seg| db.link(seg, "column"))
                && let col = native_guid(column)
                && m.elements.get(col).and_then(Element::column).is_some()
                && let Some(key) = m.elements.id(native_guid(beam))
                && let Some(Element::Beam(r)) = m.elements.get_mut(key)
                && r.imported.is_none()
            {
                if !r.solid_cuts.contains(&col) && !r.contacts.contains(&col) {
                    r.contacts.push(col);
                    beams.entry(key).or_insert_with(Vec::new).push(id);
                }
            } else {
                self.report.partial(id, "unresolved beam-column junction");
            }
        }
        link_profile_caps(m, &nodes.pairs, &explicit_walls);
        link_profile_heads(m, &nodes.crossings, &nodes.triples, &explicit_walls);
        // All workers see the same graph. If a failed operation has to be
        // removed, recompute subsequent targets in order on the new graph.
        let validate = |m: &openarchistudio_core::model::Model, key| -> Result<()> {
            use openarchistudio_core::component_geometry::Built;
            match m.elements.get(key) {
                Some(Element::Component(c)) => {
                    openarchistudio_core::solid_cuts::check(m, key, c)?;
                    Built::body(c, m, &m.shape_key(c)).map(|_| ())
                }
                Some(Element::Shell(s)) => {
                    openarchistudio_core::solid_cuts::check_target(m, key, &s.solid_cuts)?;
                    Built::body(s, m, &s.shape_key(m)).map(|_| ())
                }
                _ => Ok(()),
            }
        };
        let progress = self.progress;
        let mut results = if targets.len() >= 32
            && let Some(pool) = openarchistudio_core::view3d::render_pool()
        {
            use rayon::prelude::*;
            let keys: Vec<_> = targets.keys().copied().collect();
            let found = pool.install(|| {
                keys.into_par_iter()
                    .map(|key| {
                        progress.check()?;
                        Ok(validate(m, key))
                    })
                    .collect::<Result<Vec<_>>>()
            })?;
            Some(found.into_iter())
        } else {
            None
        };
        for (key, links) in targets {
            self.progress.check()?;
            let result = results.as_mut().and_then(Iterator::next).unwrap_or_else(|| validate(m, key));
            if let Err(why) = result {
                results = None;
                for id in links {
                    self.report.partial(id, &why);
                }
                if let Some(cuts) = m.elements.get_mut(key).and_then(body_cuts) {
                    cuts.clear();
                }
            }
        }
        // A beam's cutters can include any of the components above.
        // Keep links on failure, but never report untrimmed geometry as verified.
        for (key, links) in beams {
            self.progress.check()?;
            let Some(Element::Beam(r)) = m.elements.get(key) else { continue };
            let mut plain = r.clone();
            plain.solid_cuts.clear();
            plain.contacts.retain(|&g| matches!(m.elements.get(g), Some(Element::Beam(_))));
            let mut parts = openarchistudio_core::component_geometry::Components::new(m);
            let solids = openarchistudio_core::view3d::lazy_solids(m, key, &Element::Beam(plain), &mut parts);
            let checked =
                solids.iter().try_for_each(|body| openarchistudio_core::solid_cuts::world(m, key, None, r, body.triangles()).map(|_| ()));
            if let Err(why) = checked {
                for id in links {
                    self.report.partial(id, &format!("beam subtraction: {why}"));
                }
            }
        }
        // Check the remaining operations against the finished native bodies.
        operations.install(m, self.progress, &mut self.report)
    }

    pub(super) fn column_joins(&mut self) -> Result<()> {
        let db = self.db;
        let m = self.session.model_mut();
        for &id in db.ids("slab-column") {
            self.progress.check()?;
            let junction = db.get(id);
            let pair = db.link(junction, "floor").and_then(|floor| {
                let segment = db.one(junction, "colseg")?;
                Ok((native_guid(floor), native_guid(db.link(segment, "column")?)))
            });
            if let Ok((slab, col)) = pair
                && matches!(m.elements.get(col), Some(Element::Column(_) | Element::StructuralColumn(_)))
                && let Some(Element::Floor(f)) = m.elements.get_mut(slab)
            {
                // The links form a set. Record enumeration changes between
                // saves, and must not change the order of geometric clipping.
                if let Err(at) = f.contacts.binary_search(&col) {
                    f.contacts.insert(at, col);
                }
            } else {
                self.report.partial(id, "unresolved slab-column connection");
            }
        }
        Ok(())
    }
}

/// What is cut out of an element whose body its type or its object makes.
fn body_cuts(e: &mut Element) -> Option<&mut Vec<openarchistudio_core::model::Guid>> {
    match e {
        Element::Component(c) => Some(&mut c.solid_cuts),
        Element::Shell(s) => Some(&mut s.solid_cuts),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openarchistudio_core::engine::Session;
    use serde_json::json;

    fn runs(offset: f64) -> (Session, Guid, Guid) {
        let mut s = Session::new();
        let [a, b] = [0., offset].map(|y| {
            let wall = s.execute("wall", &json!({"points":[[0,y],[2500,y]],"height":3000})).unwrap();
            s.model.guid(wall["ids"][0].as_u64().unwrap())
        });
        (s, a, b)
    }

    #[test]
    fn ordered_step_takeoff_counts_a_backed_finish_bend_once() {
        for backing in [[[0, 1200], [0, -1800]], [[1600, 0], [-1000, 0]]] {
            let mut s = Session::new();
            for (name, width) in [("Facing", 60), ("Backing", 240)] {
                s.execute("type", &json!({"category":"wall","name":name,"layers":[{"function":"structure","thickness":width}]})).unwrap();
            }
            let [a, b, host] = [
                ("Facing", [[0, -800], [0, 0]], 1000, [1, 1]),
                ("Facing", [[0, 0], [1200, 0]], 1000, [1, 2]),
                ("Backing", backing, 3000, [2, 1]),
            ]
            .map(|(name, points, height, order)| {
                let args = json!({"type":name,"points":points,"height":height,"location":"exterior-finish","takeoff_order":order});
                s.execute("wall", &args).unwrap()["ids"][0].as_u64().unwrap()
            });
            let check = |s: &Session, first: f64, second: f64| {
                for (id, len) in [(a, first), (b, second)] {
                    let q = s.model.quantities(id).unwrap();
                    assert!((q.areas.net - len * 1000.).abs() < 0.01);
                    assert!((q.volume - len * 60. * 1000.).abs() < 0.01);
                }
            };
            check(&s, 740., 1200.);
            s.execute("modify", &json!({"id":host,"join":false})).unwrap();
            check(&s, 800., 1140.);
            s.execute("undo", &json!({})).unwrap();
            check(&s, 740., 1200.);
        }
    }

    fn ordered_return_wall(s: &mut Session, width: i32, points: [[i32; 2]; 2], range: [i32; 2], order: [u32; 2]) -> u64 {
        let name = format!("Return {} {}", order[0], order[1]);
        s.execute("type", &json!({"category":"wall","name":name,"layers":[{"function":"structure","thickness":width}]})).unwrap();
        let args = json!({"type":name,"points":points,"base_offset":range[0],"height":range[1]-range[0],"location":"exterior-finish","takeoff_order":order});
        s.execute("wall", &args).unwrap()["ids"][0].as_u64().unwrap()
    }

    fn assert_return(s: &Session, id: u64, width: f64, area: f64) {
        let q = s.model.quantities(id).unwrap();
        assert!((q.areas.net - area).abs() < 0.01, "{id} area {}, expected {area}", q.areas.net);
        assert!((q.volume - area * width).abs() < 0.01, "{id} volume {}, expected {}", q.volume, area * width);
    }

    #[test]
    fn ordered_returns_keep_a_broad_end_on_the_reference_seam_and_short_of_the_far_axis() {
        let mut s = Session::new();
        let stem = ordered_return_wall(&mut s, 600, [[0, 5000], [0, 0]], [0, 3000], [4, 2]);
        ordered_return_wall(&mut s, 400, [[4000, 5000], [-4000, 5000]], [100, 3000], [4, 1]);
        ordered_return_wall(&mut s, 100, [[4000, 4900], [-4000, 4900]], [0, 2400], [3, 1]);
        let cross = ordered_return_wall(&mut s, 400, [[4000, -300], [-4000, -300]], [100, 3000], [4, 3]);
        assert_return(&s, stem, 600., 5000. * 3000.);
        s.execute("type", &json!({"category":"window","name":"Panel","width":900,"height":1200,"sill":600})).unwrap();
        s.execute("window", &json!({"type":"Panel","wall":stem,"offset":2500})).unwrap();
        let area = 5000. * 3000. - 900. * 1200.;
        assert_return(&s, stem, 600., area);
        // Earlier/later is not interchangeable. An unranked neighbour
        // must not be used to replace the lower end's ordinary cut.
        let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(cross) else { panic!() };
        w.takeoff_order = None;
        s.model_mut().resolve();
        assert!(s.model.quantities(stem).unwrap().areas.net < area - 1.);
    }

    #[test]
    fn ordered_returns_measure_the_wider_wall_to_a_reversed_backing() {
        let make = |flip: bool, shift: i32| {
            let mut s = Session::new();
            let edge = |[p, q]: [[i32; 2]; 2]| if flip { [[q[0], -q[1]], [p[0], -p[1]]] } else { [p, q] };
            let run = ordered_return_wall(&mut s, 600, edge([[0, 0], [4200, 0]]), [0, 3000], [1, 1]);
            ordered_return_wall(&mut s, 220, edge([[0, -4000], [0, 0]]), [0, 3000], [2, 1]);
            let back = ordered_return_wall(&mut s, 1750, edge([[0, shift - 1750], [-400, shift - 1750]]), [0, 3000], [2, 2]);
            (s, run, back)
        };
        for flip in [false, true] {
            let (mut s, run, back) = make(flip, 0);
            assert_return(&s, run, 600., 4200. * 3000.);
            let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(back) else { panic!() };
            w.join = false;
            s.model_mut().resolve();
            assert_return(&s, run, 600., 4200. * 3000.);
            let (mut s, run, _) = make(flip, 40);
            let before = s.model.quantities(run).unwrap();
            let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(run) else { panic!() };
            w.takeoff_order = None;
            s.model_mut().resolve();
            assert_eq!(before, s.model.quantities(run).unwrap());
        }
    }

    #[test]
    fn ordered_returns_keep_a_square_end_against_two_contiguous_thinner_runs() {
        let make = |gap: i32| {
            let mut s = Session::new();
            let run = ordered_return_wall(&mut s, 700, [[0, 0], [5200, 0]], [0, 3000], [3, 1]);
            ordered_return_wall(&mut s, 380, [[0, -4100], [0, 0]], [-150, 3000], [1, 1]);
            let thin = ordered_return_wall(&mut s, 120, [[-3000, 0], [0, 0]], [0, 3000], [4, 2]);
            ordered_return_wall(&mut s, 450, [[-3400, -120 - gap], [0, -120 - gap]], [0, 3000], [2, 1]);
            (s, run, thin)
        };
        let (mut s, run, thin) = make(0);
        assert_return(&s, run, 700., 5200. * 3000.);
        let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(thin) else { panic!() };
        w.start.1 += 0.005;
        w.end.1 += 0.005;
        s.model_mut().resolve();
        assert_return(&s, run, 700., 5200. * 3000.);
        s.execute("type", &json!({"category":"window","name":"Panel","width":900,"height":1200,"sill":600})).unwrap();
        s.execute("window", &json!({"type":"Panel","wall":run,"offset":2500})).unwrap();
        assert_return(&s, run, 700., 5200. * 3000. - 900. * 1200.);
        for gap in [-20, 20] {
            let (mut s, run, _) = make(gap);
            let before = s.model.quantities(run).unwrap();
            let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(run) else { panic!() };
            w.takeoff_order = None;
            s.model_mut().resolve();
            assert_eq!(before, s.model.quantities(run).unwrap());
        }
    }

    #[test]
    fn ordered_returns_never_measure_a_reversed_pair_of_tees() {
        let mut s = Session::new();
        let return_id = ordered_return_wall(&mut s, 50, [[0, 0], [0, 250]], [0, 1800], [3, 1]);
        ordered_return_wall(&mut s, 400, [[2400, 0], [-2600, 0]], [0, 2600], [2, 1]);
        ordered_return_wall(&mut s, 500, [[2400, -100], [-2600, -100]], [0, 2600], [4, 1]);
        use openarchistudio_core::walls;
        let before = walls::outline(&s.model, return_id);
        let axis = |m: &Model| {
            let wall = m.wall(return_id).unwrap();
            (wall.start, wall.end)
        };
        let saved = axis(&s.model);
        let id = s.model.guid(return_id);
        assert_return(&s, return_id, 50., 0.);
        assert_eq!(walls::outline(&s.model, return_id), before);
        assert!(!walls::plan_cut(&s.model, return_id, None, 900.).is_empty());
        assert!(!walls::prisms(&s.model, return_id, true).is_empty());
        let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(return_id) else { panic!() };
        w.join = false;
        s.model_mut().resolve();
        assert_eq!(s.model.guid(return_id), id);
        assert_eq!(axis(&s.model), saved);
        assert_return(&s, return_id, 50., 250. * 1800.);
        let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(return_id) else { panic!() };
        w.join = true;
        w.end.1 = 1800.;
        s.model_mut().resolve();
        assert!(s.model.volume(return_id).unwrap() > 0.);
    }

    #[test]
    fn ordered_returns_only_remove_the_overlap_above_the_cross_wall_foot() {
        let mut s = Session::new();
        let stem = ordered_return_wall(&mut s, 300, [[0, 0], [0, 5000]], [0, 3000], [4, 1]);
        let cross = ordered_return_wall(&mut s, 600, [[4000, 4800], [-4000, 4800]], [500, 3000], [4, 2]);
        let area = 5000. * 3000. - 200. * 2500.;
        assert_return(&s, stem, 300., area);
        s.execute("modify", &json!({"id":cross,"join":false})).unwrap();
        assert_return(&s, stem, 300., 5000. * 3000.);
        s.execute("undo", &json!({})).unwrap();
        assert_return(&s, stem, 300., area);
    }

    #[test]
    fn ordered_returns_split_a_square_on_the_earlier_stem_and_ignore_tangent_backing() {
        let mut s = Session::new();
        let main = ordered_return_wall(&mut s, 500, [[-5000, 0], [0, 0]], [0, 3000], [4, 3]);
        ordered_return_wall(&mut s, 400, [[0, 0], [4000, 0]], [0, 3000], [4, 1]);
        let stem = ordered_return_wall(&mut s, 500, [[0, 0], [0, -4000]], [0, 3000], [3, 2]);
        ordered_return_wall(&mut s, 300, [[-5000, 0], [-5000, 4000]], [300, 3000], [4, 2]);
        ordered_return_wall(&mut s, 100, [[-5000, 4000], [-5000, -4000]], [0, 3000], [3, 3]);
        assert_return(&s, main, 500., 4500. * 3000.);
        assert_return(&s, stem, 500., 4000. * 3000.);
        ordered_return_wall(&mut s, 500, [[0, -4000], [-3000, -4000]], [0, 3000], [3, 1]);
        ordered_return_wall(&mut s, 400, [[0, -4000], [-4000, -4000]], [0, 3200], [4, 4]);
        assert_return(&s, stem, 500., 3500. * 3000.);
    }

    #[test]
    fn ordered_returns_recheck_the_whole_corner_when_the_lining_is_unjoined() {
        let mut s = Session::new();
        let main = ordered_return_wall(&mut s, 600, [[-5000, 0], [0, 0]], [0, 3000], [4, 3]);
        let back = ordered_return_wall(&mut s, 500, [[5000, -600], [-350, -600]], [100, 3300], [4, 2]);
        let stem = ordered_return_wall(&mut s, 350, [[-350, -210], [-350, 2500]], [0, 3300], [4, 1]);
        let strip = ordered_return_wall(&mut s, 100, [[0, 0], [3000, 0]], [0, 2600], [3, 1]);
        let check = |s: &Session| {
            assert_return(s, main, 600., 5000. * 3000.);
            assert_return(s, stem, 350., 2500. * 3000. + 2710. * 300.);
            assert_return(s, back, 500., 5350. * 3200.);
        };
        check(&s);
        s.execute("modify", &json!({"id":strip,"join":false})).unwrap();
        assert!((s.model.quantities(main).unwrap().areas.net - 5000. * 3000.).abs() > 1.);
        s.execute("undo", &json!({})).unwrap();
        check(&s);
    }

    fn flush_starts(width: i32, shift: i32) -> (Session, [u64; 3]) {
        let mut s = Session::new();
        let ids = [
            ("Run", 500, [[0, 0], [3200, 0]], [3, 3]),
            ("Bend", width, [[0, 0], [0, 4300]], [1, 1]),
            ("Wide", 1600, [[-250, 1100 + shift], [0, 1100 + shift]], [2, 2]),
        ]
        .map(|(name, width, points, order)| {
            s.execute("type", &json!({"category":"wall","name":name,"layers":[{"function":"structure","thickness":width}]})).unwrap();
            let args = json!({"type":name,"points":points,"height":2800,"location":"exterior-finish","takeoff_order":order});
            s.execute("wall", &args).unwrap()["ids"][0].as_u64().unwrap()
        });
        (s, ids)
    }

    #[test]
    fn ordered_flush_starts_measure_a_common_seam_without_a_spur_or_notch() {
        let (mut s, [run, bend, _]) = flush_starts(200, 0);
        for (id, length, width) in [(run, 3200., 500.), (bend, 4300., 200.)] {
            let q = s.model.quantities(id).unwrap();
            assert!((q.areas.net - length * 2800.).abs() < 0.01);
            assert!((q.volume - length * 2800. * width).abs() < 0.01);
        }
        s.execute("type", &json!({"category":"window","name":"Panel","width":800,"height":1000})).unwrap();
        s.execute("window", &json!({"type":"Panel","wall":bend,"offset":2000})).unwrap();
        let q = s.model.quantities(bend).unwrap();
        assert!((q.areas.net - (4300. * 2800. - 800_000.)).abs() < 0.01);
        assert!((q.volume - q.areas.net * 200.).abs() < 0.01);
    }

    #[test]
    fn ordered_flush_starts_assign_equal_widths_by_order_only_once() {
        let (s, [run, bend, _]) = flush_starts(500, 0);
        for (id, length) in [(run, 2700.), (bend, 4800.)] {
            let q = s.model.quantities(id).unwrap();
            assert!((q.areas.net - length * 2800.).abs() < 0.01);
            assert!((q.volume - length * 2800. * 500.).abs() < 0.01);
        }
    }

    #[test]
    fn ordered_flush_starts_require_a_complete_end_face() {
        for width in [200, 500] {
            let (mut s, [run, bend, _]) = flush_starts(width, 10);
            let before = [run, bend].map(|id| (id, s.model.quantities(id).unwrap()));
            for (id, q) in before {
                let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(id) else { panic!() };
                w.takeoff_order = None;
                s.model_mut().resolve();
                let ordinary = s.model.quantities(id).unwrap();
                assert_eq!((q.areas.net, q.volume), (ordinary.areas.net, ordinary.volume));
            }
        }
    }

    #[test]
    fn a_flush_beam_crossing_the_finish_cancels_the_thin_return_only_on_its_own_face() {
        let mut s = Session::new();
        s.execute("material", &json!({"name":"Coat","color":"#b9bbc1"})).unwrap();
        for (name, priority) in [("Core", 300), ("Insert", 500)] {
            s.execute("material", &json!({"name":name,"building":{"finish":"Coat","priority":priority,"foreground":1}})).unwrap();
        }
        let layers = json!([{"function":"structure","thickness":400,"material":"Core"}]);
        s.execute("type", &json!({"category":"wall","name":"Board","layers":layers})).unwrap();
        s.execute("type", &json!({"category":"beam","name":"Band","width":100,"depth":250,"material":"Insert"})).unwrap();
        let panel = json!({"type":"Board","points":[[0,0],[2000,0]],"height":3000,"location":"exterior-finish","takeoff_order":[3,9]});
        let id = s.execute("wall", &panel).unwrap()["ids"][0].as_u64().unwrap();
        let beam = json!({"type":"Band","points":[[-100,-50.1],[2100,-49.9]],"offset":1000,"justify":"centre"});
        let band = s.execute("beam", &beam).unwrap()["ids"][0].as_u64().unwrap();
        let q = s.model.quantities(id).unwrap();
        assert!((q.areas.net - 2000. * 2750.).abs() < 0.01, "{}", q.areas.net);
        // The beam remains in its actual position. A thin taper under
        // the finish still contributes volume, unlike the exposed area.
        assert!(q.volume > 2000. * (3000. * 400. - 250. * 100.));
        s.execute("move", &json!({"ids":[band],"by":[0,-0.5]})).unwrap();
        let buried = s.model.quantities(id).unwrap();
        assert!((buried.areas.net - buried.volume / 400.).abs() < 0.01);
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(s.model.quantities(id).unwrap().areas.net, q.areas.net);
    }

    #[test]
    fn polygon_wall_takes_a_sloping_beam_by_its_drawn_outline_and_material_priority() {
        let mut s = Session::new();
        s.execute("material", &json!({"name":"Finish","color":"#9d9688"})).unwrap();
        for (name, priority) in [("Block", 350), ("Lintel", 410)] {
            s.execute("material", &json!({"name":name,"building":{"finish":"Finish","priority":priority,"foreground":1}})).unwrap();
        }
        let layers = json!([{"function":"structure","thickness":400,"material":"Block"}]);
        s.execute("type", &json!({"category":"wall","name":"Panel","layers":layers})).unwrap();
        s.execute("type", &json!({"category":"beam","name":"Rail","width":160,"depth":200,"material":"Lintel"})).unwrap();
        let panel = json!({"type":"Panel","points":[[0,0],[4000,0]],"height":3000,"location":"exterior-finish",
            "plan_profile":[[0,800],[1,800],[1,1200],[0,1200]],"exterior_edges":[1]});
        let id = s.execute("wall", &panel).unwrap()["ids"][0].as_u64().unwrap();
        let whole = s.model.quantities(id).unwrap();
        assert!(!s.model.wall(id).unwrap().join);
        let beam = json!({"type":"Rail","points":[[1000,800],[3000,800]],"offset":600,"end_offset":2100,"justify":"centre"});
        s.execute("beam", &beam).unwrap();
        let check = |s: &Session, missing: f64| {
            let q = s.model.quantities(id).unwrap();
            assert!((whole.areas.net - q.areas.net - missing).abs() < 0.01);
            assert!((whole.volume - q.volume - missing * 80.).abs() < 0.1);
        };
        // The beam runs 2500 mm in elevation. Half its width is inside the wall.
        check(&s, 2500. * 200.);
        s.execute("material", &json!({"name":"Lintel","building":{"finish":"Finish","priority":320,"foreground":1}})).unwrap();
        check(&s, 0.);
        s.execute("undo", &json!({})).unwrap();
        check(&s, 2500. * 200.);
    }

    fn wall_with_deck(boundary: &[[i32; 2]], offset: i32) -> (Session, u64) {
        let mut s = Session::new();
        s.execute("material", &json!({"name":"Stone finish","color":"#887766"})).unwrap();
        for (category, name, t) in [("wall", "Masonry", 320), ("floor", "Deck", 200)] {
            s.execute("material", &json!({"name":name,"building":{"finish":"Stone finish","priority":420,"foreground":1}})).unwrap();
            let layers = json!([{"function":"structure","thickness":t,"material":name}]);
            s.execute("type", &json!({"category":category,"name":name,"layers":layers})).unwrap();
        }
        let wall = json!({"type":"Masonry","points":[[0,0],[4200,0]],"height":2800,"location":"exterior-finish","takeoff_order":[2,1]});
        let id = s.execute("wall", &wall).unwrap()["ids"][0].as_u64().unwrap();
        s.execute("type", &json!({"category":"window","name":"Panel","width":1000,"height":1300,"sill":500})).unwrap();
        s.execute("window", &json!({"type":"Panel","wall":id,"offset":2100})).unwrap();
        let slab = json!({"type":"Deck","boundary":boundary,"offset":offset});
        s.execute("floor", &slab).unwrap();
        (s, id)
    }

    #[test]
    fn ordered_fold_takeoff_matches_surviving_skins_after_a_slab_cut() {
        // The 450 by 600 rise makes a 750 mm face. A slab removes its
        // middle third. Only a paired lower third can close at the fold.
        for (shift, gap, priority, net, split) in [
            (0., 0.018, 400, 650_000., false),
            (0., 0.039, 400, 900_000., false),    // Even the lower third stays open.
            (0.004, 0.018, 400, 900_000., false), // No shared corner.
            (0., 0.018, 500, 1_100_000., false),  // Only the first skin is cut.
            (0., 0.018, 400, 650_000., true),
            (0., 0.039, 400, 900_000., true),
        ] {
            let mut s = Session::new();
            s.execute("material", &json!({"name":"Finish","color":"#887766"})).unwrap();
            for (name, rank) in [("Inside", 400), ("Outside", priority), ("Deck", 420)] {
                s.execute("material", &json!({"name":name,"building":{"finish":"Finish","priority":rank,"foreground":1}})).unwrap();
            }
            let (run, rise) = (450. + 0.8 * gap, 600. - 0.6 * gap);
            // A station on the far edge splits only the inside skin. Two
            // halves of the same slab add an unrelated diagonal seam.
            let mut inside = vec![[0, 0], [100, 0], [550, 600], [0, 600]];
            if split {
                inside.insert(3, [190, 600]);
            }
            let skins = json!([
                {"material":"Inside","outline":inside},
                {"material":"Outside","outline":[[100.+shift,0],[700,0],[700,600],[100.+shift+run,rise]]}
            ]);
            let layers = json!([{"function":"structure","thickness":700,"material":"Inside"}]);
            let ty = json!({"category":"wall","name":"Panel","wall_section":{"name":"Fold","skins":skins},"layers":layers});
            s.execute("type", &ty).unwrap();
            let layers = json!([{"function":"structure","thickness":200,"material":"Deck"}]);
            s.execute("type", &json!({"category":"floor","name":"Deck","layers":layers})).unwrap();
            let args = json!({"type":"Panel","points":[[0,0],[1000,0]],"height":600,"takeoff_order":[2,1]});
            let id = s.execute("wall", &args).unwrap()["ids"][0].as_u64().unwrap();
            let [a, b, c, d] = [[-100, -900], [1100, -900], [1100, 900], [-100, 900]];
            let panels = if split { vec![vec![a, b, c], vec![a, c, d]] } else { vec![vec![a, b, c, d]] };
            for boundary in &panels {
                s.execute("floor", &json!({"type":"Deck","boundary":boundary,"offset":400})).unwrap();
            }
            let check = |s: &Session| {
                let q = s.model.quantities(id).unwrap();
                assert!((q.areas.net - net).abs() < 0.01, "{} vs {net}", q.areas.net);
                assert!(q.areas.openings.abs() < 0.01);
                // Exact trapezoid areas, including the taper: the finish
                // rule must not fill a gap or change either body's volume.
                let inside = 325. * 400.;
                let outside = ((600. - shift) * (600. + rise) - 600. * run) * 0.5;
                let cut = if priority > 420 { 0. } else { 200. * (600. - shift - 300. * run / rise) };
                assert!((q.volume - 1000. * (inside + outside - cut)).abs() < 0.01);
            };
            check(&s);
            for _ in &panels {
                s.execute("undo", &json!({})).unwrap();
            }
            assert!((s.model.quantities(id).unwrap().areas.net - 1_350_000.).abs() < 0.01);
            for _ in &panels {
                s.execute("redo", &json!({})).unwrap();
            }
            check(&s);
        }
    }

    #[test]
    fn ordered_lap_takeoff_separates_a_low_return_from_the_outer_corner() {
        // Two pairs of bends share the middle axis. One wider end
        // passes through its corner; the opposite one stops short.
        for (thin, wide, low, left, right) in [(160., 360., 90., 30., 50.), (220., 500., 180., 45., 20.)] {
            let mut s = Session::new();
            for (name, width) in [("Kerb", thin), ("Back", wide)] {
                let layer = json!({"function":"structure","thickness":width});
                s.execute("type", &json!({"category":"wall","name":name,"layers":[layer]})).unwrap();
            }
            let (len, arm, high) = (3200., 1400., 2600.);
            let [a, b, run, first, back, last] = [
                ("Kerb", low, 1, [[0., -arm], [0., 0.]]),
                ("Kerb", low, 2, [[len, 0.], [len, arm]]),
                ("Kerb", low, 3, [[0., 0.], [len, 0.]]),
                ("Back", high, 4, [[len + right, arm + 100.], [len + right, 0.]]),
                ("Back", high, 5, [[len + right, 0.], [-left, 0.]]),
                ("Back", high, 6, [[-left, 0.], [-left, -arm - 100.]]),
            ]
            .map(|(name, height, rank, points)| {
                let args = json!({"type":name,"height":height,"takeoff_order":[2,rank],"points":points});
                s.execute("wall", &args).unwrap()["ids"][0].as_u64().unwrap()
            });
            let check = |s: &Session| {
                let (half, reach) = (thin / 2., wide / 2.);
                // Sum the disjoint halves of the shoulder and subtract the
                // same pieces at the receiving face. Both terminals must
                // respect their unequal heights.
                let branch = ((arm + reach) + (arm - half)) * half * low;
                let length = len + left + right;
                let notch = (wide + (reach - half)) * half * low;
                for (id, face, volume) in [
                    (a, (arm + reach) * low, branch),
                    (b, (arm - half) * low, branch),
                    (run, len * low, len * low * thin),
                    (first, (arm + 100. + reach) * high, (arm + 100. + reach) * high * wide),
                    (last, (arm + 100. - reach) * high, (arm + 100. - reach) * high * wide),
                    (back, length * high - thin * low, length * high * wide - notch),
                ] {
                    let q = s.model.quantities(id).unwrap();
                    assert!((q.areas.net - face).abs() < 0.01, "{id} area {} vs {face}", q.areas.net);
                    assert!((q.volume - volume).abs() < 0.01, "{id} volume {} vs {volume}", q.volume);
                    assert!(q.areas.openings.abs() < 0.01);
                }
            };
            check(&s);
            s.execute("move", &json!({"ids":[first,back,last],"by":[0,0,600]})).unwrap();
            let plain = |s: &Session| {
                let q = s.model.quantities(run).unwrap();
                assert!((q.volume - (len - thin) * thin * low).abs() < 0.01);
            };
            plain(&s);
            s.execute("undo", &json!({})).unwrap();
            check(&s);
            s.execute("redo", &json!({})).unwrap();
            plain(&s);
        }
    }

    fn rebated_wall(y0: i32, y1: i32) -> (Session, u64) {
        wall_with_deck(&[[-100, y0], [4300, y0], [4300, y1], [-100, y1]], 2900)
    }

    #[test]
    fn ordered_rebate_takeoff_excludes_enclosed_columns_from_volume_only() {
        let mut s = Session::new();
        let layers = json!([{"function":"structure","thickness":1000}]);
        s.execute("type", &json!({"category":"wall","name":"Panel","layers":layers})).unwrap();
        s.execute("type", &json!({"category":"column","name":"Pier","width":160,"depth":120})).unwrap();
        let wall = json!({"type":"Panel","points":[[300,600],[3500,3000]],"height":1200,"takeoff_order":[3,4]});
        let id = s.execute("wall", &wall).unwrap()["ids"][0].as_u64().unwrap();
        let piers = [[1100, 1200], [2700, 2400]].map(|at| {
            let args = json!({"type":"Pier","at":at,"height":2400});
            s.execute("column", &args).unwrap()["id"].as_u64().unwrap()
        });
        let contacts = piers.map(|k| s.model.guid(k));
        let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(id) else { panic!() };
        w.contacts.extend(contacts);
        s.model_mut().resolve();
        s.model.check().unwrap();
        let check = |s: &Session, count: f64, net: f64| {
            let q = s.model.quantities(id).unwrap();
            let volume = (4000. * 1000. - count * 160. * 120.) * 1200.;
            assert!((q.volume - volume).abs() < 0.01);
            assert!((q.areas.net - net).abs() < 0.01);
            assert!(q.areas.openings.abs() < 0.01);
        };
        let face = 4000. * 1200.;
        check(&s, 2., face);
        // The first pier now straddles the end. Only half its footprint
        // cuts the wall. Keep the existing equivalent length in this case.
        s.execute("move", &json!({"ids":[piers[0]],"by":[-800,-600,0]})).unwrap();
        let notched = face - 1.5 * 160. * 120. * 1200. / 1000.;
        check(&s, 1.5, notched);
        s.execute("undo", &json!({})).unwrap();
        check(&s, 2., face);
        s.execute("redo", &json!({})).unwrap();
        check(&s, 1.5, notched);
    }

    #[test]
    fn ordered_rebate_takeoff_measures_a_groove_below_an_intact_head() {
        let full = 4200. * 2800. - 1_300_000.;
        for (lo, hi, depth, missing) in [(-80, 500, 80., 200.), (-500, -80, 240., 0.), (-500, 500, 320., 200.)] {
            let (s, id) = wall_with_deck(&[[-100, lo], [4300, lo], [4300, hi], [-100, hi]], 2400);
            let q = s.model.quantities(id).unwrap();
            assert!((q.areas.net - (full - 4200. * missing)).abs() < 0.01);
            assert!((q.areas.openings - 1_300_000.).abs() < 0.01);
            assert!((q.volume - (full * 320. - 4200. * depth * 200.)).abs() < 0.01);
        }
    }

    #[test]
    fn ordered_rebate_takeoff_excludes_a_notch_that_stops_behind_the_finish() {
        // A 1700 mm notch stops 20 mm inside the wall. It leaves the
        // finish intact there, yet the remaining 60 mm still removes volume.
        let (mut s, id) =
            wall_with_deck(&[[-100, -80], [4300, -80], [4300, 500], [2800, 500], [2800, -20], [1100, -20], [1100, 500], [-100, 500]], 2400);
        let full = 4200. * 2800. - 1_300_000.;
        let check = |s: &Session| {
            let q = s.model.quantities(id).unwrap();
            assert!((q.areas.net - (full - (4200. - 1700.) * 200.)).abs() < 0.01);
            assert!((q.areas.openings - 1_300_000.).abs() < 0.01);
            assert!((q.volume - (full * 320. - (4200. * 80. - 1700. * 20.) * 200.)).abs() < 0.01);
        };
        check(&s);
        s.execute("undo", &json!({})).unwrap();
        assert!((s.model.quantities(id).unwrap().areas.net - full).abs() < 0.01);
        s.execute("redo", &json!({})).unwrap();
        check(&s);
    }

    #[test]
    fn ordered_rebate_takeoff_limits_the_parallel_seat_to_the_return_height() {
        let mut s = Session::new();
        let run = ordered_return_wall(&mut s, 300, [[3600, 0], [800, 0]], [0, 2400], [1, 2]);
        s.execute("type", &json!({"category":"wall","name":"Panel","layers":[{"function":"structure","thickness":400}]})).unwrap();
        let panel = s
            .execute(
                "wall",
                &json!({"type":"Panel","points":[[3600,30],[0,30]],"height":3200,"takeoff_order":[1,1],
            "plan_profile":[[0,-90],[1,-90],[1,90],[0.3,90],[0,90]]}),
            )
            .unwrap()["ids"][0]
            .as_u64()
            .unwrap();
        let head = s
            .execute(
                "wall",
                &json!({"type":"Panel","points":[[3600,-2000],[3600,0]],"base_offset":1800,"height":1050,
            "takeoff_order":[2,1],"location":"exterior-finish","plan_profile":[[0,0],[1,0],[1,400],[0,400]]}),
            )
            .unwrap()["ids"][0]
            .as_u64()
            .unwrap();
        let [a, b, c] = [run, panel, head].map(|i| s.model.guid(i));
        assert!(!openarchistudio_core::walls::covers_profile_head(&s.model, a, b, c));
        s.execute("material", &json!({"name":"Finish","color":"#887766"})).unwrap();
        s.execute("material", &json!({"name":"Brick","building":{"finish":"Finish","priority":420,"foreground":1}})).unwrap();
        for name in ["Panel", "Return 1 2"] {
            s.model_mut().types.wall.get_mut(name).unwrap().layers[0].material = "Brick".into();
        }
        let links = BTreeSet::from([(1, [a, b]), (2, [b, c])]);
        link_profile_heads(s.model_mut(), &links, &[(1, [a, b, c])], &BTreeSet::new());
        assert!(s.model.wall(panel).unwrap().contacts.is_empty());
        let together = BTreeSet::from([(1, [a, b]), (1, [b, c])]);
        link_profile_heads(s.model_mut(), &together, &[(1, [a, b, c])], &BTreeSet::from([a]));
        assert!(s.model.wall(panel).unwrap().contacts.is_empty());
        link_profile_heads(s.model_mut(), &together, &[(1, [a, b, c])], &BTreeSet::new());
        s.model_mut().resolve();
        s.model.check().unwrap();
        assert_eq!(s.model.wall(panel).unwrap().contacts, [c]);
        let check = |s: &Session, rise: f64, gap: f64| {
            use openarchistudio_core::walls::{prism_volume, prisms};
            let v = 3600. * 180. * 3200. - 400. * 60. * rise - 2800. * 120. * gap;
            let measured = s.model.quantities(panel).unwrap().volume;
            let model = prisms(&s.model, panel, true).iter().map(prism_volume).sum::<f64>();
            assert!((measured - v).abs() < 0.01 && (model - v).abs() < 0.01, "expected {v}, got {measured} and {model} at gap {gap}");
        };
        check(&s, 1050., 600.);
        s.execute("modify", &json!({"id":head,"base_offset":2000})).unwrap();
        check(&s, 1050., 400.);
        s.execute("move", &json!({"ids":[run],"by":[0,30]})).unwrap();
        check(&s, 1050., 0.);
        s.execute("undo", &json!({})).unwrap();
        check(&s, 1050., 400.);
        s.execute("undo", &json!({})).unwrap();
        check(&s, 1050., 600.);
    }

    #[test]
    fn ordered_rebate_takeoff_carries_a_cap_only_through_the_enclosing_wall() {
        // The core rises above the lower casing. Its head remains
        // present even though the upper casing reaches higher still.
        let (mut s, id) = wall_with_deck(&[[-100, -500], [4300, -500], [4300, -80], [-100, -80]], 2200);
        let skin = json!({"function":"structure","thickness":500,"material":"Masonry"});
        s.execute("type", &json!({"category":"wall","name":"Casing","layers":[skin]})).unwrap();
        let [lower, upper] = [(0, 2500, 2), (2200, 900, 3)].map(|(z, h, rank)| {
            let args = json!({"type":"Casing","points":[[0,-160],[4200,-160]],"height":h,"base_offset":z,
                "takeoff_order":[2,rank],"plan_profile":[[0,-250],[1,-250],[1,250],[0,250]]});
            s.execute("wall", &args).unwrap()["ids"][0].as_u64().unwrap()
        });
        let cap = s.model.guid(upper);
        let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(lower) else { panic!() };
        w.contacts.push(cap);
        s.model_mut().resolve();
        s.model.check().unwrap();
        let check = |s: &Session, gap: f64| {
            let area = 4200. * (2800. - gap) - 1_300_000.;
            let q = s.model.quantities(id).unwrap();
            assert!((q.areas.net - area).abs() < 0.01);
            assert!((q.areas.openings - 1_300_000.).abs() < 0.01);
            assert!((q.volume - (area * 320. - 4200. * 200. * 240.)).abs() < 0.01);
        };
        check(&s, 300.);
        s.execute("move", &json!({"ids":[upper],"by":[80,0]})).unwrap();
        check(&s, 0.);
        s.execute("undo", &json!({})).unwrap();
        check(&s, 300.);
        s.execute("modify", &json!({"id":upper,"base_offset":2300})).unwrap();
        check(&s, 200.);
        s.execute("modify", &json!({"id":upper,"base_offset":2600})).unwrap();
        check(&s, 0.);
        s.execute("undo", &json!({})).unwrap();
        check(&s, 200.);
        s.execute("redo", &json!({})).unwrap();
        check(&s, 0.);
    }

    #[test]
    fn ordered_rebate_takeoff_measures_the_outer_face_on_either_side_of_a_seat() {
        for (y0, y1, depth, outer_height) in [(-80, 500, 80., 2700.), (-500, -80, 240., 2800.), (-500, 500, 320., 2700.)] {
            let (s, id) = rebated_wall(y0, y1);
            let q = s.model.quantities(id).unwrap();
            assert!((q.areas.net - (4200. * outer_height - 1_300_000.)).abs() < 0.01);
            assert!((q.areas.openings - 1_300_000.).abs() < 0.01);
            assert!((q.volume - ((4200. * 2800. - 1_300_000.) * 320. - 4200. * depth * 100.)).abs() < 0.01);
        }
    }

    #[test]
    fn ordered_rebate_takeoff_follows_live_construction_priority() {
        let (mut s, id) = rebated_wall(-80, 500);
        let area = |s: &Session| s.model.quantities(id).unwrap().areas.net;
        let full = 4200. * 2800. - 1_300_000.;
        let cut = full - 4200. * 100.;
        assert!((area(&s) - cut).abs() < 0.01);
        s.execute("material", &json!({"name":"Deck","building":{"finish":"Stone finish","priority":419,"foreground":1}})).unwrap();
        assert!((area(&s) - full).abs() < 0.01);
        s.execute("undo", &json!({})).unwrap();
        assert!((area(&s) - cut).abs() < 0.01);
        s.execute("redo", &json!({})).unwrap();
        assert!((area(&s) - full).abs() < 0.01);
    }

    fn overlapping_walls() -> (Session, [u64; 5]) {
        let mut s = Session::new();
        for (name, width) in [("Stem", 300), ("Deep", 1600), ("Across", 500), ("Above", 400)] {
            s.execute("type", &json!({"category":"wall","name":name,"layers":[{"function":"structure","thickness":width}]})).unwrap();
        }
        let ids=[
            ("Stem",[[0,0],[0,4400]],0,6000,1),
            ("Stem",[[0,3700],[0,5400]],0,2500,2),
            ("Deep",[[800,3800],[0,3800]],0,2500,3),
            ("Across",[[-1500,4400],[0,4400]],2500,3500,4),
            ("Above",[[0,4400],[1500,4400]],3000,3000,5),
        ].map(|(name,points,base,height,index)| {
            let args=json!({"type":name,"points":points,"base_offset":base,"height":height,"location":"exterior-finish","takeoff_order":[index,1]});
            s.execute("wall",&args).unwrap()["ids"][0].as_u64().unwrap()
        });
        (s, ids)
    }

    #[test]
    fn ordered_overlap_takeoff_separates_the_low_corner_from_the_two_upper_bands() {
        let (s, [tall, buried, deep, _, _]) = overlapping_walls();
        let face = 4400. * 2500. + 3900. * 500. + 4000. * 3000.;
        let q = s.model.quantities(tall).unwrap();
        assert!((q.areas.net - face).abs() < 0.01);
        assert!((q.volume - face * 300.).abs() < 0.01);
        let q = s.model.quantities(buried).unwrap();
        assert_eq!((q.areas.net, q.volume), (0., 0.));
        let q = s.model.quantities(deep).unwrap();
        assert!((q.areas.net - 500. * 2500.).abs() < 0.01);
        assert!((q.volume - (800. * 1600. - 300. * 600.) * 2500.).abs() < 0.01);
    }

    #[test]
    fn ordered_overlap_takeoff_requires_continuous_coverage_after_edits() {
        let (mut s, [tall, buried, _, _, _]) = overlapping_walls();
        s.execute("type", &json!({"category":"window","name":"Panel","width":300,"height":1000})).unwrap();
        s.execute("window", &json!({"type":"Panel","wall":tall,"offset":3700})).unwrap();
        assert!(s.model.volume(buried).unwrap() > 0.);
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(s.model.volume(buried).unwrap(), 0.);
        s.execute("redo", &json!({})).unwrap();
        assert!(s.model.volume(buried).unwrap() > 0.);
    }

    fn splayed_walls(span: f64, rotate: bool) -> (Session, [u64; 6]) {
        let mut s = Session::new();
        let x = span;
        let ids = [
            ("Front", 400, [[0., 0.], [0., 2000.]], [1, 2]),
            ("Back", 200, [[x, -700.], [x, 2900.]], [1, 1]),
            ("Bottom", 700, [[0., 0.], [x, 0.]], [1, 3]),
            ("Top", 900, [[x, 2000.], [0., 2000.]], [1, 4]),
            ("First", 300, [[2000., -700.], [x, -700.]], [2, 1]),
            ("Last", 350, [[x, 2900.], [2000., 2900.]], [2, 2]),
        ]
        .map(|(name, width, points, rank)| {
            s.execute("type", &json!({"category":"wall","name":name,"layers":[{"function":"structure","thickness":width}]})).unwrap();
            let points = points.map(|[x, y]| if rotate { [100. - y, x - 600.] } else { [x, y] });
            let args = json!({"type":name,"points":points,"height":3000,"location":"exterior-finish","takeoff_order":rank});
            s.execute("wall", &args).unwrap()["ids"][0].as_u64().unwrap()
        });
        (s, ids)
    }

    #[test]
    fn ordered_splay_takeoff_counts_the_two_returns_and_the_outer_face() {
        for (span, rotate) in [(400., false), (399.98, true)] {
            let (mut s, [front, back, a, b, _, _]) = splayed_walls(span, rotate);
            for (id, depth) in [(a, 700.), (b, 900.)] {
                let q = s.model.quantities(id).unwrap();
                assert!(q.areas.net.abs() < 0.01);
                assert!((q.volume - span * span / 400. * depth / 2. * 3000.).abs() < 0.01);
            }
            let q = s.model.quantities(front).unwrap();
            assert!((q.areas.net - 3600. * 3000.).abs() < 0.01);
            assert!((q.volume - 2800. * 400. * 3000.).abs() < 0.01);
            let q = s.model.quantities(back).unwrap();
            assert!((q.areas.net - 2950. * 3000.).abs() < 0.01);
            assert!((q.volume - 2950. * 200. * 3000.).abs() < 0.01);
            s.execute("type", &json!({"category":"window","name":"Panel","width":800,"height":1000})).unwrap();
            s.execute("window", &json!({"type":"Panel","wall":front,"offset":1000})).unwrap();
            let q = s.model.quantities(front).unwrap();
            assert!((q.areas.net - 10_000_000.).abs() < 0.01);
            assert!((q.volume - 3_040_000_000.).abs() < 0.01);
        }
    }

    #[test]
    fn ordered_splay_takeoff_distinguishes_finish_from_intersection_priority() {
        let (mut s, [front, back, turn, _, _, _]) = splayed_walls(399.98, true);
        for (finish, color, name) in [("Pale", "#cabbaa", "Outer"), ("Dark", "#333355", "Inner")] {
            s.execute("material", &json!({"name":finish,"color":color})).unwrap();
            s.execute("material", &json!({"name":name,"building":{"finish":finish,"priority":460,"foreground":1}})).unwrap();
        }
        for name in ["Front", "Back", "Top", "Bottom", "First", "Last"] {
            let material = if name == "Front" { "Outer" } else { "Inner" };
            s.model_mut().types.wall.get_mut(name).unwrap().layers[0].material = material.into();
        }
        assert!((s.model.quantities(front).unwrap().areas.net - 3600. * 3000.).abs() < 0.01);
        assert!((s.model.volume(back).unwrap() - 2950. * 200. * 3000.).abs() < 0.01);
        assert!(s.model.quantities(turn).unwrap().areas.net.abs() < 0.01);
        s.execute("material", &json!({"name":"Outer","building":{"finish":"Pale","priority":461,"foreground":1}})).unwrap();
        assert!(s.model.quantities(turn).unwrap().areas.net > 0.);
        s.execute("undo", &json!({})).unwrap();
        assert!(s.model.quantities(turn).unwrap().areas.net.abs() < 0.01);
        s.model_mut().types.wall.get_mut("Top").unwrap().layers[0].material = "Outer".into();
        assert!(s.model.quantities(turn).unwrap().areas.net > 0.);
    }

    #[test]
    fn ordered_splay_takeoff_rechecks_the_far_corner_and_the_actual_width() {
        let (mut s, [_, _, turn, _, _, last]) = splayed_walls(400., false);
        s.execute("modify", &json!({"id":last,"join":false})).unwrap();
        let ordinary = s.model.quantities(turn).unwrap();
        s.execute("undo", &json!({})).unwrap();
        let q = s.model.quantities(turn).unwrap();
        assert!(q.areas.net.abs() < 0.01);
        assert!(ordinary.areas.net > 0.);
        s.execute("redo", &json!({})).unwrap();
        assert_eq!(s.model.volume(turn).unwrap(), ordinary.volume);
        let (s, [_, _, turn, _, _, _]) = splayed_walls(399., false);
        assert!(s.model.quantities(turn).unwrap().areas.net > 0.);
    }

    fn step_walls(reverse: bool, offset: i32, group: u32) -> (Session, [u64; 3]) {
        let mut s = Session::new();
        let (a, b) = if reverse { (400, 500) } else { (500, 400) };
        let ids = [
            ("First", a, [[a, 1100], [a, 0]], 1, 1),
            ("Return", 160, [[a, 0], [b + offset, 0]], 2, 1),
            ("Last", b, [[b + offset, 0], [b + offset, -450]], 3, group),
        ]
        .map(|(name, width, points, order, group)| {
            s.execute("type", &json!({"category":"wall","name":name,"layers":[{"function":"structure","thickness":width}]})).unwrap();
            let points = points.map(|[x, y]| if reverse { [2400 - y, x - 100] } else { [x, y] });
            let args = json!({"type":name,"points":points,"height":3000,"location":"exterior-finish","takeoff_order":[group,order]});
            let wall = s.execute("wall", &args).unwrap();
            wall["ids"][0].as_u64().unwrap()
        });
        (s, ids)
    }

    #[test]
    fn ordered_step_takeoff_shares_one_inner_corner_across_three_walls() {
        for reverse in [false, true] {
            let (mut s, ids) = step_walls(reverse, 0, 1);
            let area = [1100., 100., 450.];
            // The broad run gives up half the return depth. The narrow
            // run gains it. Only the difference belongs to the triangle.
            let plan = if reverse { [400. * 1180., 8000., 500. * 370.] } else { [500. * 1020., 8000., 400. * 530.] };
            for (i, id) in ids.into_iter().enumerate() {
                let q = s.model.quantities(id).unwrap();
                assert!((q.areas.net - area[i] * 3000.).abs() < 0.01);
                assert!((q.volume - plan[i] * 3000.).abs() < 0.01);
            }
            s.execute("modify", &json!({"id":ids[1],"join":false})).unwrap();
            assert!((s.model.volume(ids[1]).unwrap() - 48_000_000.).abs() < 0.01);
            s.execute("undo", &json!({})).unwrap();
            assert!((s.model.volume(ids[1]).unwrap() - 24_000_000.).abs() < 0.01);
            s.execute("redo", &json!({})).unwrap();
            assert!((s.model.volume(ids[1]).unwrap() - 48_000_000.).abs() < 0.01);
        }
    }

    #[test]
    fn ordered_step_takeoff_stops_at_a_flush_turn_on_the_opposite_end() {
        let (mut s, [_, _, wall]) = step_walls(true, 0, 1);
        for (points, rank) in [([[2850, 60], [3600, 60]], 1), ([[2850, 60], [2850, 1200]], 2)] {
            let args = json!({"type":"Return","points":points,"height":3000,"location":"exterior-finish","takeoff_order":[2,rank]});
            s.execute("wall", &args).unwrap();
        }
        let q = s.model.quantities(wall).unwrap();
        assert!((q.areas.net - 450. * 3000.).abs() < 0.01);
        assert!((q.volume - 500. * (450. - 80.) * 3000.).abs() < 0.01);
    }

    #[test]
    fn ordered_step_takeoff_clips_a_jamb_inside_the_mitre() {
        let (mut s, [wall, _, _]) = step_walls(false, 0, 1);
        s.execute("type", &json!({"category":"window","name":"Slot","width":80,"height":600})).unwrap();
        s.execute("window", &json!({"type":"Slot","wall":wall,"offset":1020})).unwrap();
        let q = s.model.quantities(wall).unwrap();
        // Between 40 and 120 from the tip the 500-wide wall tapers from
        // 375 to 125. The opening cuts 250 on average, not 500.
        assert!((q.areas.net - (1100. * 3000. - 80. * 600.)).abs() < 0.01);
        assert!((q.volume - (500. * 1020. * 3000. - 250. * 80. * 600.)).abs() < 0.01);
    }

    #[test]
    fn ordered_step_takeoff_accepts_the_continuous_finish_but_not_an_extra_crossing() {
        let (mut s, [_, step, _]) = step_walls(false, 0, 1);
        s.execute("type", &json!({"category":"wall","name":"Strip","layers":[{"function":"structure","thickness":100}]})).unwrap();
        let args = json!({"type":"Strip","points":[[500,0],[500,-450]],"height":3000,"location":"exterior-finish","takeoff_order":[1,4]});
        s.execute("wall", &args).unwrap();
        assert!((s.model.volume(step).unwrap() - 24_000_000.).abs() < 0.01);
        let args = json!({"type":"Strip","points":[[500,-200],[500,250]],"height":900,"location":"exterior-finish","takeoff_order":[2,1]});
        s.execute("wall", &args).unwrap();
        let q = s.model.quantities(step).unwrap();
        let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(step) else { panic!() };
        w.takeoff_order = None;
        s.model_mut().resolve();
        assert_eq!(q.volume, s.model.volume(step).unwrap());
    }

    #[test]
    fn ordered_step_takeoff_measures_only_above_a_proven_square_lower_cap() {
        let (mut s, [_, step, narrow]) = step_walls(false, 0, 1);
        // Imported axes can differ by a fraction of a micron. Their
        // reference ends still coincide, but the end faces are not parallel.
        let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(narrow) else { panic!() };
        w.start.0 -= 0.0001;
        w.start.1 += 0.0002;
        s.model_mut().resolve();
        for (name, width) in [("Facing", 100), ("Skirt", 20)] {
            s.execute("type", &json!({"category":"wall","name":name,"layers":[{"function":"structure","thickness":width}]})).unwrap();
        }
        let facing =
            json!({"type":"Facing","points":[[500,0],[500,-450]],"height":3000,"location":"exterior-finish","takeoff_order":[1,4]});
        s.execute("wall", &facing).unwrap();
        let skirt = json!({"type":"Skirt","points":[[500,-200],[500,250]],"height":900,"location":"exterior-finish","takeoff_order":[2,1]});
        let id = s.execute("wall", &skirt).unwrap()["ids"][0].as_u64().unwrap();
        let check = |s: &Session, height: f64| {
            let q = s.model.quantities(step).unwrap();
            assert!((q.areas.net - 100. * (3000. - height)).abs() < 0.01);
            assert!((q.volume - 8000. * (3000. - height)).abs() < 0.01);
        };
        check(&s, 900.);
        s.execute("modify", &json!({"id":id,"height":1200})).unwrap();
        check(&s, 1200.);
        s.execute("undo", &json!({})).unwrap();
        check(&s, 900.);
    }

    #[test]
    fn ordered_step_takeoff_requires_exact_interior_alignment_and_one_group() {
        for (offset, group) in [(1, 1), (0, 2)] {
            let (mut s, [_, step, _]) = step_walls(false, offset, group);
            let q = s.model.quantities(step).unwrap();
            let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(step) else { panic!() };
            w.takeoff_order = None;
            s.model_mut().resolve();
            let ordinary = s.model.quantities(step).unwrap();
            assert_eq!(q.areas.net, ordinary.areas.net);
            assert_eq!(q.volume, ordinary.volume);
        }
    }

    #[test]
    fn ordered_corner_takeoff_does_not_guess_an_ambiguous_crossing() {
        let mut s = Session::new();
        s.execute("type", &json!({"category":"wall","name":"Panel","layers":[{"function":"structure","thickness":200}]})).unwrap();
        let [a, b] = [([[-1000, 0], [1000, 0]], 1), ([[0, -1000], [0, 1000]], 2)].map(|(points, order)| {
            let wall = s.execute("wall", &json!({"type":"Panel","points":points,"height":3000,"takeoff_order":[1,order]})).unwrap();
            s.model.guid(wall["ids"][0].as_u64().unwrap())
        });
        link_crossings(s.model_mut(), &BTreeSet::from([(1, [a, b]), (2, [b, a])]), &[]);
        assert!(s.model.wall(a).unwrap().contacts.is_empty());
        assert!(s.model.wall(b).unwrap().contacts.is_empty());
    }

    #[test]
    fn ordered_corner_takeoff_uses_a_strips_full_crossing_before_its_own_contacts() {
        let mut s = Session::new();
        for (name, width) in [("Narrow", 200), ("Broad", 400)] {
            s.execute("type", &json!({"category":"wall","name":name,"layers":[{"function":"structure","thickness":width}]})).unwrap();
        }
        let [strip, low, through, run] = [
            ("Narrow", [[-1000, 0], [1000, 0]], 100, 1),
            ("Narrow", [[20, -1200], [20, 1200]], 100, 2),
            ("Broad", [[0, -2000], [0, 2000]], 3000, 4),
            ("Broad", [[-3000, 0], [3000, 0]], 3000, 3),
        ]
        .map(|(name, points, height, order)| {
            let wall = s.execute("wall", &json!({"type":name,"points":points,"height":height,"takeoff_order":[1,order]})).unwrap();
            s.model.guid(wall["ids"][0].as_u64().unwrap())
        });
        link_crossings(s.model_mut(), &BTreeSet::from([(1, [through, run]), (2, [low, strip])]), &[(1, [strip, through, run])]);
        s.model_mut().resolve();
        s.model.check().unwrap();
        let id = s.model.elements.id(through).unwrap();
        assert_eq!(s.model.wall(strip).unwrap().contacts, [low]);
        assert_eq!(s.model.wall(through).unwrap().contacts, [strip]);
        let body = openarchistudio_core::walls::wall_operations(&s.model, id, None);
        assert!(!body.is_empty());
        let q = s.model.quantities(id).unwrap();
        assert_eq!(q.areas.net, 11_980_000.);
        assert_eq!(q.volume, 4_792_000_000.);
        assert_eq!(openarchistudio_core::walls::wall_operations(&s.model, id, None), body);

        // An explicit operation must keep using the finished, notched strip.
        if let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(strip) {
            w.contacts.clear();
            w.solid_cuts.push(low);
        }
        s.model_mut().resolve();
        s.model.check().unwrap();
        assert!((s.model.volume(id).unwrap() - 4_796_000_000.).abs() < 1.);
    }

    #[test]
    fn ordered_corner_takeoff_rejects_a_cycle_of_four_crossings() {
        let mut s = Session::new();
        s.execute("type", &json!({"category":"wall","name":"Panel","layers":[{"function":"structure","thickness":200}]})).unwrap();
        let [a, b, c, d] = [
            ([[-2000, 0], [2000, 0]], 1),
            ([[0, -2000], [0, 2000]], 2),
            ([[-2000, 1000], [2000, 1000]], 3),
            ([[1000, -2000], [1000, 2000]], 4),
        ]
        .map(|(points, order)| {
            let wall = s.execute("wall", &json!({"type":"Panel","points":points,"height":3000,"takeoff_order":[1,order]})).unwrap();
            s.model.guid(wall["ids"][0].as_u64().unwrap())
        });
        link_crossings(s.model_mut(), &BTreeSet::from([(1, [a, b]), (2, [b, c]), (3, [c, d]), (4, [d, a])]), &[]);
        for id in [a, b, c, d] {
            assert!(s.model.wall(id).unwrap().contacts.is_empty());
        }
    }

    #[test]
    fn ordered_corner_takeoff_preserves_the_outer_face_over_a_low_crossing() {
        let mut s = Session::new();
        for (name, width) in [("Narrow", 200), ("Broad", 400)] {
            s.execute("type", &json!({"category":"wall","name":name,"layers":[{"function":"structure","thickness":width}]})).unwrap();
        }
        let [strip, through, run] = [
            ("Narrow", [[-1000, 0], [1000, 0]], 100, 1),
            ("Broad", [[0, -2000], [0, 2000]], 3000, 3),
            ("Broad", [[-3000, 0], [3000, 0]], 3000, 2),
        ]
        .map(|(name, points, height, order)| {
            let wall = s.execute("wall", &json!({"type":name,"points":points,"height":height,"takeoff_order":[1,order]})).unwrap();
            s.model.guid(wall["ids"][0].as_u64().unwrap())
        });
        link_crossings(s.model_mut(), &BTreeSet::from([(1, [through, run])]), &[(1, [strip, through, run])]);
        s.model_mut().resolve();
        s.model.check().unwrap();
        let q = |id| s.model.quantities(s.model.elements.id(id).unwrap()).unwrap();
        assert_eq!(q(strip).volume, 40_000_000.);
        assert_eq!(q(through).areas.net, 11_980_000.);
        assert_eq!(q(through).volume, 4_792_000_000.);
        assert_eq!(q(run).areas.net, 16_800_000.);
        assert_eq!(q(run).volume, 6_688_000_000.);
    }

    #[test]
    fn ordered_corner_takeoff_needs_a_directed_crossing_and_keeps_the_tee_live() {
        let mut s = Session::new();
        s.execute("type", &json!({"category":"wall","name":"Panel","layers":[{"function":"structure","thickness":200}]})).unwrap();
        let [a, b] = [[[0, 0], [2000, 0]], [[0, -1000], [0, 1000]]].map(|points| {
            let wall =
                s.execute("wall", &json!({"type":"Panel","points":points,"height":3000,"takeoff_order":[1,points[0][1]+1001]})).unwrap();
            s.model.guid(wall["ids"][0].as_u64().unwrap())
        });
        let [left, right] = [a, b].map(|g| s.model.elements.id(g).unwrap());
        link_crossings(s.model_mut(), &BTreeSet::from([(2, [a, b])]), &[]);
        s.model_mut().resolve();
        assert_eq!(s.model.wall(a).unwrap().contacts, [b]);
        assert_eq!(s.model.volume(left), Some(1_140_000_000.));
        assert_eq!(s.model.volume(right), Some(1_200_000_000.));
        s.execute("modify", &json!({"id":right,"join":false})).unwrap();
        assert_eq!(s.model.volume(left), Some(1_200_000_000.));
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(s.model.volume(left), Some(1_140_000_000.));
    }

    fn profile_cap(offset: i32) -> (Session, Guid, Guid) {
        let mut s = Session::new();
        s.execute("material", &json!({"name":"Finish","color":"#887766"})).unwrap();
        let [base, cap] = [("Body", 0, 0, 2800, 200), ("Cap", 900, 100, 2700, 750)].map(|(name, z, x0, x1, depth)| {
            s.execute("material", &json!({"name":name,"building":{"finish":"Finish","priority":420,"foreground":1}})).unwrap();
            let layers = json!([{"function":"structure","thickness":depth,"material":name}]);
            s.execute("type", &json!({"category":"wall","name":name,"layers":layers})).unwrap();
            let y = if z == 0 { 0 } else { offset };
            let args = json!({"type":name,"points":[[x0,y],[x1,y]],"height":1000-z,"base_offset":z,
                "location":"exterior-finish","plan_profile":[[0,0],[1,0],[1,depth],[0,depth]],"exterior_edges":[1]});
            let id = s.execute("wall", &args).unwrap()["ids"][0].as_u64().unwrap();
            s.model.guid(id)
        });
        (s, base, cap)
    }

    #[test]
    fn ordered_profile_cap_measures_the_shared_finish_once_and_keeps_both_walls_live() {
        let (mut s, base, cap) = profile_cap(0);
        link_profile_caps(s.model_mut(), &BTreeSet::from([(base, cap)]), &BTreeSet::new());
        s.model_mut().resolve();
        s.model.check().unwrap();
        assert_eq!(s.model.wall(cap).unwrap().contacts, [base]);
        let [a, b] = [base, cap].map(|g| s.model.elements.id(g).unwrap());
        let check = |s: &Session, overlap: f64| {
            let q = s.model.quantities(b).unwrap();
            assert!((q.areas.net - 2600. * (100. - overlap)).abs() < 0.01);
            assert!((q.volume - 2600. * (750. * 100. - 200. * overlap)).abs() < 0.01);
            assert_eq!(s.model.guid(b), cap);
        };
        check(&s, 100.);
        s.execute("modify", &json!({"id":a,"height":950})).unwrap();
        check(&s, 50.);
        s.execute("material", &json!({"name":"Body","building":{"finish":"Finish","priority":419,"foreground":1}})).unwrap();
        check(&s, 0.);
        s.execute("undo", &json!({})).unwrap();
        check(&s, 50.);
        s.execute("undo", &json!({})).unwrap();
        check(&s, 100.);
        s.execute("redo", &json!({})).unwrap();
        check(&s, 50.);
    }

    #[test]
    fn ordered_profile_cap_requires_a_directed_pair_and_a_shared_finish_without_an_explicit_operation() {
        let (mut s, base, cap) = profile_cap(0);
        let pair = BTreeSet::from([(base, cap)]);
        link_profile_caps(s.model_mut(), &pair, &BTreeSet::from([base]));
        link_profile_caps(s.model_mut(), &pair, &BTreeSet::from([cap]));
        link_profile_caps(s.model_mut(), &BTreeSet::from([(cap, base)]), &BTreeSet::new());
        link_profile_caps(s.model_mut(), &BTreeSet::from([(cap, base), (base, cap)]), &BTreeSet::new());
        for g in [base, cap] {
            assert!(s.model.wall(g).unwrap().contacts.is_empty());
        }
        let (mut s, base, cap) = profile_cap(1);
        link_profile_caps(s.model_mut(), &BTreeSet::from([(base, cap)]), &BTreeSet::new());
        assert!(s.model.wall(cap).unwrap().contacts.is_empty());
    }

    #[test]
    fn ordered_corner_takeoff_ends_a_return_on_the_side_of_a_linked_through_run() {
        for reverse in [false, true] {
            let mut s = Session::new();
            s.execute("type", &json!({"category":"wall","name":"Panel","layers":[{"function":"structure","thickness":120}]})).unwrap();
            // A linked pair meets a shorter return one thickness in from its
            // lower end. A second return meets the opposite end at the node.
            let [owner, hidden, strip, cap] = [3, 2, 1, 4].map(|order| {
                let mut points = match order {
                    1 => [[0, 120], [1500, 120]],
                    4 => [[0, 900], [1500, 900]],
                    _ => [[0, 900], [0, 0]],
                };
                if reverse {
                    points.reverse();
                }
                // Both returns run below their reference line. With the cap
                // above it the outside corner would extend the run by 120.
                let side = if matches!(order, 1 | 4) != reverse { "exterior-finish" } else { "interior-finish" };
                let height = if order == 1 { 1800 } else { 2400 };
                let args = json!({"type":"Panel","points":points,"height":height,"location":side,"takeoff_order":[1,order]});
                let id = s.execute("wall", &args).unwrap()["ids"][0].as_u64().unwrap();
                s.model.guid(id)
            });
            let pair = BTreeSet::from([(owner, hidden)]);
            assert!(link_equal_runs(s.model_mut(), &pair, 2, owner, hidden));
            s.model_mut().resolve();
            s.model.check().unwrap();
            let [a, b, c, d] = [owner, hidden, strip, cap].map(|g| s.model.elements.id(g).unwrap());
            let check = |s: &Session| {
                for (id, length, height) in [(a, 900., 2400.), (b, 0., 2400.), (c, 1380., 1800.), (d, 1380., 2400.)] {
                    let q = s.model.quantities(id).unwrap();
                    assert!((q.areas.net - length * height).abs() < 0.01, "{id} area {}", q.areas.net);
                    assert!((q.volume - length * height * 120.).abs() < 0.01, "{id} volume {}", q.volume);
                }
            };
            check(&s);
            s.execute("modify", &json!({"id":b,"join":false})).unwrap();
            assert_eq!(s.model.volume(b), Some(900. * 2400. * 120.));
            s.execute("undo", &json!({})).unwrap();
            check(&s);
        }
    }

    #[test]
    fn ordered_corner_takeoff_links_equal_runs_only_with_unambiguous_junctions() {
        let (mut s, a, b) = runs(0.);
        let pair = BTreeSet::from([(b, a)]);
        assert!(!link_equal_runs(s.model_mut(), &pair, 1, b, a));
        assert!(!link_equal_runs(s.model_mut(), &pair, 2, a, b));
        assert!(!link_equal_runs(s.model_mut(), &BTreeSet::from([(a, b), (b, a)]), 2, b, a));
        assert!(link_equal_runs(s.model_mut(), &pair, 2, b, a));
        let [left, right] = [a, b].map(|g| s.model.elements.id(g).unwrap());
        s.model_mut().resolve();
        s.model.check().unwrap();
        assert_eq!(s.model.volume(left), Some(0.));
        assert_eq!(s.model.volume(right), Some(1_500_000_000.));
        s.execute("modify", &json!({"id":right,"height":2000})).unwrap();
        assert_eq!(s.model.volume(left), Some(500_000_000.));
        assert_eq!(s.model.volume(right), Some(1_000_000_000.));
        assert_eq!(s.model.guid(left), a);
        assert_eq!(s.model.guid(right), b);
    }

    #[test]
    fn ordered_corner_takeoff_does_not_merge_nearby_runs() {
        let (mut s, a, b) = runs(0.01);
        assert!(!link_equal_runs(s.model_mut(), &BTreeSet::from([(b, a)]), 2, b, a));
        for g in [a, b] {
            assert!(s.model.wall(g).unwrap().contacts.is_empty());
        }
    }

    #[test]
    fn a_trimmed_wall_stops_below_a_roof_of_a_higher_priority_without_growing() {
        use crate::rof::{Id, Records};
        use crate::{Progress, construct, identify};
        // The priority of the wall's skins, the wall's height, whether it stops below.
        for (skins, height, below) in [([300, 700], 5000, true), ([300, 760], 5000, false), ([300, 700], 2500, false)] {
            let key = |n| Id::from_be_bytes([n; 16]);
            let mut db = Records::default();
            db.ground();
            db.add(key(1), "wall", Vec::new());
            db.add(key(2), "roof", Vec::new());
            let mut link = vec![0; 91];
            link.extend([1; 16]);
            link.extend([2; 16]);
            db.add(key(3), "wall-trim", link);
            let progress = Progress::new();
            let mut project = Project::new(&db, &progress).unwrap();
            let s = &mut project.session;
            for (name, priority) in [("Lining", skins[0]), ("Block", skins[1]), ("Deck", 740), ("Sheet", 900)] {
                let building = openarchistudio_core::model::BuildingMaterial { priority, ..Default::default() };
                s.model_mut().materials.entry(name.into()).or_default().building = Some(building);
            }
            let layers = |list: &[(&str, &str, f64)]| {
                json!(list.iter().map(|(f, m, t)| json!({"function":f,"material":m,"thickness":t})).collect::<Vec<_>>())
            };
            let wall = layers(&[("finish", "Lining", 20.), ("structure", "Block", 200.)]);
            let roof = layers(&[("finish", "Sheet", 10.), ("structure", "Deck", 190.)]);
            construct(s, "type", &json!({"category":"wall","name":"Shed wall","layers":wall})).unwrap();
            construct(s, "type", &json!({"category":"roof","name":"Shed roof","layers":roof})).unwrap();
            let args = json!({"type":"Shed wall","points":[[0, 0], [4000, 0]],"height":height});
            let reply = construct(s, "wall", &args).unwrap();
            identify(s, &reply, key(1)).unwrap();
            let level = s.model.levels()[0].0;
            let ring = json!([[-500, -500], [4500, -500], [4500, 500], [-500, 500]]);
            let args = json!({"type":"Shed roof","level":level,"boundary":ring,"offset":3000,"slope":0});
            let reply = construct(s, "roof", &args).unwrap();
            identify(s, &reply, key(2)).unwrap();
            project.wall_trims().unwrap();
            let m = &project.session.model;
            let wall = m.wall(native_guid(key(1))).unwrap();
            assert_eq!((wall.attach_top, wall.trim_top), (Some(native_guid(key(2))), !below));
            let top = openarchistudio_core::walls::top_at(m, wall, 2000.);
            let expected = if below { 3000. } else { f64::from(height).min(3200.) };
            assert!((top - expected).abs() < 0.001, "{top}");
        }
    }
}
