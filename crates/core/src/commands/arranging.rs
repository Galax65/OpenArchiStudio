//! Align and Distribute: a selection lined up on its outermost edge or its middle, or spread evenly between its ends.
//!
//! What goes as one (an element, a selection group, a model group) has one box, in the axes of the view it is seen in. Each is
//! then moved as `move` moves it, so walls keep their joins and carry what is in them.

use super::*;
use crate::drawing_plane::DrawingPlane;
use crate::drawing_plane::extent;

/// How many things one command lines up: each is a move of its own.
const MAX_UNITS: usize = 1000;
/// A shift shorter than this, mm, is rounding: the thing is where it goes.
const STILL: f64 = 1e-6;

#[derive(Clone, Copy)]
enum Arrangement {
    Left,
    Right,
    Top,
    Bottom,
    CenterHorizontally,
    CenterVertically,
    AlongX,
    AlongY,
    AlongXY,
}

impl Arrangement {
    fn read(c: &str, p: &Value) -> Result<Arrangement, String> {
        match (string(c, p, "align")?.as_deref(), string(c, p, "distribute")?.as_deref()) {
            (Some("left"), None) => Ok(Self::Left),
            (Some("right"), None) => Ok(Self::Right),
            (Some("top"), None) => Ok(Self::Top),
            (Some("bottom"), None) => Ok(Self::Bottom),
            (Some("center_horizontally"), None) => Ok(Self::CenterHorizontally),
            (Some("center_vertically"), None) => Ok(Self::CenterVertically),
            (None, Some("x")) => Ok(Self::AlongX),
            (None, Some("y")) => Ok(Self::AlongY),
            (None, Some("xy")) => Ok(Self::AlongXY),
            (Some(_), Some(_)) | (None, None) => Err(bad(c, "give one of `align` and `distribute`")),
            (Some(other), None) => {
                Err(bad(c, format!("`align` is left, right, top, bottom, center_horizontally or center_vertically, not `{other}`")))
            }
            (None, Some(other)) => Err(bad(c, format!("`distribute` is x, y or xy, not `{other}`"))),
        }
    }
}

/// A box on screen: its lower left and its upper right.
#[derive(Clone, Copy)]
struct Extent(P2, P2);

impl Extent {
    fn of(points: impl Iterator<Item = P2>) -> Option<Extent> {
        points
            .fold(None, |b: Option<Extent>, p| {
                let Extent(lo, hi) = b.unwrap_or(Extent(p, p));
                Some(Extent(P2(lo.0.min(p.0), lo.1.min(p.1)), P2(hi.0.max(p.0), hi.1.max(p.1))))
            })
            .filter(|b| b.0.is_finite() && b.1.is_finite())
    }

    fn middle(self) -> P2 {
        (self.0 + self.1) * 0.5
    }
}

/// The view's axes: where a model point is on screen, and which way a shift on screen goes in the view's drawing.
struct Screen {
    plane: Option<DrawingPlane>,
    sin: f64,
    cos: f64,
}

impl Screen {
    fn of(m: &Model, view: Option<Id>) -> Screen {
        let upright = view.is_some_and(|v| m.section_geometry(v).is_some());
        let angle = view.filter(|_| !upright).map_or(0.0, |v| crate::render::view_angle(m, v));
        // A quarter turn's cosine is not quite nought: what should stay in line would creep by it.
        let exact = |x: f64| if (x - x.round()).abs() < 1e-12 { x.round() } else { x };
        let (sin, cos) = angle.to_radians().sin_cos();
        Screen { plane: view.filter(|_| upright).and_then(|v| DrawingPlane::of(m, v)), sin: exact(sin), cos: exact(cos) }
    }

    /// A point of the view's drawing, as annotation has it.
    fn drawn(&self, p: P2) -> P2 {
        P2(p.0 * self.cos - p.1 * self.sin, p.0 * self.sin + p.1 * self.cos)
    }

    fn model(&self, p: [f64; 3]) -> P2 {
        self.drawn(self.plane.map_or(P2(p[0], p[1]), |plane| plane.project(p)))
    }

    fn back(&self, p: P2) -> P2 {
        P2(p.0 * self.cos + p.1 * self.sin, p.1 * self.cos - p.0 * self.sin)
    }

    /// Whether the axes of the model are the screen's, so that a box in the one is a box in the other.
    fn square(&self) -> bool {
        let along = |x: f64| x.abs() < 1e-9 || (x.abs() - 1.0).abs() < 1e-9;
        along(self.sin) && self.plane.is_none_or(|p| along(p.right[0]))
    }
}

/// The box of each of `ids` on `screen`; what has no place or no size to line up has none.
fn boxes(m: &Model, screen: &Screen, ids: &[Id]) -> BTreeMap<Id, Extent> {
    let mut out = BTreeMap::new();
    let mut solid = BTreeSet::new();
    for &id in ids {
        let Some(e) = m.elements.get(id) else { continue };
        let drawn: Vec<P2> = match e {
            Element::Text(n) => crate::render::note_box(m, n).to_vec(),
            Element::DetailLine(l) => l.curve.points(),
            Element::FilledRegion(r) => r.sketch.iter().flat_map(|s| s.curve.points()).collect(),
            Element::Annotation(a) => vec![a.at],
            Element::NorthArrow(n) => vec![n.at],
            Element::Grid(g) if screen.plane.is_none() => vec![g.start, g.end],
            _ => match extent(m, m.guid(id), e) {
                Some((outline, (bottom, top))) => {
                    let corners = outline.iter().flat_map(|p| [bottom, top].map(|z| screen.model([p.0, p.1, z])));
                    out.extend(Extent::of(corners).map(|b| (id, b)));
                    continue;
                }
                None => {
                    solid.insert(id);
                    continue;
                }
            },
        };
        out.extend(Extent::of(drawn.into_iter().map(|p| screen.drawn(p))).map(|b| (id, b)));
    }
    for (id, g) in crate::view3d::witness_geometry(m, &solid) {
        // An object standing askew is measured in its own axes: the box round its world box would be larger than it.
        let corners = match g.frame.filter(|_| !screen.square()) {
            Some(frame) => frame.corners(),
            None => std::array::from_fn(|k| std::array::from_fn(|i| g.bounds[(k >> i) & 1][i])),
        };
        out.extend(Extent::of(corners.into_iter().map(|p| screen.model(p))).map(|b| (id, b)));
    }
    out
}

/// What goes as one: the elements to move, those its box is round, and the box.
struct Unit {
    ids: Vec<Id>,
    seen: Vec<Id>,
    extent: Extent,
}

/// `ids` as the things to line up, and the elements with nothing to line up by. What another of them carries (a window in its
/// wall, a member of a model group) goes with it. `ungrouped` takes selection groups apart.
fn units(m: &Model, screen: &Screen, ids: &[Id], ungrouped: bool) -> (Vec<Unit>, Vec<Id>) {
    let all = if ungrouped { ids.to_vec() } else { m.selection_members(ids) };
    let guids: BTreeSet<Guid> = all.iter().map(|id| m.guid(*id)).collect();
    let mut carried: BTreeSet<Id> = hosted_openings(m, &guids).into_iter().collect();
    let (on_faces, on_sides) = face_hosted(m, &all);
    carried.extend(on_faces);
    carried.extend(on_sides);
    carried.extend(all.iter().flat_map(|id| crate::groups::members(m, *id)));
    let mut of: BTreeMap<Guid, Vec<Id>> = BTreeMap::new();
    for &id in all.iter().filter(|id| !carried.contains(id)) {
        let root = if ungrouped { None } else { m.selection_group(id) };
        of.entry(root.unwrap_or_else(|| m.guid(id))).or_default().push(id);
    }
    let seen = |ids: &[Id]| -> Vec<Id> {
        ids.iter()
            .flat_map(
                |&id| if matches!(m.elements.get(id), Some(Element::ModelGroup(_))) { crate::groups::members(m, id) } else { vec![id] },
            )
            .collect()
    };
    let every: Vec<Id> = of.values().flat_map(|ids| seen(ids)).collect();
    let found = boxes(m, screen, &every);
    let (mut made, mut skipped) = (Vec::new(), Vec::new());
    for mut ids in of.into_values() {
        ids.sort_unstable();
        let seen = seen(&ids);
        match Extent::of(seen.iter().filter_map(|id| found.get(id)).flat_map(|b| [b.0, b.1])) {
            Some(extent) => made.push(Unit { ids, seen, extent }),
            None => skipped.extend(ids),
        }
    }
    // Keep the order of connected moves independent of randomly assigned group and element GUIDs.
    made.sort_unstable_by_key(|unit| unit.ids[0]);
    skipped.sort_unstable();
    (made, skipped)
}

/// Where each of `units` goes: what of its box is brought where, by axis.
fn targets(how: Arrangement, units: &[Unit]) -> Vec<P2> {
    let Some(Extent(lo, hi)) = Extent::of(units.iter().flat_map(|u| [u.extent.0, u.extent.1])) else { return Vec::new() };
    let mid = (lo + hi) * 0.5;
    let along: fn(P2) -> f64 = match how {
        Arrangement::AlongX => |p| p.0,
        Arrangement::AlongY => |p| p.1,
        // From the top left to the bottom right.
        Arrangement::AlongXY => |p| p.0 - p.1,
        Arrangement::Left | Arrangement::Bottom => return vec![lo; units.len()],
        Arrangement::Right | Arrangement::Top => return vec![hi; units.len()],
        Arrangement::CenterHorizontally | Arrangement::CenterVertically => return vec![mid; units.len()],
    };
    let centres: Vec<P2> = units.iter().map(|u| u.extent.middle()).collect();
    let mut order: Vec<usize> = (0..units.len()).collect();
    // On a rising 45° line every centre has the same x - y. Break ties left to right,
    // then top to bottom, leaving coincident centres in element order.
    order.sort_by(|&a, &b| {
        let (a, b) = (centres[a], centres[b]);
        along(a).total_cmp(&along(b)).then_with(|| a.0.total_cmp(&b.0)).then_with(|| b.1.total_cmp(&a.1))
    });
    let (Some(&first), Some(&last)) = (order.first(), order.last()) else { return Vec::new() };
    let mut out = centres.clone();
    let inner = order.len().saturating_sub(1);
    for (place, &k) in order.iter().enumerate().take(inner).skip(1) {
        out[k] = centres[first] + (centres[last] - centres[first]) * (place as f64 / inner as f64);
    }
    out
}

/// How far a thing with box `b` is from `target` on screen.
fn shift(how: Arrangement, b: Extent, target: P2) -> P2 {
    let (low, high, middle) = (target - b.0, target - b.1, target - b.middle());
    match how {
        Arrangement::Left => P2(low.0, 0.0),
        Arrangement::Bottom => P2(0.0, low.1),
        Arrangement::Right => P2(high.0, 0.0),
        Arrangement::Top => P2(0.0, high.1),
        Arrangement::CenterHorizontally | Arrangement::AlongY => P2(0.0, middle.1),
        Arrangement::CenterVertically | Arrangement::AlongX => P2(middle.0, 0.0),
        Arrangement::AlongXY => middle,
    }
}

pub(super) fn arrange(s: &mut Session, p: &Value) -> R {
    let c = "arrange";
    only(c, p, &["ids", "align", "distribute", "view", "ungrouped"])?;
    let how = Arrangement::read(c, p)?;
    let ids = ids_param(c, &s.model, p)?;
    let ungrouped = flag(c, p, "ungrouped")?;
    let view = if absent(p.get("view")) { None } else { Some(view_param(c, &s.model, p, false)?) };
    let upright = view.filter(|v| s.model.section_geometry(*v).is_some());
    if let Some(v) = view
        && upright.is_none()
        && s.model.plan_level(v).is_none()
    {
        return Err(bad(c, "`view` is a plan, a section or an elevation"));
    }
    let screen = Screen::of(&s.model, view);
    let (units, skipped) = units(&s.model, &screen, &ids, ungrouped);
    if units.len() < 2 {
        return Err(bad(c, "`ids` needs at least two elements or groups with a place and a size in the view"));
    }
    if units.len() > MAX_UNITS {
        return Err(bad(c, format!("{} elements and groups are more than the {MAX_UNITS} that go at once", units.len())));
    }
    let targets = targets(how, &units);
    let before = s.model.clone();
    let mut moved: Vec<Id> = Vec::new();
    for (unit, target) in units.iter().zip(targets) {
        // A wall moved before it may have stretched this one to keep their joint: it is measured as it now stands.
        let stands = unit.seen.iter().all(|id| before.elements.get(*id) == s.model.elements.get(*id));
        let extent = if stands {
            unit.extent
        } else {
            let now = boxes(&s.model, &screen, &unit.seen);
            Extent::of(now.values().flat_map(|b| [b.0, b.1])).unwrap_or(unit.extent)
        };
        let by = screen.back(shift(how, extent, target));
        if by.length() <= STILL {
            continue;
        }
        match upright {
            Some(view) => {
                move_in_view(s, view, &unit.ids, by)?;
            }
            None => {
                stay_in_walls(c, &s.model, &unit.ids, by)?;
                let taken = crate::groups::with_members(&s.model, &unit.ids);
                relocate(c, s, &taken, &Motion { map: &|q| micron(q + by), slide: Some(by), mirror: false }, None)?;
            }
        }
        moved.extend(&unit.ids);
    }
    moved.sort_unstable();
    Ok(json!({"moved": moved, "skipped": skipped}))
}

/// A door or a window slides along its wall and no other way.
fn stay_in_walls(c: &str, m: &Model, ids: &[Id], by: P2) -> Result<(), String> {
    for id in ids {
        if let Some(e @ (Element::Door(o) | Element::Window(o))) = m.elements.get(*id)
            && let Some(w) = m.wall(o.host)
            && !m.elements.id(o.host).is_some_and(|host| ids.contains(&host))
            && by.cross((w.end - w.start).unit()).abs() > TOL
        {
            return Err(bad(c, format!("{} {id} only slides along its host wall; arrange the walls instead", e.category())));
        }
    }
    Ok(())
}
