//! A rectangular extrusion with regular through holes. Bar counts include the
//! perimeter. The cap and the sides share vertices, including along the rim,
//! so intersections never contribute buried faces or duplicate volume.

use super::Capped;
use super::Expr;
use crate::geom::P2;
use crate::geom::Region;

pub const MAX_BARS: usize = 64;

fn axis(length: f64, count: f64, width: f64) -> Result<Vec<f64>, String> {
    if count.fract() != 0. || !(2.0..=MAX_BARS as f64).contains(&count) {
        return Err(format!("a lattice needs 2 to {MAX_BARS} bars along each axis"));
    }
    if !length.is_finite() || !(width > 0. && count * width < length) {
        return Err("the bars must have positive width and leave space between them".into());
    }
    let step = (length - width) / (count - 1.);
    let mut ticks = Vec::with_capacity(2 * count as usize);
    for i in 0..count as usize {
        let start = i as f64 * step;
        ticks.extend([start, start + width]);
    }
    if let Some(end) = ticks.last_mut() {
        *end = length;
    }
    Ok(ticks)
}

/// The first two expressions count bars in the directions of the two edges
/// of the profile. The third is the common bar width in millimetres.
pub(super) fn build<'a>(
    outline: &[Region],
    pattern: &'a [Expr; 3],
    num: &mut dyn FnMut(&'a Expr) -> Result<f64, String>,
) -> Result<(Region, Capped), String> {
    const RECT: &str = "a lattice needs one rectangular profile";
    let [profile] = outline else { return Err(RECT.into()) };
    let &[a, b, c, d] = profile.outer.as_slice() else { return Err(RECT.into()) };
    let (u, v) = (b - a, d - a);
    if !profile.holes.is_empty() || (b + v).dist(c) > 1e-5 || u.unit().dot(v.unit()).abs() > 1e-8 || u.cross(v) <= 0. {
        return Err(RECT.into());
    }
    let width = num(&pattern[2])?;
    let x = axis(u.length(), num(&pattern[0])?, width)?;
    let y = axis(v.length(), num(&pattern[1])?, width)?;
    let (u, v) = (u.unit(), v.unit());
    let (nx, ny) = (x.len(), y.len());
    let points: Vec<P2> = y.iter().flat_map(|&t| x.iter().map(move |&s| a + u * s + v * t)).collect();
    let outer = (0..nx - 1)
        .map(|i| points[i])
        .chain((0..ny - 1).map(|j| points[(j + 1) * nx - 1]))
        .chain((1..nx).rev().map(|i| points[(ny - 1) * nx + i]))
        .chain((1..ny).rev().map(|j| points[j * nx]))
        .collect();
    let mut holes = Vec::new();
    let mut tris = Vec::new();
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let k = j * nx + i;
            if i % 2 == 1 && j % 2 == 1 {
                holes.push(vec![points[k], points[k + nx], points[k + nx + 1], points[k + 1]]);
            } else {
                tris.extend([[k, k + 1, k + nx + 1], [k, k + nx + 1, k + nx]]);
            }
        }
    }
    Ok((Region { outer, holes }, (points, tris)))
}
