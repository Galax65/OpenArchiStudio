//! Derive a material's directional light response from analytic, planar
//! fills in a saved axonometry. No cached drawing geometry enters the model.
use super::{Data, Records};
use crate::{
    geom::P2,
    model::{Element, Model},
    view3d::{P3, cross, document::LightSample, unit},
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

fn fills(r: Data<'_>, axes: [P2; 3], mut keep: impl FnMut(usize, Colour, f64)) {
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
        if !(5..=crate::model::MAX_POINTS).contains(&n)
            || size != 196 + 16 * n
            || size > v.0.len()
            || v.0[size - 17..size - 1] != image[at - 16..at]
            || v.0[12..14] != [254, 255]
            || v.int(59 + 16 * n) != Ok(1)
        {
            continue;
        }
        if let Some((axis, area)) = face(v, n, axes) {
            keep(axis, [v.0[38], v.0[40], v.0[42]], area)
        }
        i = at + size - 17;
    }
}

pub(super) fn samples(db: &Records, owner: Data<'_>, m: &Model, [r, u]: [P3; 2], sun: P3) -> Vec<LightSample> {
    let back = unit(cross(r, u));
    let axes = std::array::from_fn(|j| {
        let len = r[j].hypot(u[j]).max(1e-10);
        P2(r[j] / len, u[j] / len)
    });
    let mut weights = BTreeMap::<(Colour, usize), BTreeMap<Colour, f64>>::new();
    for key in db.many(owner, "document-element") {
        let record = db.get(key);
        let Some(Element::Floor(f)) = super::views::linked_model(db, record).and_then(|g| m.elements.get(g)) else { continue };
        let Some(paint) = f.params.get(crate::paint::KEY) else { continue };
        fills(record, axes, |j, target, area| {
            let side = if j != 2 {
                "sides"
            } else if back[2] > 0. {
                "top"
            } else {
                "bottom"
            };
            let Some(mat) = paint.get(side).and_then(|n| n.as_str()).and_then(|n| m.materials.get(n)) else { return };
            *weights.entry((mat.color, j)).or_default().entry(target).or_default() += area;
        });
    }
    let mut out = Vec::new();
    for ((base, j), tones) in weights {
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
        out.push(LightSample { base, incidence: back[j].signum() * sun[j], up: j == 2 && back[j] > 0., gain });
    }
    out
}
