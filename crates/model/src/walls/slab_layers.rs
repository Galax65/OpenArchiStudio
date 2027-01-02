//! Where a slab meets a wall, layer against layer: the building material of higher priority goes through, and a tie is the slab's. A
//! slab's layers lie in bands of its depth, a wall's in strips of its thickness, and each side loses only what its weaker layers
//! hold. Both sides read the same bands and strips, so nothing is left empty and nothing is held twice.

use super::Axis;
use super::{Plane, Prism, Purpose, prism_volume, profile, subtract_where};
use crate::geom::{self, P2};
use crate::model::{Floor, Id, Model, Wall};

/// A wall's or a slab's layers that have a thickness, each with the priority of its building material: none of a plain material,
/// which neither cuts nor is cut.
fn priorities(m: &Model, layers: &[crate::model::Layer]) -> Vec<Option<u16>> {
    layers.iter().map(|l| Some(m.materials.get(&l.material)?.building.as_ref()?.priority)).collect()
}

/// A wall's layers, across it. A profile's skins are prisms of their own, each of one priority.
pub(super) struct WallLayers {
    axis: Axis,
    /// Between which offsets each layer lies, to the left of the location line: the outermost ones run on past the faces, as
    /// the layers a view draws do.
    strips: Vec<(Strip, Option<u16>)>,
    skins: Option<Vec<Option<u16>>>,
}

/// From an offset down to another; to the end of the piece without one.
type Strip = (Option<f64>, Option<f64>);

impl WallLayers {
    pub fn new(m: &Model, w: &Wall) -> Self {
        let axis = w.axis();
        let Some(ty) = m.types.wall.get(&w.type_name) else { return Self { axis, strips: Vec::new(), skins: None } };
        let own = priorities(m, &ty.layers);
        if let Some(profile) = &ty.wall_section {
            let default = if let [one] = own.as_slice() { *one } else { None };
            let skins = profile.skins.iter().map(|s| match &s.material {
                Some(name) => m.materials.get(name).and_then(|v| v.building.as_ref()).map(|b| b.priority),
                None => default,
            });
            let strips = if ty.layers.len() == 1 { vec![((None, None), default)] } else { Vec::new() };
            return Self { axis, strips, skins: Some(skins.collect()) };
        }
        let lines = super::boundaries(m, w);
        let thick: Vec<usize> = (0..ty.layers.len()).filter(|&k| ty.layers[k].thickness > 1e-9).collect();
        // A leaning wall's layers lean with it: only one that fills it has the same place at every height.
        if thick.is_empty() || (thick.len() > 1 && w.slant != 0.) {
            return Self { axis, strips: Vec::new(), skins: None };
        }
        let strips = thick
            .iter()
            .enumerate()
            .map(|(i, &k)| {
                let hi = lines.get(k).copied().filter(|_| i > 0);
                let lo = lines.get(k + 1).copied().filter(|_| i + 1 < thick.len());
                ((hi, lo), own.get(k).copied().flatten())
            })
            .collect();
        Self { axis, strips, skins: None }
    }

    pub fn values(&self) -> impl Iterator<Item = u16> + '_ {
        let strips = self.strips.iter().filter(|_| self.skins.as_ref().is_none_or(Vec::is_empty)).filter_map(|s| s.1);
        self.skins.iter().flatten().copied().flatten().chain(strips)
    }

    /// The strips of `piece` whose priority passes, neighbours as one.
    fn strips(&self, piece: &Prism, passes: impl Fn(u16) -> bool) -> Vec<Strip> {
        if let Some(skin) = piece.section_skin {
            let of = self.skins.as_ref().and_then(|s| s.get(skin).copied().flatten());
            return if of.is_some_and(passes) { vec![(None, None)] } else { Vec::new() };
        }
        let mut out: Vec<Strip> = Vec::new();
        let mut before = false;
        for (strip, priority) in &self.strips {
            let now = priority.is_some_and(&passes);
            match out.last_mut() {
                Some(last) if now && before => last.1 = strip.1,
                _ if now => out.push(*strip),
                _ => {}
            }
            before = now;
        }
        out
    }

    /// What of `ring` lies in `strip`.
    fn clip(&self, ring: &[P2], (hi, lo): Strip) -> Vec<P2> {
        let off = |q: P2| self.axis.project(q).1;
        let mut out = ring.to_vec();
        if let Some(hi) = hi {
            out = geom::clip(&out, |q| hi - off(q));
        }
        if let Some(lo) = lo {
            out = geom::clip(&out, |q| off(q) - lo);
        }
        out
    }
}

/// A slab's layers, from the top down: how far under its top each starts and ends, plumb.
pub(super) struct SlabLayers {
    bands: Vec<(Band, Option<u16>)>,
}

/// From a depth to a deeper one; to the slab's own face without one.
type Band = (Option<f64>, Option<f64>);

impl SlabLayers {
    pub fn new(m: &Model, f: &Floor) -> Self {
        let Some(ty) = m.types.floor.get(&f.type_name) else { return Self { bands: Vec::new() } };
        let thick: Vec<_> = ty.layers.iter().zip(priorities(m, &ty.layers)).filter(|(l, _)| l.thickness > 1e-9).collect();
        let total: f64 = thick.iter().map(|(l, _)| l.thickness).sum();
        let scale = if total > 0. { m.floor_depth(f) / total } else { 1. };
        let mut at = 0.;
        let bands = thick
            .iter()
            .enumerate()
            .map(|(k, (l, priority))| {
                let from = at;
                at += l.thickness * scale;
                (((k > 0).then_some(from), (k + 1 < thick.len()).then_some(at)), *priority)
            })
            .collect();
        Self { bands }
    }

    pub fn values(&self) -> impl Iterator<Item = u16> + '_ {
        self.bands.iter().filter_map(|b| b.1)
    }

    /// The bands that meet `piece` of a wall where `passes` says so of a slab's layer and a wall's, neighbours alike as one.
    fn against(&self, walls: &WallLayers, piece: &Prism, passes: impl Fn(u16, u16) -> bool) -> Vec<(Band, Vec<Strip>)> {
        let mut out: Vec<(Band, Vec<Strip>)> = Vec::new();
        for (band, slab) in &self.bands {
            let strips = slab.map(|slab| walls.strips(piece, |wall| passes(slab, wall))).unwrap_or_default();
            match out.last_mut() {
                Some((last, same)) if *same == strips => last.1 = band.1,
                _ => out.push((*band, strips)),
            }
        }
        out.retain(|(_, strips)| !strips.is_empty());
        out
    }
}

/// A band of a piece that lies between `bottom` and `top`, over `ring`: a plane each, parted where the slab's own face and the
/// band's cross.
fn banded(ring: Vec<P2>, bottom: Plane, top: Plane, face: Plane, (from, to): Band) -> Vec<(Vec<P2>, Plane, Plane)> {
    let under = |depth: f64| Plane { z: face.z - depth, ..face };
    let upper = match from {
        Some(d) => profile::limit(ring, top, under(d), true),
        None => vec![(ring, top)],
    };
    upper
        .into_iter()
        .flat_map(|(ring, top)| {
            let lower = match to {
                Some(d) => profile::limit(ring, bottom, under(d), false),
                None => vec![(ring, bottom)],
            };
            lower.into_iter().map(move |(ring, bottom)| (ring, bottom, top))
        })
        .filter_map(|(mut ring, bottom, top)| {
            // A level wall can end partway along a sloping band. Beyond the
            // crossing the planes swap order and must not cut a second solid.
            let height = |q| top.at(q) - bottom.at(q);
            if !ring.iter().any(|&q| height(q) > 1e-7) {
                return None;
            }
            if ring.iter().any(|&q| height(q) < -1e-7) {
                ring = geom::clip(&ring, height);
            }
            (ring.len() >= 3 && geom::area(&ring).abs() > 1e-6).then_some((ring, bottom, top))
        })
        .collect()
}

/// What `piece` of a wall takes of the slab whose top is `face`: its stronger layers, each where the weaker of the slab's lie.
pub(super) fn taken(walls: &WallLayers, slab: &SlabLayers, face: Plane, piece: Prism) -> Vec<(Vec<P2>, Plane, Plane)> {
    let meets = slab.against(walls, &piece, |slab, wall| wall > slab);
    if let [((None, None), strips)] = meets.as_slice()
        && let [(None, None)] = strips.as_slice()
    {
        return vec![(piece.ring, piece.bottom, piece.top)];
    }
    let mut out = Vec::new();
    for (band, strips) in meets {
        for strip in strips {
            // One clip of a ring that turns in leaves its parts joined by a line.
            for part in super::convex_pieces(&piece.ring) {
                let ring = walls.clip(&part, strip);
                if ring.len() >= 3 && geom::area(&ring).abs() > 1e-6 {
                    out.extend(banded(ring, piece.bottom, piece.top, face, band));
                }
            }
        }
    }
    out
}

/// What is left of `parts` of a wall once `body`, pieces of the slab whose top is `face`, has gone through its weaker layers.
pub(super) fn cut(
    walls: &WallLayers,
    slab: &SlabLayers,
    face: Plane,
    mut parts: Vec<Prism>,
    (ring, bottom, top): (&[P2], Plane, Plane),
) -> Vec<Prism> {
    let masks = super::convex_pieces(ring);
    let mut out = Vec::new();
    for p in parts.drain(..) {
        let meets = slab.against(walls, &p, |slab, wall| wall <= slab);
        let whole = |strips: &[Strip]| matches!(strips, [(None, None)]);
        let own: Vec<Vec<P2>> = if meets.iter().all(|(_, s)| whole(s)) { Vec::new() } else { super::convex_pieces(&p.ring) };
        let mut left = vec![p];
        for (band, strips) in meets {
            let rings: Vec<Vec<P2>> = if whole(&strips) {
                vec![ring.to_vec()]
            } else {
                let pieces = strips.iter().flat_map(|strip| own.iter().map(|r| walls.clip(r, *strip)));
                pieces.filter(|r| r.len() >= 3).flat_map(|r| masks.iter().filter_map(move |mask| super::split(r.clone(), mask).0)).collect()
            };
            for (ring, low, high) in rings.into_iter().flat_map(|r| banded(r, bottom, top, face, band)) {
                left = subtract_where(left, &ring, low, high, |_| true);
            }
        }
        out.extend(left);
    }
    out
}

/// What each layer of wall or slab `id` gives up to the other at their junctions, mm³, in the order of its type's layers; empty
/// where it gives up nothing, or has one layer, which its whole volume tells.
fn lost(m: &Model, id: Id) -> Vec<f64> {
    let Some(e) = m.elements.get(id) else { return Vec::new() };
    let sum = |parts: &[Prism]| parts.iter().map(prism_volume).sum::<f64>();
    match e {
        crate::model::Element::Wall(w) => {
            let Some(ty) = m.types.wall.get(&w.type_name).filter(|t| t.wall_section.is_none() && t.layers.len() > 1) else {
                return Vec::new();
            };
            if w.slant != 0.
                || super::plan_box(super::outline(m, id).into_iter()).is_none_or(|b| m.lookup().floors_overlapping(b).next().is_none())
            {
                return Vec::new();
            }
            let uncut = || super::wall_seats(m, id, w, super::prisms_holed(m, id, true, true, None, Purpose::Model), None);
            let before = uncut();
            let after = super::slab_seats(m, id, w, uncut(), None);
            if (sum(&before) - sum(&after)).abs() <= 1. {
                return Vec::new();
            }
            let layers = WallLayers::new(m, w);
            let held = |parts: &[Prism], strip: Strip| -> f64 {
                let clip = |p: &Prism| {
                    let rings = super::convex_pieces(&p.ring).into_iter().map(|r| layers.clip(&r, strip)).filter(|r| r.len() >= 3);
                    rings
                        .map(|ring| prism_volume(&Prism { ring, bottom: p.bottom, top: p.top, curve: None, section_skin: None }))
                        .sum::<f64>()
                };
                parts.iter().map(clip).sum()
            };
            let mut strips = layers.strips.iter();
            let of = |l: &crate::model::Layer| match (l.thickness > 1e-9).then(|| strips.next()).flatten() {
                Some((strip, _)) => held(&before, *strip) - held(&after, *strip),
                None => 0.,
            };
            ty.layers.iter().map(of).collect()
        }
        crate::model::Element::Floor(f) if f.shape.is_empty() && f.upward_cuts.is_empty() => {
            let Some(ty) = m.types.floor.get(&f.type_name).filter(|t| t.layers.len() > 1) else { return Vec::new() };
            let prisms = |walls: bool| -> Vec<Prism> {
                let body = m.floor_body(Some(id), f, None, walls).into_iter();
                body.flat_map(|(ring, bottom, top)| {
                    // A shaft has its part of the junction too.
                    let rise = ring.iter().map(|&q| top.at(q) - bottom.at(q)).fold(0., f64::max);
                    m.less_shafts(&bottom.lift(&ring), rise).0.into_iter().map(move |ring| (ring, bottom, top))
                })
                .map(|(ring, bottom, top)| Prism { ring, bottom, top, curve: None, section_skin: None })
                .collect()
            };
            let (before, after) = (prisms(false), prisms(true));
            if (sum(&before) - sum(&after)).abs() <= 1. {
                return Vec::new();
            }
            let (face, slab) = (m.floor_top(f), SlabLayers::new(m, f));
            let held = |parts: &[Prism], band: Band| -> f64 {
                let clip = |p: &Prism| banded(p.ring.clone(), p.bottom, p.top, face, band);
                let pieces = parts.iter().flat_map(clip);
                pieces.map(|(ring, bottom, top)| prism_volume(&Prism { ring, bottom, top, curve: None, section_skin: None })).sum()
            };
            let mut bands = slab.bands.iter();
            let of = |l: &crate::model::Layer| match (l.thickness > 1e-9).then(|| bands.next()).flatten() {
                Some((band, _)) => held(&before, *band) - held(&after, *band),
                None => 0.,
            };
            ty.layers.iter().map(of).collect()
        }
        _ => Vec::new(),
    }
}

/// Each layer's share of `volume`, what its wall or slab `id` holds, mm³: by its thickness, less what it gave up at the
/// junctions of walls and slabs. None where every layer has its even share.
pub(crate) fn volumes(m: &Model, id: Id, layers: &[crate::model::Layer], volume: f64) -> Option<Vec<f64>> {
    // A wall ending inside a single layer removes volume without changing its top area.
    if layers.len() == 1 && matches!(m.elements.get(id), Some(crate::model::Element::Floor(f)) if f.shape.is_empty()) {
        return Some(vec![volume]);
    }
    let lost = lost(m, id);
    let depth: f64 = layers.iter().map(|l| l.thickness).sum();
    if lost.len() != layers.len() || depth <= 0. {
        return None;
    }
    let whole = volume + lost.iter().sum::<f64>();
    Some(layers.iter().zip(&lost).map(|(l, lost)| (whole * l.thickness / depth - lost).max(0.)).collect())
}

/// The layers of an unshaped floor with a thickness: each one's place among its type's, and how far under the top it starts and ends,
/// plumb; the first and the last reach whatever lies past them.
pub fn depths(m: &Model, f: &Floor) -> Vec<(usize, Option<f64>, Option<f64>)> {
    let Some(ty) = m.types.floor.get(&f.type_name) else { return Vec::new() };
    let places = (0..ty.layers.len()).filter(|&k| ty.layers[k].thickness > 1e-9);
    places.zip(SlabLayers::new(m, f).bands).map(|(k, ((from, to), _))| (k, from, to)).collect()
}

/// What a layer holds of a slab's piece, and the layer's place among its type's.
pub struct LayerPiece {
    pub layer: usize,
    pub ring: Vec<P2>,
    pub bottom: Plane,
    pub top: Plane,
}

/// What of a slab's piece over `ring`, between `bottom` and `top`, each layer of floor `f` holds. None where `f` has no layers of an even depth.
pub fn layers_of_piece(m: &Model, f: &Floor, ring: &[P2], bottom: Plane, top: Plane) -> Option<Vec<LayerPiece>> {
    let ty = m.types.floor.get(&f.type_name).filter(|_| f.shape.is_empty())?;
    let (face, slab) = (m.floor_top(f), SlabLayers::new(m, f));
    let places = (0..ty.layers.len()).filter(|&k| ty.layers[k].thickness > 1e-9);
    let bands = places.zip(slab.bands.iter().map(|(band, _)| *band));
    let out: Vec<_> = bands
        .flat_map(|(k, band)| {
            banded(ring.to_vec(), bottom, top, face, band).into_iter().map(move |(ring, bottom, top)| LayerPiece {
                layer: k,
                ring,
                bottom,
                top,
            })
        })
        .collect();
    (!out.is_empty()).then_some(out)
}
