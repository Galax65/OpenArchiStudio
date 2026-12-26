//! Derive a material's directional light response from analytic, planar
//! fills in a saved axonometry. No cached drawing geometry enters the model.
use super::{Data, Records};
use openarchistudio_core::{
    geom::P2,
    model::{Element, Model},
    view3d::{P3, cross, document::LightSample, dot, unit},
};
use std::collections::BTreeMap;

type Colour = [u8; 3];

/// A flat face whose edges project along exactly two model axes. Reject
/// oblique contours, holes, ambiguous projections and degenerate rings.
fn face(data: Data<'_>, n: usize, axes: [P2; 3]) -> Option<(usize, f64)> {
    let mut mask = 0u8;
    let mut area = 0.;
    let mut last = None;
    let mut first = None;
    for j in 1..n {
        let [x, y] = data.point::<2>(59 + 16 * j).ok()?;
        let p = P2(x, y);
        first.get_or_insert(p);
        if let Some(P2(a, b)) = last {
            let (dx, dy) = (x - a, y - b);
            if dx.hypot(dy) > 1e-8 {
                let mut hits = axes.iter().enumerate().filter(|(_, v)| (dy * v.0 - dx * v.1).abs() <= 1e-7 * dx.hypot(dy));
                let (k, _) = hits.next()?;
                if hits.next().is_some() {
                    return None;
                }
                mask |= 1 << k;
            }
            area += a * y - x * b;
        }
        last = Some(p);
    }
    if mask.count_ones() != 2 || last?.dist(first?) > 1e-6 || area.abs() < 1e-6 {
        return None;
    }
    Some(((!mask & 7).trailing_zeros() as usize, area.abs()))
}

/// A cylindrical side is a parallelogram with two vertical generators.
/// Recover its horizontal tangent from the projected chord. No projected
/// vertices need to be retained to shade a resized or moved column.
fn column_side(v: Data<'_>, n: usize, [r, u]: [P3; 2]) -> Option<(P3, f64)> {
    if n != 6 || r[2].abs() > 1e-8 || u[2].abs() < 1e-8 {
        return None;
    }
    let det = r[0] * u[1] - r[1] * u[0];
    if det.abs() < 1e-8 {
        return None;
    }
    let at = |i| v.point::<2>(59 + 16 * i).ok().map(|[x, y]| P2(x, y));
    let [a, b, c, d, e] = [at(1usize)?, at(2)?, at(3)?, at(4)?, at(5)?];
    if a.dist(e) > 1e-6 || (b - a).dist(c - d) > 1e-6 {
        return None;
    }
    let (mut h, mut w) = (b - a, c - b);
    if h.0.abs() > w.0.abs() {
        std::mem::swap(&mut h, &mut w);
    }
    if h.0.abs() > 1e-6 || h.1.abs() < 1e-6 || w.0.abs() < 1e-6 {
        return None;
    }
    let x = (w.0 * u[1] - w.1 * r[1]) / det;
    let y = (w.1 * r[0] - w.0 * u[0]) / det;
    Some((unit([-y, x, 0.]), (w.0 * h.1).abs()))
}

fn fills(r: Data<'_>, mut keep: impl FnMut(Data<'_>, usize, Colour)) {
    let Some(header) = r.0.get(79..).and_then(|b| b.windows(4).position(|v| v == [1, 0, 9, 1])).map(|i| i + 79) else { return };
    let Ok(len) = r.int(header + 4) else { return };
    let Ok(image) = r.bytes(header + 8, len) else { return };
    let mut i = 144;
    while i + 59 <= image.len() {
        if image[i..i + 2] != [3, 1] {
            i += 1;
            continue;
        }
        let at = i;
        i += 2;
        let v = Data(&image[at..]);
        let (Ok(size), Ok(n)) = (v.int(2), v.int(55)) else { break };
        // AC27 single-contour, direct RGB fill. Validate the block length
        // and trailing attribute identifier before considering its points.
        if !(5..=openarchistudio_core::model::MAX_POINTS).contains(&n)
            || size != 196 + 16 * n
            || size > v.0.len()
            || v.0[size - 17..size - 1] != image[at - 16..at]
            || v.0[12..14] != [254, 255]
            || v.int(59 + 16 * n) != Ok(1)
        {
            continue;
        }
        keep(v, n, [v.0[38], v.0[40], v.0[42]]);
        i = at + size - 17;
    }
}

pub(super) fn samples(db: &Records, owner: Data<'_>, m: &Model, [r, u]: [P3; 2], sun: P3) -> Vec<LightSample> {
    let back = unit(cross(r, u));
    // Resolve each surface in its own frame. A cabinet and the pieces
    // inside it can have slightly different rotations in the same view.
    let mut weights = BTreeMap::<(Colour, i32, bool), BTreeMap<Colour, f64>>::new();
    for key in db.many(owner, "document-element") {
        let record = db.get(key);
        let Some(element) = super::views::linked_model(db, record).and_then(|g| m.elements.get(g)) else { continue };
        if let Some(col) = element.column()
            && let Some(t) = m.column_type(element).filter(|t| t.round)
        {
            let name =
                col.params.get(openarchistudio_core::paint::KEY).and_then(|p| p.get("all")).and_then(|s| s.as_str()).unwrap_or(&t.material);
            let Some(mat) = m.materials.get(name) else { continue };
            fills(record, |v, n, target| {
                let Some((normal, area)) = column_side(v, n, [r, u]) else { return };
                let facing = dot(back, normal);
                if facing.abs() < 1e-8 {
                    return;
                }
                let incidence = (facing.signum() * dot(normal, sun) * 100_000.).round() as i32;
                *weights.entry((mat.color, incidence, false)).or_default().entry(target).or_default() += area;
            });
            continue;
        }
        let (basis, paint) = match element {
            Element::Floor(f) if f.shape.is_empty() => {
                let Some(paint) = f.params.get(openarchistudio_core::paint::KEY) else { continue };
                let Some(edge) = openarchistudio_core::geom::ring_edges(&f.boundary)
                    .map(|(a, b)| b - a)
                    .max_by(|a, b| a.length().total_cmp(&b.length()))
                else {
                    continue;
                };
                if edge.length() < 1e-5 {
                    continue;
                }
                let P2(x, y) = edge.unit();
                ([[x, y, 0.], [-y, x, 0.], [0., 0., 1.]], Some(paint))
            }
            Element::Component(c) if c.host.is_none() && m.objects.get(&c.object).is_some_and(|o| o.forms.len() == 1) => {
                (m.component_placement(c).axes, None)
            }
            // A flat shell that stands or lies square is a box as well, whichever of its axes is up.
            Element::Shell(s) if s.profile.points.len() == 2 && s.profile.arcs.is_empty() => {
                let axes = s.frame(0.).axes;
                let level = axes.iter().find(|a| a[2].abs() < 1e-8);
                let (Some(&x), true) = (level, axes.iter().any(|a| a[2].abs() > 1. - 1e-8)) else { continue };
                ([x, cross([0., 0., 1.], x), [0., 0., 1.]], None)
            }
            _ => continue,
        };
        if basis[2][2] < 1. - 1e-8 {
            continue;
        }
        let axes = basis.map(|axis| {
            let (x, y) = (dot(r, axis), dot(u, axis));
            let len = x.hypot(y).max(1e-10);
            P2(x / len, y / len)
        });
        let single = std::cell::OnceCell::new();
        fills(record, |v, n, target| {
            let Some((j, area)) = face(v, n, axes) else { return };
            let facing = dot(back, basis[j]);
            if facing.abs() < 1e-8 {
                return;
            }
            let up = j == 2 && facing > 0.;
            let color = if let Some(paint) = paint {
                let side = if j != 2 {
                    "sides"
                } else if up {
                    "top"
                } else {
                    "bottom"
                };
                paint.get(side).and_then(|n| n.as_str()).and_then(|n| m.materials.get(n)).map(|mat| mat.color)
            } else {
                *single.get_or_init(|| {
                    if let Element::Shell(s) = element {
                        let paint = s.params.get(openarchistudio_core::paint::KEY).and_then(|p| p.get("all"));
                        return paint.and_then(|n| n.as_str()).and_then(|n| m.materials.get(n)).map(|mat| mat.color);
                    }
                    let Element::Component(c) = element else { return None };
                    let bodies = m.uncut_pieces(c);
                    let [body] = bodies.as_slice() else { return None };
                    if body.round {
                        return None;
                    }
                    m.materials.get(&body.material).map(|mat| mat.color)
                })
            };
            let Some(color) = color else { return };
            let incidence = (facing.signum() * dot(basis[j], sun) * 100_000.).round() as i32;
            *weights.entry((color, incidence, up)).or_default().entry(target).or_default() += area;
        });
    }
    let mut out = Vec::new();
    for ((base, incidence, up), tones) in weights {
        // Prefer the darker sample for two superimposed rings of equal
        // area. Ignore clipped channels and avoid coloured graphic overrides.
        let Some((&tone, _)) = tones.iter().rev().max_by(|a, b| a.1.total_cmp(b.1)) else { continue };
        let mut gains = base
            .into_iter()
            .zip(tone)
            .filter(|(b, c)| *b > 40 && *c < 254)
            .map(|(b, c)| f64::from(c) / (255. * (f64::from(b) / 255.).powf(0.8)));
        let Some(gain) = gains.next() else { continue };
        if !(0.43..=1.45).contains(&gain) || gains.any(|v| (v - gain).abs() > 0.05) {
            continue;
        }
        out.push(LightSample { base, incidence: f64::from(incidence) / 100_000., up, gain });
    }
    out
}
