//! What goes round a door's or a window's opening in a wall of layers: the layers that turn into its jambs, from outside and from
//! inside, and the lintel over it. Asked for in OpenArchiStudio#9; Archicad's Wall Closure turns a composite's skins at the jambs.
//!
//! The opening keeps its size, and so does the wall's body: what changes is which layer each part of it belongs to. The core steps
//! back by what turns in front of it, so the hole in the masonry is the larger by the returns. [`around`] works it out once, as
//! upright boxes along the wall; [`crate::walls::run_on`] gives a wall's layers with them at every height, which the plan, the
//! sections and the 3D view all draw. Straight, upright walls and rectangular openings only; any other is left as it is.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::geom::{self, P2};
use crate::model::{Element, Function, Id, Layer, MAX_COORD, Model, Opening, Wall};
use crate::view3d::level_outlines;
use crate::walls;

/// The most layers of a wall a surround turns, from one side.
pub const MOST_TURNED: usize = 64;

/// How near a jamb the frame is looked for, mm.
const JAMB: f64 = 40.0;
/// What is too thin to draw, mm.
const LEAST: f64 = 0.01;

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
    let Some(l) = &t.lintel else { return Ok(()) };
    size("lintel height", l.height, 1.0)?;
    size("lintel bearing", l.bearing, 0.0)?;
    if let Some(d) = l.depth {
        size("lintel depth", d, 1.0)?;
    }
    if !l.material.is_empty() && !m.materials.contains_key(&l.material) {
        return Err(format!("{who}: material `{}` isn't in the library; add it with `material`", l.material));
    }
    Ok(())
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
    match &o.surround {
        Some(own) => Some(own.as_str()).filter(|n| !n.is_empty()),
        None => of_type(m, e.category(), o.object.as_deref(), &o.type_name),
    }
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
    let points: Vec<[f64; 2]> = voids.iter().flatten().flatten().map(|p| [axis.project(P2(p[0], p[1])).0, p[2]]).collect();
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for p in &points {
        for k in 0..2 {
            (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
        }
    }
    let square = points.iter().all(|p| (0..2).all(|k| (p[k] - lo[k]).min(hi[k] - p[k]) < 0.5));
    square.then_some(walls::Hole { s0: lo[0], s1: hi[0], bottom: lo[1], top: hi[1] })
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
        let wide = jambs(m, (w, e), (layers, &bounds), s, &hole).map_or(0.0, |(patches, wide)| {
            out.extend(patches);
            wide
        });
        let Some((l, [lo, hi])) = s.lintel.as_ref().zip(core(layers, &bounds)) else { continue };
        let of = lintels.iter().position(|x| *x == l.material.as_str()).unwrap_or_else(|| {
            lintels.push(l.material.as_str());
            lintels.len() - 1
        });
        let past = wide + l.bearing;
        out.push(Patch {
            layer: layers.len() + of,
            s: [hole.s0 - past, hole.s1 + past],
            off: [lo, l.depth.map_or(hi, |d| (lo + d).min(bounds.first().copied().unwrap_or(hi)))],
            z: [hole.top, hole.top + l.height],
            turned: None,
        });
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

/// The layers turned into both jambs of `hole`, and how far the core steps back from it.
fn jambs(
    m: &Model,
    (w, e): (&Wall, &Element),
    (layers, bounds): (&[Layer], &[f64]),
    s: &Surround,
    hole: &walls::Hole,
) -> Option<(Vec<Patch>, f64)> {
    let n = layers.len();
    let outer = returns(layers, 0..n, &s.outside);
    // Without a core no layer turns from both sides.
    let inner: Vec<_> = returns(layers, (0..n).rev(), &s.inside).into_iter().filter(|(k, _)| !outer.iter().any(|(o, _)| o == k)).collect();
    if outer.is_empty() && inner.is_empty() {
        return None;
    }
    let (ext, int) = walls::faces(m, w);
    let [lo, hi] = frame(m, e)?;
    let total = |r: &[(usize, f64)]| r.iter().map(|(_, t)| t).sum::<f64>();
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
            for s in [[hole.s0 - along[1], hole.s0 - along[0]], [hole.s1 + along[0], hole.s1 + along[1]]] {
                out.push(Patch { layer: k, s, off, z: [hole.bottom, hole.top], turned: Some(thick) });
            }
        }
    }
    Some((out, wide_out.max(wide_in)))
}
