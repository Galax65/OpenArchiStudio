//! Reduced copies for navigation only. Round shared corners to the same
//! grid and throw away collapsed triangles. Keep each surviving face's
//! original material and plane id. Picking always uses the source mesh.

use super::{Camera, Mesh, STRIDE, Vertex, Words, pack_vertices};
use std::ops::Range;

const GRID: f32 = 32.;
pub(super) const PIXELS: f32 = 16.;

fn reduce(src: &[Vertex], start: usize, lo: [f64; 3], hi: [f64; 3], max: usize) -> Option<Vec<Vertex>> {
    let step = (0..3).map(|i| (hi[i] - lo[i]) as f32).fold(0., f32::max) / GRID;
    if !step.is_finite() || step <= 0. {
        return None;
    }
    let mut out = Vec::new();
    for (n, tri) in src.as_chunks::<3>().0.iter().enumerate() {
        let [a, b, c] = tri.map(|v| std::array::from_fn::<_, 3, _>(|i| ((v.position[i] - lo[i] as f32) / step).round() as i32));
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        if (0..3).all(|i| u[i] * v[(i + 1) % 3] == v[i] * u[(i + 1) % 3]) {
            continue;
        }
        if out.len() + 3 > max {
            return None;
        }
        for (corner, p) in tri.iter().zip([a, b, c]) {
            let position = std::array::from_fn(|i| (lo[i] as f32 + p[i] as f32 * step).min(hi[i] as f32));
            out.push(Vertex { position, plane: (start / 3 + n + 1) as u32, ..*corner });
        }
    }
    (!out.is_empty()).then_some(out)
}

pub(super) fn append(mesh: &Mesh, bytes: &mut Words, limit: u64, cancel: &(dyn Fn() -> bool + Sync)) -> Option<Vec<Range<u32>>> {
    let mut ranges = vec![0..0; mesh.shapes.len()];
    let mut shared = std::collections::BTreeMap::new();
    let end = limit.min(bytes.len() as u64 + (16 << 20)).min(u32::MAX as u64 * STRIDE);
    for (index, (sh, &(lo, hi))) in mesh.shapes.iter().zip(&mesh.shape_boxes).enumerate() {
        if cancel() {
            return None;
        }
        if sh.instances.len() < 2 || sh.clear_from != sh.vertices.end || sh.vertices.len() < 1800 {
            continue;
        }
        let key = (sh.vertices.start, sh.vertices.end);
        if let Some(range) = shared.get(&key) {
            ranges[index] = Range::clone(range);
            continue;
        }
        let max = (end.saturating_sub(bytes.len() as u64) / STRIDE) as usize;
        if max < 3 {
            break;
        }
        let Some(copy) = reduce(&mesh.shape_vertices[sh.vertices.clone()], sh.vertices.start, lo, hi, max.min(sh.vertices.len() / 2))
        else {
            continue;
        };
        let first = (bytes.len() as u64 / STRIDE) as u32;
        let range = first..first + copy.len() as u32;
        bytes.extend_from_slice(&pack_vertices(&copy, cancel)?);
        shared.insert(key, range.clone());
        ranges[index] = range;
    }
    Some(ranges)
}

// Use one draw per shape even when nearby and distant copies mix. A single
// nearby copy keeps full detail for the entire draw.
pub(super) fn small(mesh: &Mesh, cam: &Camera, copies: impl Iterator<Item = Range<usize>>) -> bool {
    let view = mesh.view(cam);
    copies.flatten().all(|i| {
        let sphere = mesh.copy_spheres[i];
        let scale = if let Some(p) = view.perspective {
            let depth = mesh.nearness(cam, sphere);
            if depth <= 0. {
                return false;
            }
            f64::from(p.focal) / depth
        } else {
            f64::from(view.scale)
        };
        2. * sphere.1 * scale <= f64::from(PIXELS)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_faces_collapse_but_plane_and_material_survive() {
        let v = Vertex { position: [0.; 3], normal: [0., 0., 1.], face: [0., 0., 1.], color: 123, owner: 0, plane: 0, tex: 7 };
        let b = Vertex { position: [1., 0., 0.], ..v };
        let c = Vertex { position: [0., 1., 0.], ..v };
        let tiny = Vertex { position: [0.001, 0., 0.], ..v };
        let src = [v, tiny, c, v, b, c];
        let out = reduce(&src, 9, [0.; 3], [1.; 3], 3).unwrap();
        assert_eq!(out.len(), 3);
        assert!(out.iter().all(|p| p.plane == 5 && p.tex == 7 && p.color == 123));
        assert!(reduce(&src, 9, [0.; 3], [1.; 3], 2).is_none());
    }
}
