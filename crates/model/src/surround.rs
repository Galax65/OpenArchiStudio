//! What goes round a door's or a window's opening in a wall of layers: the layers that turn into its jambs, from outside and from
//! inside, and the lintel over it. Asked for in OpenArchiStudio#9; Archicad's Wall Closure turns a composite's skins at the jambs.
//!
//! The sills are solids of their own, standing in a recess of the wall ([`sills`]).
//!
//! The opening keeps its size, and so does the wall's body: what changes is which layer each part of it belongs to. The core steps
//! back by what turns in front of it, so the hole in the masonry is the larger by the returns. [`around`] works it out once, as
//! upright boxes along the wall; [`crate::walls::run_on`] gives a wall's layers with them at every height, which the plan, the
//! sections and the 3D view all draw. Straight, upright walls and rectangular openings only; any other is left as it is.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::geom::{self, P2};
use crate::model::{Element, Function, Id, Layer, MAX_COORD, Model, Opening, Wall};
use crate::object::Piece;
use crate::view3d::{P3, level_outlines};
use crate::walls;

/// The most layers of a wall a surround turns, from one side.
pub const MOST_TURNED: usize = 64;

/// How near a jamb the frame is looked for, mm.
const JAMB: f64 = 40.0;
/// How far past a wall's faces what cuts through it goes, mm.
const PAST: f64 = 10.0;
/// What is too thin to draw, mm.
const LEAST: f64 = 0.01;

mod quantities;
pub use quantities::{Body, Part, body};

/// A project's opening surround, by name in `types.opening_surround`. Nothing set turns nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Surround {
    /// The layers turned from the wall's exterior side.
    #[serde(default, skip_serializing_if = "Turned::is_none")]
    pub outside: Turned,
    /// The layers turned from its interior side.
    #[serde(default, skip_serializing_if = "Turned::is_none")]
    pub inside: Turned,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lintel: Option<Lintel>,
    /// Whether the layers turn under the head as they do into the jambs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub head: bool,
    /// Omit the two sides independently of horizontal returns.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub omit_jambs: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sill_return: bool,
    /// Whether the size of the door or the window is the masonry's hole, and what turns into it leaves the door or the window the
    /// smaller; else the opening keeps its size and the hole is the larger.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed_hole: bool,
    /// The sill outside, from the frame out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outer_sill: Option<Sill>,
    /// The sill board inside, from the frame in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner_sill: Option<Sill>,
}

/// The layers turned into the jambs from one of a wall's faces.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turned {
    /// How many, from the face in; the core never turns, however many are asked for.
    #[serde(default)]
    pub layers: usize,
    /// How thick each is in the return, from the face in, mm; none given, as thick as it is in the wall.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thicknesses: Vec<Option<f64>>,
    /// How far in from the face they go, mm; none, as far as the door's or the window's frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
}

impl Turned {
    pub fn is_none(&self) -> bool {
        *self == Turned::default()
    }
}

/// The lintel over an opening, in the wall's core.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lintel {
    #[serde(default)]
    pub material: String,
    pub height: f64,
    /// How far past the masonry's hole it goes each side, mm.
    pub bearing: f64,
    /// How deep it is, mm, from the core's inner face out; none, as deep as the core.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
}

/// A sill under an opening, its top at the opening's bottom by the frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sill {
    #[serde(default)]
    pub material: String,
    pub thickness: f64,
    /// How far past the wall's face it goes, mm.
    #[serde(default)]
    pub overhang: f64,
    /// How far past each jamb it goes, into the wall, mm.
    #[serde(default)]
    pub sides: f64,
    /// How far it drops away from the frame, mm in each 100.
    #[serde(default)]
    pub slope: f64,
}

/// The surround every door or window of a type has, unless its own says otherwise ([`Opening::surround`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurroundOf {
    /// `door` or `window`.
    pub category: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    pub variant: String,
    pub surround: String,
}

/// What of a wall belongs to one layer round an opening: a box, `s` along the wall's axis, `off` to its left and `z` up.
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    /// The layer's place in the wall's type, or past them a lintel's ([`layers`]).
    pub layer: usize,
    pub s: [f64; 2],
    pub off: [f64; 2],
    pub z: [f64; 2],
    /// How thick the layer is where it is turned across the wall; none for a lintel, which runs along it.
    pub turned: Option<f64>,
}

/// Whether surround `t` can be: its numbers usable, its lintel's material one of the library's.
pub fn check_type(m: &Model, name: &str, t: &Surround) -> Result<(), String> {
    let who = format!("opening surround `{name}`");
    let size = |what: &str, v: f64, least: f64| {
        if v.is_finite() && (least..=MAX_COORD).contains(&v) { Ok(()) } else { Err(format!("{who}: {what} {v} mm isn't a usable size")) }
    };
    for (side, turned) in [("outside", &t.outside), ("inside", &t.inside)] {
        if turned.layers.max(turned.thicknesses.len()) > MOST_TURNED {
            return Err(format!("{who}: {side} turns {MOST_TURNED} layers at most"));
        }
        for x in turned.thicknesses.iter().flatten() {
            size(&format!("{side} thickness"), *x, 0.0)?;
        }
        if let Some(d) = turned.depth {
            size(&format!("{side} depth"), d, 0.0)?;
        }
    }
    let known = |material: &str| {
        if material.is_empty() || m.materials.contains_key(material) {
            return Ok(());
        }
        Err(format!("{who}: material `{material}` isn't in the library; add it with `material`"))
    };
    for (side, s) in [("outer", &t.outer_sill), ("inner", &t.inner_sill)] {
        let Some(s) = s else { continue };
        size(&format!("{side} sill thickness"), s.thickness, 1.0)?;
        size(&format!("{side} sill overhang"), s.overhang, 0.0)?;
        size(&format!("{side} sill sides"), s.sides, 0.0)?;
        if !(0.0..=100.0).contains(&s.slope) {
            return Err(format!("{who}: {side} sill slope {} is from 0 to 100 mm in each 100", s.slope));
        }
        known(&s.material)?;
    }
    let Some(l) = &t.lintel else { return Ok(()) };
    size("lintel height", l.height, 1.0)?;
    size("lintel bearing", l.bearing, 0.0)?;
    if let Some(d) = l.depth {
        size("lintel depth", d, 1.0)?;
    }
    known(&l.material)
}

/// Whether the project's surrounds can be, and what each is given to.
pub fn check(m: &Model) -> Result<(), String> {
    for (n, t) in &m.types.opening_surround {
        check_type(m, n, t)?;
    }
    let mut seen = std::collections::BTreeSet::new();
    for of in &m.types.surround_of {
        let who = format!("{} type `{}`", of.category, of.variant);
        if !matches!(of.category.as_str(), "door" | "window") || !stands(m, of) {
            return Err(format!("{who} has an opening surround but doesn't exist"));
        }
        if !m.types.opening_surround.contains_key(&of.surround) {
            return Err(format!("{who}: there's no opening surround `{}`", of.surround));
        }
        if !seen.insert((&of.category, &of.object, &of.variant)) {
            return Err(format!("{who} has two opening surrounds"));
        }
    }
    Ok(())
}

/// The name of the surround door or window `e` has: its own, else its type's. An empty name of its own is none.
pub fn name_of<'a>(m: &'a Model, e: &'a Element) -> Option<&'a str> {
    let (Element::Door(o) | Element::Window(o)) = e else { return None };
    name_as(m, e.category(), o)
}

fn name_as<'a>(m: &'a Model, category: &str, o: &'a Opening) -> Option<&'a str> {
    match &o.surround {
        Some(own) => Some(own.as_str()).filter(|n| !n.is_empty()),
        None => of_type(m, category, o.object.as_deref(), &o.type_name),
    }
}

/// How much smaller than its size what turns into its hole leaves `o`, a door or a window by `category`: across, and up. None
/// unless its surround fixes the hole. `square` is whether its object cuts a rectangle.
pub(crate) fn shrink(m: &Model, category: &str, o: &Opening, square: impl FnOnce() -> bool) -> Option<[f64; 2]> {
    if m.types.opening_surround.values().all(|s| !s.fixed_hole) {
        return None;
    }
    let s = name_as(m, category, o).and_then(|n| m.types.opening_surround.get(n)).filter(|s| s.fixed_hole)?;
    let w = m.wall(o.host).filter(|w| takes(m, w))?;
    let [outer, inner] = sides(m.type_layers("wall", &w.type_name), s);
    let wide = total(&outer).max(total(&inner));
    let across = if s.omit_jambs { 0.0 } else { 2.0 * wide };
    let up = (u8::from(s.head) + u8::from(s.sill_return)) as f64 * wide;
    (wide > LEAST && square()).then_some([across, up])
}

/// Lift the frame from the rough sill when the given height includes a bottom return.
/// Resolve the host occurrence for types whose names exist in both catalogs.
pub(crate) fn lift(m: &Model, o: &Opening) -> f64 {
    if !m.types.opening_surround.values().any(|s| s.fixed_hole && s.sill_return) {
        return 0.0;
    }
    let category = if let Some(f) = o.object.as_ref().and_then(|n| m.objects.get(n)) {
        if f.category == crate::object::Category::Door { "door" } else { "window" }
    } else if !m.types.door.contains_key(&o.type_name) {
        "window"
    } else if !m.types.window.contains_key(&o.type_name) {
        "door"
    } else {
        m.lookup()
            .referrers(&o.host)
            .filter_map(|id| m.elements.get(id))
            .find_map(|e| match e {
                Element::Door(x) | Element::Window(x) if std::ptr::eq(x, o) || x == o => Some(e.category()),
                _ => None,
            })
            .unwrap_or("window")
    };
    let Some(s) = name_as(m, category, o).and_then(|n| m.types.opening_surround.get(n)).filter(|s| s.fixed_hole && s.sill_return) else {
        return 0.0;
    };
    let Some([across, up]) = shrink(m, category, o, || true) else { return 0.0 };
    let fits = if o.object.is_some() {
        m.fitted(o).is_some()
    } else {
        let types = if category == "door" { &m.types.door } else { &m.types.window };
        types.get(&o.type_name).is_some_and(|t| t.width - across >= 1.0 && t.height - up >= 1.0)
    };
    if fits { up / if s.head { 2.0 } else { 1.0 } } else { 0.0 }
}

/// The name of the surround a type of doors or windows is given.
pub fn of_type<'a>(m: &'a Model, category: &str, object: Option<&str>, variant: &str) -> Option<&'a str> {
    let is = |x: &&SurroundOf| x.category == category && x.object.as_deref() == object && x.variant == variant;
    m.types.surround_of.iter().find(is).map(|x| x.surround.as_str())
}

/// Whether what a surround is given to is still there.
pub(crate) fn stands(m: &Model, of: &SurroundOf) -> bool {
    match &of.object {
        Some(o) => m.objects.get(o).is_some_and(|o| o.types.contains_key(&of.variant)),
        None if of.category == "door" => m.types.door.contains_key(&of.variant),
        None => m.types.window.contains_key(&of.variant),
    }
}

/// Whether wall `w` can have surrounds: straight and upright, of layers, nothing else shaping it.
fn takes(m: &Model, w: &Wall) -> bool {
    !m.types.opening_surround.is_empty()
        && w.arc == 0.0
        && w.slant == 0.0
        && w.profile.is_empty()
        && w.plan_profile.is_empty()
        && w.panel_of.is_none()
        && w.solid_cuts.is_empty()
        && m.wall_framing(w).is_none()
        && crate::curtain::pattern(m, w).is_none()
        && m.types.wall.get(&w.type_name).is_some_and(|t| t.wall_section.is_none() && !t.layers.is_empty())
}

/// The wall's own hole for `e`, from where to where along it and up: none where it isn't a rectangle.
fn rectangle(m: &Model, w: &Wall, e: &Element, o: &Opening) -> Option<walls::Hole> {
    let hole = walls::hole(m, w, e, o)?;
    let voids = m.opening_voids(e);
    if voids.is_empty() {
        return Some(hole);
    }
    let axis = w.axis();
    let [lo, hi] = square(voids.iter().flatten().flatten().map(|p| [axis.project(P2(p[0], p[1])).0, p[2]]))?;
    Some(walls::Hole { s0: lo[0], s1: hi[0], bottom: lo[1], top: hi[1] })
}

/// The rectangle whose corners and sides `points` are all on, from its lowest to its highest; none where they make another shape.
pub(crate) fn square(points: impl Iterator<Item = [f64; 2]>) -> Option<[[f64; 2]; 2]> {
    let points: Vec<[f64; 2]> = points.collect();
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for p in &points {
        for k in 0..2 {
            (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
        }
    }
    let on = |p: &[f64; 2]| (0..2).all(|k| (p[k] - lo[k]).min(hi[k] - p[k]) < 0.5);
    (!points.is_empty() && points.iter().all(on)).then_some([lo, hi])
}

/// Where the frame of door or window `e` stands across its wall, from its inner to its outer side, mm to the left of the wall's
/// axis: what its object has at a jamb, half way up, within the wall. None without a wall; with nothing there, the wall's middle.
pub fn frame(m: &Model, e: &Element) -> Option<[f64; 2]> {
    let (Element::Door(o) | Element::Window(o)) = e else { return None };
    let w = m.wall(o.host)?;
    let hole = walls::hole(m, w, e, o)?;
    let (ext, int) = walls::faces(m, w);
    let (axis, z) = (w.axis(), (hole.bottom + hole.top) / 2.0);
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for piece in m.opening_pieces(e).iter().filter(|p| p.bottom < z && z < p.top) {
        for ring in level_outlines(&piece.tris, z) {
            let ring: Vec<P2> = ring.into_iter().map(|q| axis.project(q)).map(|(s, off)| P2(s, off)).collect();
            for [a, b] in [[hole.s0 - 1.0, hole.s0 + JAMB], [hole.s1 - JAMB, hole.s1 + 1.0]] {
                let near = geom::clip(&geom::clip(&ring, |q| q.0 - a), |q| b - q.0);
                let within = geom::clip(&geom::clip(&near, |q| q.1 - int), |q| ext - q.1);
                for q in within {
                    (lo, hi) = (lo.min(q.1), hi.max(q.1));
                }
            }
        }
    }
    let middle = ((ext + int) / 2.0 + o.frame_offset).clamp(int, ext);
    Some(if hi - lo > LEAST { [lo, hi] } else { [middle, middle] })
}

/// The layers of one side that turn: each its place, and how thick it is in the return.
fn returns(layers: &[Layer], order: impl Iterator<Item = usize>, turned: &Turned) -> Vec<(usize, f64)> {
    order
        .take_while(|k| layers.get(*k).is_some_and(|l| l.function != Function::Structure))
        .take(turned.layers.min(layers.len().saturating_sub(1)))
        .enumerate()
        .filter_map(|(i, k)| Some((k, turned.thicknesses.get(i).copied().flatten().unwrap_or(layers.get(k)?.thickness))))
        .collect()
}

/// The layers that turn from outside and from inside. Without a core no layer turns from both.
fn sides(layers: &[Layer], s: &Surround) -> [Vec<(usize, f64)>; 2] {
    let n = layers.len();
    let outer = returns(layers, 0..n, &s.outside);
    let inner = returns(layers, (0..n).rev(), &s.inside).into_iter().filter(|(k, _)| !outer.iter().any(|(o, _)| o == k)).collect();
    [outer, inner]
}

fn total(returns: &[(usize, f64)]) -> f64 {
    returns.iter().map(|(_, t)| t).sum()
}

/// The core of a wall of `layers`, as places in `bounds`: its structure, else all that is no finish, else all of it.
fn core(layers: &[Layer], bounds: &[f64]) -> Option<[f64; 2]> {
    let span = |is: &dyn Fn(&Layer) -> bool| {
        let (a, b) = (layers.iter().position(is)?, layers.iter().rposition(is)?);
        Some([*bounds.get(b + 1)?, *bounds.get(a)?])
    };
    span(&|l| l.function == Function::Structure).or_else(|| span(&|l| l.function != Function::Finish)).or_else(|| span(&|_| true))
}

/// What the surrounds of wall `id`'s doors and windows make of it, opening by opening, and the materials of their lintels, each
/// once.
fn found(m: &Model, id: Id) -> (Vec<Patch>, Vec<&str>) {
    let (mut out, mut lintels) = (Vec::new(), Vec::new());
    let Some(w) = m.wall(id).filter(|w| takes(m, w)) else { return (out, lintels) };
    let (layers, guid, bounds) = (m.type_layers("wall", &w.type_name), m.guid(id), walls::boundaries(m, w));
    for e in m.lookup().referrers(&guid).filter_map(|k| m.elements.get(k)) {
        let (Element::Door(o) | Element::Window(o)) = e else { continue };
        let Some(s) = name_of(m, e).filter(|_| o.host == guid).and_then(|n| m.types.opening_surround.get(n)) else { continue };
        let Some(hole) = rectangle(m, w, e, o) else { continue };
        let (turned, [wide, thin]) = jambs(m, (w, e), (layers, &bounds), s, &hole).unwrap_or_default();
        let Some((l, [lo, hi])) = s.lintel.as_ref().zip(core(layers, &bounds)) else {
            out.extend(turned);
            continue;
        };
        let of = lintels.iter().position(|x| *x == l.material.as_str()).unwrap_or_else(|| {
            lintels.push(l.material.as_str());
            lintels.len() - 1
        });
        // It lies on the thinner of the returns under it, and the thicker is cut into it, as into the core at the jambs.
        let (past, foot) = (if s.omit_jambs { 0.0 } else { wide } + l.bearing, hole.top + if s.head { thin } else { 0.0 });
        out.push(Patch {
            layer: layers.len() + of,
            s: [hole.s0 - past, hole.s1 + past],
            off: [lo, l.depth.map_or(hi, |d| (lo + d).min(bounds.first().copied().unwrap_or(hi)))],
            z: [foot, foot + l.height],
            turned: None,
        });
        out.extend(turned);
    }
    (out, lintels)
}

/// The parts of wall `id` its openings' surrounds give to one layer or another; none where no opening has one.
pub fn around(m: &Model, id: Id) -> Vec<Patch> {
    found(m, id).0
}

/// Wall `id`'s layers as [`Patch::layer`] counts them: its type's, and after them one for each material its lintels are of.
pub fn layers(m: &Model, id: Id) -> Cow<'_, [Layer]> {
    let Some(w) = m.wall(id) else { return Cow::Borrowed(&[]) };
    let own = m.type_layers("wall", &w.type_name);
    let (_, lintels) = found(m, id);
    if lintels.is_empty() {
        return Cow::Borrowed(own);
    }
    let thickness = core(own, &walls::boundaries(m, w)).map_or(0.0, |[a, b]| b - a);
    let lintel = |material: &str| Layer { function: Function::Structure, material: material.into(), thickness, ..Layer::default() };
    Cow::Owned(own.iter().cloned().chain(lintels.into_iter().map(lintel)).collect())
}

/// The layers turned into both jambs of `hole`, and under its head; and how far the core steps back from it, at the thicker of its
/// returns and at the thinner.
fn jambs(
    m: &Model,
    (w, e): (&Wall, &Element),
    (layers, bounds): (&[Layer], &[f64]),
    s: &Surround,
    hole: &walls::Hole,
) -> Option<(Vec<Patch>, [f64; 2])> {
    let [outer, inner] = sides(layers, s);
    if outer.is_empty() && inner.is_empty() {
        return None;
    }
    let (ext, int) = walls::faces(m, w);
    let [lo, hi] = frame(m, e)?;
    let (wide_out, wide_in) = (total(&outer), total(&inner));
    // How far in each goes, as where it stops. Behind the frame the thinner of the two goes on to the other, so that neither a
    // rib of the core nor a gap is left there.
    let mut stop_out = s.outside.depth.map_or(hi, |d| (ext - d).max(int));
    let mut stop_in = s.inside.depth.map_or(lo, |d| (int + d).min(ext));
    if !outer.is_empty() && !inner.is_empty() {
        if wide_in <= wide_out && s.inside.depth.is_none() {
            stop_in = stop_out;
        } else if wide_in > wide_out && s.outside.depth.is_none() {
            stop_out = stop_in;
        }
        stop_in = stop_in.min(stop_out);
    }
    let mut out = Vec::new();
    for (side, stop) in [(&outer, stop_out), (&inner, stop_in)] {
        let outside = std::ptr::eq(side, &outer);
        let mut past = 0.0;
        for &(k, thick) in side {
            // From the layer's outer side, its own band, to where it stops: an L with the band.
            let (Some(&a), Some(&b)) = (bounds.get(k), bounds.get(k + 1)) else { continue };
            let off = if outside { [stop, a] } else { [b, stop] };
            let along = [past, past + thick];
            past += thick;
            if thick <= LEAST || off[1] - off[0] <= LEAST {
                continue;
            }
            // Round the head each goes up as far as the one within it, and over both jambs.
            let top = hole.top + if s.head { along[0] } else { 0.0 };
            let bottom = hole.bottom - if s.sill_return { along[0] } else { 0.0 };
            if !s.omit_jambs {
                for s in [[hole.s0 - along[1], hole.s0 - along[0]], [hole.s1 + along[0], hole.s1 + along[1]]] {
                    out.push(Patch { layer: k, s, off, z: [bottom, top], turned: Some(thick) });
                }
            }
            let extra = if s.omit_jambs { 0.0 } else { along[1] };
            let over = [hole.s0 - extra, hole.s1 + extra];
            if s.sill_return {
                out.push(Patch { layer: k, s: over, off, z: [bottom - thick, bottom], turned: Some(thick) });
            }
            if s.head {
                out.push(Patch { layer: k, s: over, off, z: [top, top + thick], turned: Some(thick) });
            }
        }
    }
    Some((out, [wide_out.max(wide_in), wide_out.min(wide_in)]))
}

/// A sill where it stands: along the wall, and across it from the frame to its edge, mm to the left of the wall's axis.
struct Placed<'a> {
    sill: &'a Sill,
    s: [f64; 2],
    frame: f64,
    edge: f64,
    /// The opening's bottom, its top by the frame.
    z: f64,
}

impl Placed<'_> {
    /// Its solid, or with `edge` and `s` of their own a part of it, `flat` up to the opening's bottom.
    fn solid(&self, w: &Wall, s: [f64; 2], edge: f64, flat: bool) -> Vec<[P3; 3]> {
        let axis = w.axis();
        let ring = |under: f64, sloped: bool| {
            [(s[0], self.frame), (s[1], self.frame), (s[1], edge), (s[0], edge)]
                .map(|(s, off)| {
                    let (q, drop) = (axis.at(s, off), if sloped { (off - self.frame).abs() * self.sill.slope / 100.0 } else { 0.0 });
                    [q.0, q.1, self.z - drop - under]
                })
                .to_vec()
        };
        walls::slant::closed(ring(self.sill.thickness, true), ring(0.0, !flat))
    }
}

/// The sills of door or window `e`, and its hole, in a wall that takes its surround.
fn placed<'a>(m: &'a Model, e: &'a Element) -> Option<(&'a Wall, walls::Hole, Vec<Placed<'a>>)> {
    if m.types.opening_surround.values().all(|s| s.outer_sill.is_none() && s.inner_sill.is_none()) {
        return None;
    }
    let (Element::Door(o) | Element::Window(o)) = e else { return None };
    let s = name_of(m, e).and_then(|n| m.types.opening_surround.get(n))?;
    let w = m.wall(o.host).filter(|w| takes(m, w))?;
    let hole = rectangle(m, w, e, o)?;
    let (ext, int) = walls::faces(m, w);
    let [frame, _] = frame(m, e)?;
    let one = |sill: &'a Option<Sill>, face: f64, out: f64| {
        let sill = sill.as_ref()?;
        let edge = face + out * sill.overhang;
        let s = [hole.s0 - sill.sides, hole.s1 + sill.sides];
        ((edge - frame).abs() > LEAST).then_some(Placed { sill, s, frame, edge, z: hole.bottom })
    };
    let all: Vec<_> = [one(&s.outer_sill, ext, 1.0), one(&s.inner_sill, int, -1.0)].into_iter().flatten().collect();
    (!all.is_empty()).then_some((w, hole, all))
}

/// The sills of door or window `e` where they stand: the outer one from the frame's inner side out, the inner one from there in.
pub fn sills(m: &Model, e: &Element) -> Vec<Piece> {
    let Some((w, _, all)) = placed(m, e) else { return Vec::new() };
    let axis = w.axis();
    let made = all.iter().map(|p| {
        let outline = [(p.s[0], p.frame), (p.s[1], p.frame), (p.s[1], p.edge), (p.s[0], p.edge)].map(|(s, off)| axis.at(s, off));
        let drop = (p.edge - p.frame).abs() * p.sill.slope / 100.0;
        let mut outline = outline.to_vec();
        if geom::area(&outline) < 0.0 {
            outline.reverse();
        }
        Piece {
            tris: p.solid(w, p.s, p.edge, false),
            caps: 0,
            surface: false,
            no_volume: false,
            outline,
            holes: Vec::new(),
            bottom: p.z - drop - p.sill.thickness,
            top: p.z,
            material: p.sill.material.clone(),
            round: false,
            vis: None,
            shadow: Default::default(),
            tint: None,
            texture_map: None,
            layer: None,
        }
    });
    made.collect()
}

/// What a plan shows of `e`'s sills: the edge of each past the wall's face.
pub fn sill_edges(m: &Model, e: &Element) -> Vec<Vec<P2>> {
    let Some((w, _, all)) = placed(m, e) else { return Vec::new() };
    let (axis, (ext, int)) = (w.axis(), walls::faces(m, w));
    let past = all.iter().filter(|p| p.sill.overhang > LEAST);
    past.map(|p| {
        let face = if p.edge > p.frame { ext } else { int };
        [(p.s[0], face), (p.s[0], p.edge), (p.s[1], p.edge), (p.s[1], face)].map(|(s, off)| axis.at(s, off)).to_vec()
    })
    .collect()
}

/// What door or window `e` cuts its wall with in place of the rectangle of its size, in the model's axes: its object's voids, and
/// the recesses its sills stand in.
pub(crate) fn cuts(m: &Model, e: &Element) -> Vec<Vec<[P3; 3]>> {
    let mut out = m.opening_voids(e);
    let Some((w, hole, all)) = placed(m, e) else { return out };
    let ((ext, int), axis) = (walls::faces(m, w), w.axis());
    let (ext, int) = (ext + PAST, int - PAST);
    if out.is_empty() {
        let ring = |z: f64| {
            let at = |s: f64, off: f64| axis.at(s, off);
            [at(hole.s0, int), at(hole.s1, int), at(hole.s1, ext), at(hole.s0, ext)].map(|q| [q.0, q.1, z]).to_vec()
        };
        out.push(walls::slant::closed(ring(hole.bottom), ring(hole.top)));
    }
    for p in &all {
        let edge = if p.edge > p.frame { ext.max(p.edge) } else { int.min(p.edge) };
        out.push(p.solid(w, p.s, edge, false));
        // Between the jambs, what a sloping one leaves over it too.
        if p.sill.slope > 0.0 {
            out.push(p.solid(w, [hole.s0, hole.s1], edge, true));
        }
    }
    out
}
