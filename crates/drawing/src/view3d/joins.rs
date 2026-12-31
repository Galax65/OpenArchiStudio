//! A wall's solids in its layers where it meets other walls: each layer ends by its building material's priority, as a plan
//! draws it ([`walls::run_on`]), at every height of the wall. What of a layer lies in another wall is a piece of its own, as
//! high as the wall's end it goes on from. Sections, the 3D view and a section box's faces draw these.

use super::{P3, Plane, Rgb, Solid, layer_colour, layered_with, shared_faces, tri_box, wall_surface};
use crate::csg::{self, Meter};
use crate::geom::{self, P2};
use crate::model::Model;
use crate::walls::{self, run_on::Stratum};

type Pieces = Vec<(Solid, Option<usize>)>;

/// What two pieces may lie apart, mm.
const LEAST: f64 = 0.01;

/// Solid `s` of a wall in its layers, as `strata` has them; in one piece where cutting it is too much.
pub fn layered_at(m: &Model, s: Solid, strata: &[Stratum]) -> Pieces {
    let plain = matches!(&s, Solid::Prism { curve: None, .. } | Solid::Mesh { .. });
    if !plain || strata.is_empty() || s.layer().is_some() || m.solid_target(s.owner()) {
        return layered_with(m, s);
    }
    let zs = s.corners().into_iter().map(|p| p[2]);
    let (lo, hi) = zs.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), z| (a.min(z), b.max(z)));
    let mut meter = Meter::default();
    let mut out = Vec::new();
    for stratum in strata {
        let (a, b) = (stratum.z.0.max(lo), stratum.z.1.min(hi));
        if b - a < LEAST {
            continue;
        }
        let piece = if a - lo < LEAST && hi - b < LEAST { Some(s.clone()) } else { between(&s, (a, b), &mut meter) };
        let Some(piece) = piece else { return layered_with(m, s) };
        match &stratum.skins {
            None => out.extend(layered_with(m, piece)),
            Some(_) => match split(m, &piece, stratum, &mut meter) {
                Some(pieces) => out.extend(pieces),
                None => return layered_with(m, s),
            },
        }
    }
    out
}

/// What of `s` lies between two heights; none where cutting it is too much.
fn between(s: &Solid, (a, b): (f64, f64), meter: &mut Meter) -> Option<Solid> {
    let mut out = s.clone();
    if let Solid::Prism { bottom, top, .. } = &mut out
        && bottom.g == P2(0.0, 0.0)
        && top.g == P2(0.0, 0.0)
    {
        *bottom = Plane::flat(bottom.z.max(a));
        *top = Plane::flat(top.z.min(b));
        return Some(out);
    }
    let mut made = Vec::new();
    s.tris(&mut made);
    let tris: Vec<[P3; 3]> = made.into_iter().map(|t| t.p).collect();
    let (lo, hi) = tri_box(&tris);
    let ring = [P2(lo[0] - 1.0, lo[1] - 1.0), P2(hi[0] + 1.0, lo[1] - 1.0), P2(hi[0] + 1.0, hi[1] + 1.0), P2(lo[0] - 1.0, hi[1] + 1.0)];
    let tris = inside(&tris, &upright(&ring, (a, b)), meter)?;
    let (Solid::Prism { owner, color, tex, vis, part, .. } | Solid::Mesh { owner, color, tex, vis, part, .. }) = s else { return None };
    let shared = matches!(s, Solid::Mesh { shared: true, .. });
    let cut = !matches!(s, Solid::Mesh { cut: false, .. });
    Some(Solid::Mesh { owner: *owner, color: *color, tex: *tex, tris, caps: 0, round: false, shared, cut, vis: *vis, part: *part })
}

/// The triangles of `ring` from one height up to another.
fn upright(ring: &[P2], (a, b): (f64, f64)) -> Vec<[P3; 3]> {
    let (bottom, top) = (Plane::flat(a), Plane::flat(b));
    let mut out = Vec::new();
    Solid::Prism { owner: 0, color: Rgb(0, 0, 0), tex: 0, ring: ring.to_vec(), bottom, top, curve: None, part: 0, vis: 0 }.tris(&mut out);
    out.into_iter().map(|t| t.p).collect()
}

fn inside(tris: &[[P3; 3]], of: &[[P3; 3]], meter: &mut Meter) -> Option<Vec<[P3; 3]>> {
    let outside = csg::subtract(tris, of, meter).ok()?;
    if outside.is_empty() { Some(tris.to_vec()) } else { csg::subtract(tris, &outside, meter).ok() }
}

/// `s`, all of it in `stratum`, in its layers.
fn split(m: &Model, s: &Solid, stratum: &Stratum, meter: &mut Meter) -> Option<Pieces> {
    let id = s.owner();
    let w = m.wall(id)?;
    let skins = stratum.skins.as_ref()?;
    let layers = m.type_layers("wall", &w.type_name);
    let (Solid::Prism { color, tex, vis, part, .. } | Solid::Mesh { color, tex, vis, part, .. }) = s else { return None };
    let look = |k: usize| {
        let l = layers.get(k)?;
        let tex = super::over(wall_surface(m, l), *tex);
        Some((layer_colour(m, l, *color), tex, crate::object::visibility::with_layer(*vis, l.function)))
    };
    let prism = |k: usize, ring: Vec<P2>, (bottom, top): (Plane, Plane)| {
        let (color, tex, vis) = look(k)?;
        Some((Solid::Prism { owner: id, color, tex, ring, bottom, top, curve: None, part: *part, vis }, Some(k)))
    };
    let some = |r: &Vec<P2>| r.len() >= 3 && geom::area(r).abs() > 1.0;
    let mut out = Vec::new();
    match s {
        Solid::Prism { ring: own, bottom, top, .. } => {
            for (k, ring) in &skins.rings {
                let mut left = vec![ring.clone()];
                for outside in walls::minus(&left, own) {
                    left = walls::minus(&left, &outside);
                }
                out.extend(left.into_iter().filter(some).filter_map(|r| prism(*k, r, (*bottom, *top))));
            }
            // On from this piece alone, where it is one of several side by side.
            let axis = w.axis();
            for (k, ring) in &stratum.beyond {
                let runs = walls::run_on::against(ring, &[own]);
                let offs = runs.iter().flatten().map(|p| axis.project(*p).1);
                let (a, b) = offs.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v), b.max(v)));
                if b - a < LEAST {
                    continue;
                }
                let part = geom::clip(&geom::clip(ring, |q| axis.project(q).1 - a), |q| b - axis.project(q).1);
                out.extend(Some(part).filter(some).and_then(|r| prism(*k, r, (*bottom, *top))));
            }
        }
        Solid::Mesh { tris, shared, cut, .. } => {
            let (lo, hi) = tri_box(tris);
            for (k, ring) in &skins.rings {
                let of = geom::ring_box(ring, 0.0);
                if of[0] >= hi[0] || of[2] <= lo[0] || of[1] >= hi[1] || of[3] <= lo[1] {
                    continue;
                }
                let tris = inside(tris, &upright(ring, (lo[2] - 1.0, hi[2] + 1.0)), meter)?;
                if tris.is_empty() {
                    continue;
                }
                let (color, tex, vis) = look(*k)?;
                let mesh = Solid::Mesh { owner: id, color, tex, tris, caps: 0, round: false, shared: false, cut: *cut, vis, part: *part };
                out.push((if *shared { shared_faces(m, mesh) } else { mesh }, Some(*k)));
            }
            // As high as it stands where the layer goes on from it.
            for (k, ring) in &stratum.beyond {
                let own: Vec<&[P2]> = skins.rings.iter().filter(|(o, _)| o == k).map(|(_, r)| r.as_slice()).collect();
                for (a, b) in standing(tris, ring, &own) {
                    out.extend(prism(*k, ring.clone(), (Plane::flat(a), Plane::flat(b))));
                }
            }
        }
        _ => return None,
    }
    Some(out)
}

/// From where to where `tris` stand just off the edge of `beyond` that they share with it, one of the layer's rings `own` past it.
fn standing(tris: &[[P3; 3]], beyond: &[P2], own: &[&[P2]]) -> Vec<(f64, f64)> {
    let turn = if geom::area(beyond) > 0.0 { -1.0 } else { 1.0 };
    let edges = geom::ring_edges(beyond).filter_map(|(a, b)| {
        let at = (a + b) * 0.5 + (b - a).perp().unit() * turn;
        let zs = heights(tris, at);
        (own.iter().any(|r| geom::contains(r, at)) && zs.len() >= 2).then_some((a.dist(b), zs))
    });
    let Some((_, zs)) = edges.max_by(|a, b| a.0.total_cmp(&b.0)) else { return Vec::new() };
    let (pairs, _) = zs.as_chunks::<2>();
    pairs.iter().map(|[a, b]| (*a, *b)).filter(|(a, b)| b - a > LEAST).collect()
}

/// The heights at which an upright line at `q` crosses the closed surface `tris`, the lowest first.
fn heights(tris: &[[P3; 3]], q: P2) -> Vec<f64> {
    let mut out: Vec<f64> = tris
        .iter()
        .filter_map(|[a, b, c]| {
            let (pa, pb, pc) = (P2(a[0], a[1]), P2(b[0], b[1]), P2(c[0], c[1]));
            let area = (pb - pa).cross(pc - pa);
            let (u, v) = ((q - pa).cross(pc - pa) / area, (pb - pa).cross(q - pa) / area);
            (area.abs() > 1e-6 && u >= 0.0 && v >= 0.0 && u + v <= 1.0).then(|| a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]))
        })
        .collect();
    out.sort_by(f64::total_cmp);
    out.dedup_by(|a, b| (*a - *b).abs() < LEAST);
    out
}
