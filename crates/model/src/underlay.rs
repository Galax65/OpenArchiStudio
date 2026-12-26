//! Underlays, as Archicad's Trace & Reference: another view drawn under (or over) the one on screen, in one colour, as its
//! own settings draw it (its view range, its graphics, its crop), never picked, only snapped to. Any plan, section or
//! elevation may show any other: a plan of the floor below, the plan in a section, an elevation in another. They are fitted
//! by the internal origin, and may be moved and turned about it; what a view shows under it is the view's own, saved with it
//! ([`Underlay`], each view's `underlay`). The desktop makes it away from the interface's thread, after the view itself.

use crate::geom::P2;
use crate::model::Element;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Key;
use crate::model::MAX_COORD;
use crate::model::Model;
use crate::render::Rgb;
use crate::render::View;
use crate::view3d::MAX_SIDE;
use serde::Deserialize;
use serde::Serialize;

/// A picture an underlay holds: a section's or an elevation's, in its colour, row by row red, green, blue and alpha.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The colour an underlay is drawn in until it is given another: an orange that reads on white and on a dark canvas.
pub const COLOR: [u8; 3] = [230, 126, 34];

/// How far an underlay's fills lie toward the paper: a light wash of its colour, so its lines read over them.
pub const WASH: f64 = 0.7;

/// What a view shows under it: another view (`view`, by GUID), in `color`, its fills or not, its annotation or not, behind
/// what the view draws or in `front` of it, moved by `offset` (mm, in the view's own axes: a plan's east and north, a
/// section's along and up) and turned by `angle` degrees counter-clockwise about where the internal origin falls in the
/// view. Kept while it is off (`on`), so a view turns it back on as it was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Underlay {
    pub view: Guid,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub on: bool,
    #[serde(default = "color", skip_serializing_if = "is_color")]
    pub color: [u8; 3],
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub fills: bool,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub hide_annotation: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub front: bool,
    #[serde(default, skip_serializing_if = "is_origin")]
    pub offset: P2,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub angle: f64,
}

fn yes() -> bool {
    true
}

fn is_yes(b: &bool) -> bool {
    *b
}

fn color() -> [u8; 3] {
    COLOR
}

fn is_color(c: &[u8; 3]) -> bool {
    *c == COLOR
}

fn is_origin(p: &P2) -> bool {
    *p == P2(0.0, 0.0)
}

fn is_zero(a: &f64) -> bool {
    *a == 0.0
}

impl Underlay {
    /// View `view` shown under another, as an underlay starts: on, in [`COLOR`], with its fills and without its annotation,
    /// behind, where the internal origin puts it.
    pub fn of(view: Guid) -> Underlay {
        Underlay { view, on: true, color: COLOR, fills: true, hide_annotation: true, front: false, offset: P2(0.0, 0.0), angle: 0.0 }
    }

    /// Where it is put back to by Reset Position: no offset, no turn.
    pub fn placed(&self) -> bool {
        is_origin(&self.offset) && self.angle == 0.0
    }

    /// Its colour, as the drawing takes it.
    pub fn rgb(&self) -> Rgb {
        Rgb(self.color[0], self.color[1], self.color[2])
    }

    /// Turned by `by` degrees counter-clockwise about `about` (the view's own coordinates): where its points went, they turn
    /// on with them.
    pub fn turned(&mut self, by: f64, about: P2) {
        let (sin, cos) = by.to_radians().sin_cos();
        let o = self.offset - about;
        self.offset = about + P2(o.0 * cos - o.1 * sin, o.0 * sin + o.1 * cos);
        self.angle = normal(self.angle + by);
    }
}

/// `a` degrees in (-180, 180], rounded to a millionth, so turning by and back comes home.
pub fn normal(a: f64) -> f64 {
    let a = (a + 180.0).rem_euclid(360.0) - 180.0;
    let a = if a <= -180.0 { a + 360.0 } else { a };
    (a * 1e6).round() / 1e6
}

/// What kind of view `id` is, as an underlay sees it: a plan (a level's own or a plan view), or a section or an elevation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plan,
    Section,
}

/// The kind of view `id` is, none for one that can't show an underlay or be one (a 3D view, a schedule, a sheet).
pub fn kind(m: &Model, id: impl Key) -> Option<Kind> {
    match m.elements.get(id)? {
        Element::Level(_) | Element::PlanView(_) => Some(Kind::Plan),
        Element::Section(_) | Element::Elevation(_) => Some(Kind::Section),
        _ => None,
    }
}

/// The underlay view `id` holds, on or off.
pub fn of(m: &Model, id: impl Key) -> Option<&Underlay> {
    of_element(m.elements.get(id)?)
}

/// The underlay element `e` holds, when it is a view that does.
pub fn of_element(e: &Element) -> Option<&Underlay> {
    match e {
        Element::Level(l) => l.underlay.as_ref(),
        Element::PlanView(v) => v.underlay.as_ref(),
        Element::Section(v) | Element::Elevation(v) => v.underlay.as_ref(),
        _ => None,
    }
}

/// The slot of view `e`'s underlay; none for an element that isn't a plan, a section or an elevation.
pub fn slot(e: &mut Element) -> Option<&mut Option<Underlay>> {
    match e {
        Element::Level(l) => Some(&mut l.underlay),
        Element::PlanView(v) => Some(&mut v.underlay),
        Element::Section(v) | Element::Elevation(v) => Some(&mut v.underlay),
        _ => None,
    }
}

/// The underlay view `id` shows now: on, of a view that is there and can be one, and not of itself. Deleting a view takes
/// the underlays of it off the views that showed it; one that names a view not there all the same (a file edited by hand)
/// shows none, and says so ([`missing`]).
pub fn shown(m: &Model, id: impl Key) -> Option<&Underlay> {
    let u = of(m, id).filter(|u| u.on)?;
    let me = m.elements.id(id)?;
    let source = m.elements.id(u.view).filter(|s| *s != me)?;
    kind(m, source)?;
    Some(u)
}

/// Whether view `id`'s underlay names a view that isn't there any more.
pub fn missing(m: &Model, id: impl Key) -> bool {
    of(m, id).is_some_and(|u| m.elements.id(u.view).is_none_or(|s| kind(m, s).is_none()))
}

/// What `id`'s underlay may be of: every plan, section and elevation but itself, by id.
pub fn candidates(m: &Model, id: impl Key) -> Vec<Id> {
    let me = m.elements.id(id);
    m.views().into_iter().filter(|v| Some(*v) != me && kind(m, *v).is_some()).collect()
}

/// The view an underlay of plan `id` starts with: the level below its own, else the one above.
pub fn default_source(m: &Model, id: impl Key) -> Option<Id> {
    let level = m.plan_level(id)?;
    let z = m.level(level)?.elevation;
    let mut levels: Vec<(Id, f64)> = m.lookup().levels().filter_map(|l| Some((l, m.level(l)?.elevation))).collect();
    levels.sort_by(|a, b| a.1.total_cmp(&b.1));
    let below = levels.iter().rev().find(|(l, e)| *l != level && *e < z);
    let above = levels.iter().find(|(l, e)| *l != level && *e >= z);
    below.or(above).map(|(l, _)| *l)
}

/// Where the internal origin falls in view `id`'s own coordinates: a plan's are the model's; a section's run along its line
/// from its start, and up from 0.
pub fn origin(m: &Model, id: impl Key) -> Option<P2> {
    match kind(m, id)? {
        Kind::Plan => Some(P2(0.0, 0.0)),
        Kind::Section => {
            let v = m.section(id)?;
            let u = (v.end - v.start).unit();
            Some(P2((P2(0.0, 0.0) - v.start).dot(u), 0.0))
        }
    }
}

fn rotate(p: P2, deg: f64) -> P2 {
    if deg == 0.0 {
        return p;
    }
    let (sin, cos) = deg.to_radians().sin_cos();
    P2(p.0 * cos - p.1 * sin, p.0 * sin + p.1 * cos)
}

/// A point of the underlay's view, in its own coordinates, where it falls in view `target`'s: the internal origins on each
/// other, then turned and moved as `u` says.
pub fn place(m: &Model, target: impl Key, u: &Underlay, p: P2) -> Option<P2> {
    let (from, to) = (origin(m, u.view)?, origin(m, target)?);
    Some(to + u.offset + rotate(p - from, u.angle))
}

/// The view through which the underlay's own view draws so that it falls where `view` (the target's) shows it: as large, as
/// near, turned by the target's turn and the underlay's.
pub fn source_view(m: &Model, target: impl Key, u: &Underlay, view: View) -> Option<View> {
    let (from, to) = (origin(m, u.view)?, origin(m, target)?);
    let c = P2(view.cx, view.cy);
    let cs = from + rotate(c - to - u.offset, -u.angle);
    Some(View { cx: cs.0, cy: cs.1, angle: view.angle + u.angle, ..view })
}

pub fn micron(p: P2) -> P2 {
    P2((p.0 * 1e3).round() / 1e3, (p.1 * 1e3).round() / 1e3)
}

/// Picture `p`, drawn square to its axes over a square centred on `view`, turned `turn` degrees counter-clockwise about its
/// middle and cut to `view`: each of the view's pixels takes the one it came from.
pub fn turned(p: &Picture, turn: f64, view: View) -> ((f32, f32), Picture) {
    let (w, h) = (view.width.min(MAX_SIDE), view.height.min(MAX_SIDE));
    let (sin, cos) = turn.to_radians().sin_cos();
    let (mid_v, mid_p) = ((f64::from(w) / 2.0, f64::from(h) / 2.0), (f64::from(p.width) / 2.0, f64::from(p.height) / 2.0));
    let mut rgba = vec![0u8; w as usize * h as usize * 4];
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (f64::from(x) + 0.5 - mid_v.0, f64::from(y) + 0.5 - mid_v.1);
            // The inverse of the turn on screen.
            let (sx, sy) = (dx * cos - dy * sin + mid_p.0, dx * sin + dy * cos + mid_p.1);
            if sx < 0.0 || sy < 0.0 || sx >= f64::from(p.width) || sy >= f64::from(p.height) {
                continue;
            }
            let from = (sy as usize * p.width as usize + sx as usize) * 4;
            let to = (y as usize * w as usize + x as usize) * 4;
            if let (Some(src), Some(dst)) = (p.rgba.get(from..from + 4), rgba.get_mut(to..to + 4)) {
                dst.copy_from_slice(src);
            }
        }
    }
    ((0.0, 0.0), Picture { width: w, height: h, rgba })
}

/// Why `u`, held by view `target`, can't be: a view that can't hold one, a view that isn't one to show, itself, a colour or a
/// place that isn't a number or lies out of reach.
pub fn check(m: &Model, target: Id, u: &Underlay) -> Result<(), String> {
    let name = m.view_name(target).unwrap_or_default().to_string();
    if !u.offset.is_finite() || u.offset.0.abs() > MAX_COORD || u.offset.1.abs() > MAX_COORD {
        return Err(format!("view `{name}`: its underlay's offset is out of reach (within {MAX_COORD} mm each way)"));
    }
    if !u.angle.is_finite() {
        return Err(format!("view `{name}`: its underlay's angle isn't a number"));
    }
    if let Some(source) = m.elements.id(u.view) {
        if source == target {
            return Err(format!("view `{name}` can't be its own underlay"));
        }
        if kind(m, source).is_none() {
            return Err(format!("view `{name}`: its underlay, {source}, isn't a plan, a section or an elevation"));
        }
    }
    Ok(())
}
