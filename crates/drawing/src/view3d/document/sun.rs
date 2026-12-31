//! Directional cast shadows. In light space a ray has constant XY and
//! increases in Z towards the sun. Both vector clipping and pixel queries
//! use the same visible geometry and light direction.

use super::Face;
use crate::graphics::Look;
use crate::graphics::Sun;
use crate::view3d::P3;
use crate::view3d::Projector;
use crate::view3d::Scene;
use crate::view3d::add;
use crate::view3d::cross;
use crate::view3d::dot;
use crate::view3d::mul;
use crate::view3d::sub;

const SIDE: usize = 96;

pub(in crate::view3d) struct Map {
    pub(in crate::view3d) settings: Sun,
    ray: P3,
    min: P3,
    cell: P3,
    pub(super) faces: Vec<Face>,
    bins: Vec<Vec<usize>>,
    large: Vec<usize>,
}

impl Map {
    pub(in crate::view3d) fn new(scene: &Scene, look: &Look, k: &Projector, cancelled: &dyn Fn() -> bool) -> Option<Self> {
        Self::within(scene, look, k, look.section_box(), cancelled)
    }
    pub(super) fn within(
        scene: &Scene,
        look: &Look,
        k: &Projector,
        bounds: Option<(P3, P3)>,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Self> {
        let settings = look.sun;
        if !settings.enabled() {
            return None;
        }
        let [x, y, z] = settings.direction();
        let mut map = Self {
            settings,
            ray: [x / z, y / z, 0.],
            min: [f64::INFINITY; 3],
            cell: [1.; 3],
            faces: Vec::new(),
            bins: vec![Vec::new(); SIDE * SIDE],
            large: Vec::new(),
        };
        let mut high = [f64::NEG_INFINITY; 3];

        for (i, t) in scene.tris.iter().enumerate() {
            if i % 2048 == 0 && cancelled() {
                return None;
            }
            // The solar map is binary. A transmitting material cannot be an
            // opaque blocker, even when the object asks to cast small details.
            // A graphical override, on the other hand, doesn't change the material.
            if !t.seen_in(look)
                || look.wire(t.owner)
                || t.clearness() > 0
                || scene.has_mask(&t)
                || !crate::object::visibility::Shadow::from_packed(t.vis).casts(t.alpha(look) > 0)
                || !look.forms_show(t.vis, false)
            {
                continue;
            }
            let mut add_face = |points: [P3; 3]| {
                let Some(f) = Face::new(points.map(|p| map.project(p))) else {
                    return;
                };
                for p in f.p {
                    for j in 0..2 {
                        map.min[j] = map.min[j].min(p[j]);
                        high[j] = high[j].max(p[j]);
                    }
                }
                map.faces.push(f);
            };
            if bounds.is_some() {
                super::cut(t.p, bounds, k, &mut add_face);
            } else {
                add_face(t.p);
            }
        }
        if map.faces.is_empty() {
            return None;
        }
        for (j, upper) in high.iter().take(2).enumerate() {
            map.cell[j] = SIDE as f64 / (upper - map.min[j]).max(1.);
        }
        for (i, face) in map.faces.iter().enumerate() {
            let [x0, y0, x1, y1] = map.rect(&face.p);
            if (1 + x1 - x0) * (1 + y1 - y0) > 256 {
                map.large.push(i);
                continue;
            }
            for y in y0..=y1 {
                for x in x0..=x1 {
                    map.bins[y * SIDE + x].push(i);
                }
            }
        }
        Some(map)
    }
    pub(super) fn direction(&self) -> P3 {
        [self.ray[0], self.ray[1], 1.]
    }
    pub(super) fn project(&self, p: P3) -> P3 {
        sub(p, mul(self.ray, p[2]))
    }
    pub(super) fn world(&self, p: P3) -> P3 {
        add(p, mul(self.ray, p[2]))
    }
    fn cell_at(&self, p: P3, axis: usize) -> usize {
        (((p[axis] - self.min[axis]) * self.cell[axis]) as usize).min(SIDE - 1)
    }
    fn rect(&self, p: &[P3]) -> [usize; 4] {
        let mut r = [SIDE, SIDE, 0, 0];
        for &v in p {
            for i in 0..2 {
                let a = self.cell_at(v, i);
                r[i] = r[i].min(a);
                r[i + 2] = r[i + 2].max(a);
            }
        }
        r
    }
    pub(super) fn candidates(&self, pts: &[P3], out: &mut Vec<usize>) {
        let [a, b, c, d] = self.rect(pts);
        out.clear();
        out.extend_from_slice(&self.large);
        for y in b..=d {
            for x in a..=c {
                out.extend_from_slice(&self.bins[y * SIDE + x]);
            }
        }
        out.sort_unstable();
        out.dedup();
        let lo = std::array::from_fn::<_, 3, _>(|j| pts.iter().map(|p| p[j]).fold(f64::INFINITY, f64::min));
        let hi = std::array::from_fn::<_, 2, _>(|j| pts.iter().map(|p| p[j]).fold(f64::NEG_INFINITY, f64::max));
        out.retain(|&i| {
            let f = &self.faces[i];
            !(f.p.iter().all(|p| p[2] <= lo[2] + 0.01)
                || (0..2).any(|j| f.p.iter().all(|p| p[j] <= lo[j]) || f.p.iter().all(|p| p[j] >= hi[j])))
        });
    }
    pub(in crate::view3d) fn occluded(&self, world: P3) -> bool {
        let p = self.project(world);
        self.bins[self.cell_at(p, 1) * SIDE + self.cell_at(p, 0)].iter().chain(&self.large).any(|&i| {
            let face = &self.faces[i];
            if dot(face.normal, sub(face.p[0], p)) < 0.01 {
                return false;
            }
            let [a, b, c] = face.p;
            let sign = cross(sub(b, a), sub(c, a))[2].signum();
            [(a, b), (b, c), (c, a)].into_iter().all(|(a, b)| sign * cross(sub(b, a), sub(p, a))[2] >= -1e-8)
        })
    }
}

/// Invert the projected depth as well as XY. A saved axonometry may use
/// stretched or oblique axes, so a transpose alone would move the shadow.
pub(in crate::view3d) fn unproject(k: &Projector, p: P3) -> P3 {
    let (z, q) = if let Some((f, e)) = k.eye {
        let z = e * p[2] / (e + p[2]);
        (z, (e - z) / f)
    } else {
        (p[2], 1. / k.scale)
    };
    let r = cross(k.up, k.back);
    let u = cross(k.back, k.right);
    let det = dot(r, k.right);
    add(add(k.target, mul(k.back, z)), add(mul(r, (p[0] - k.middle.0) * q / det), mul(u, (k.middle.1 - p[1]) * q / det)))
}
