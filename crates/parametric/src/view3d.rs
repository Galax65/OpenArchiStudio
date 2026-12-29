//! What `view3d` has for the crates below `openarchistudio-drawing`, which holds the rest of it.

use crate::geom::P2;
use crate::walls::Plane;
pub use openarchistudio_formats::view3d::*;

/// The width of the film a lens's focal length is given for, mm: a 35 mm camera's, whose frame is 36 mm across.
pub const FILM: f64 = 36.0;

/// The shortest and longest lenses a perspective view takes, mm.
pub const MIN_LENS: f64 = 10.0;

pub const MAX_LENS: f64 = 600.0;

/// How far in front of the eye a perspective picture begins, mm: what is nearer is cut away, on the processor and the card.
pub const NEAR: f64 = 10.0;

/// Where the 3D view looks from, and how much of the model its picture holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Degrees counter-clockwise from east, around the model, of where it looks from.
    pub azimuth: f64,
    /// Degrees above the horizon it looks down from, within ±89.
    pub elevation: f64,
    /// Pixels per mm: at the target, in perspective.
    pub scale: f64,
    /// The model point in the middle of the picture.
    pub target: P3,
    pub width: u32,
    pub height: u32,
    /// In perspective, the focal length of the lens it looks through: mm on a 35 mm camera, whose film ([`FILM`]) is the
    /// picture's width. None for a parallel (axonometric) view. The eye stands back from the target as far as makes `scale`
    /// true there, so orbiting turns it about the target, panning carries both, and zooming walks it in.
    pub lens: Option<f64>,
}

/// A camera's projection, its axes worked out once for the many points of a picture.
#[derive(Clone, Copy)]
pub struct Projector {
    pub back: P3,
    pub right: P3,
    pub up: P3,
    pub target: P3,
    pub middle: (f64, f64),
    pub scale: f64,
    /// In perspective: the focal length in px, and how far the eye is from the target, mm.
    pub eye: Option<(f64, f64)>,
}

impl Projector {
    /// The pixel `p` shows at, and how near the camera it is (larger is nearer): mm toward the camera from the target in a
    /// parallel view; in perspective, `d² / a - d` for a point `a` in front of an eye `d` from the target, which is as near as
    /// that is at the target and, as `1 / a` is, runs straight across the picture of a plane. Behind the eye, not a number.
    pub fn at(&self, p: P3) -> (f64, f64, f64) {
        let d = sub(p, self.target);
        let (x, y, z) = (dot(d, self.right), dot(d, self.up), dot(d, self.back));
        match self.eye {
            None => (self.middle.0 + x * self.scale, self.middle.1 - y * self.scale, z),
            Some((f, e)) => {
                let ahead = e - z;
                if ahead.is_nan() || ahead <= 0.0 {
                    return (f64::NAN, f64::NAN, f64::NEG_INFINITY);
                }
                (self.middle.0 + x * f / ahead, self.middle.1 - y * f / ahead, e * e / ahead - e)
            }
        }
    }

    /// [`Camera::in_front`], through this projector.
    pub fn line_in_front(&self, a: P3, b: P3) -> Option<[P3; 2]> {
        let (da, db) = (self.ahead(a) - NEAR, self.ahead(b) - NEAR);
        match (da >= 0.0, db >= 0.0) {
            (true, true) => Some([a, b]),
            (false, false) => None,
            _ => {
                let cut = add(a, mul(sub(b, a), da / (da - db)));
                Some(if da >= 0.0 { [a, cut] } else { [cut, b] })
            }
        }
    }

    pub fn scale_at(&self, p: P3) -> f64 {
        self.px_per_mm(self.ahead(p))
    }

    /// How far in front of the eye `p` is, mm; infinitely, in a parallel view.
    pub fn ahead(&self, p: P3) -> f64 {
        self.eye.map_or(f64::INFINITY, |(_, e)| e - dot(sub(p, self.target), self.back))
    }

    /// How many pixels a millimetre takes across the picture `ahead` mm in front of the eye: the same everywhere in a parallel
    /// view.
    pub fn px_per_mm(&self, ahead: f64) -> f64 {
        match self.eye {
            None => self.scale,
            Some((f, _)) => f / ahead,
        }
    }

    /// The parts of triangle `p` at least [`NEAR`] in front of the eye, each as the weights of its corners on `p`'s: the
    /// triangle itself where it all is, none where none of it is.
    pub fn in_front(&self, p: &[P3; 3]) -> ([[P3; 3]; 2], usize) {
        const ONE: [P3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let ahead = p.map(|q| self.ahead(q) - NEAR);
        if ahead.iter().all(|a| *a >= 0.0) {
            return ([ONE, ONE], 1);
        }
        // Sutherland and Hodgman's clipping, to one plane: three corners in, four at most out.
        let mut ring: [P3; 4] = [[0.0; 3]; 4];
        let mut n = 0;
        for k in 0..3 {
            let (j, a, b) = ((k + 1) % 3, ahead[k], ahead[(k + 1) % 3]);
            if a >= 0.0 {
                ring[n.min(3)] = ONE[k];
                n += 1;
            }
            if (a >= 0.0) != (b >= 0.0) && (a - b).abs() > 0.0 {
                let t = a / (a - b);
                ring[n.min(3)] = std::array::from_fn(|i| ONE[k][i] * (1.0 - t) + ONE[j][i] * t);
                n += 1;
            }
        }
        match n {
            3 => ([[ring[0], ring[1], ring[2]], ONE], 1),
            4 => ([[ring[0], ring[1], ring[2]], [ring[0], ring[2], ring[3]]], 2),
            _ => ([ONE, ONE], 0),
        }
    }
}

impl Camera {
    /// Toward the camera, and the picture's right and up, in the model.
    pub fn axes(&self) -> (P3, P3, P3) {
        let (a, e) = (self.azimuth.to_radians(), self.elevation.clamp(-90.0, 90.0).to_radians());
        let back = [e.cos() * a.cos(), e.cos() * a.sin(), e.sin()];
        let right = [-a.sin(), a.cos(), 0.0];
        (back, right, cross(back, right))
    }

    pub fn projector(&self) -> Projector {
        let (back, right, up) = self.axes();
        let eye = self.focal().zip(self.eye_distance());
        let middle = (f64::from(self.width) / 2.0, f64::from(self.height) / 2.0);
        Projector { back, right, up, target: self.target, middle, scale: self.scale, eye }
    }

    /// In perspective, the lens's focal length in px.
    pub fn focal(&self) -> Option<f64> {
        let lens = self.lens.filter(|l| l.is_finite() && *l > 0.0)?;
        Some(f64::from(self.width.max(1)) * lens / FILM)
    }

    /// In perspective, how far the eye is from the target, mm.
    pub fn eye_distance(&self) -> Option<f64> {
        Some(self.focal()? / self.scale.max(1e-12))
    }

    /// In perspective, where the eye is.
    pub fn eye(&self) -> Option<P3> {
        let (back, ..) = self.axes();
        Some(add(self.target, mul(back, self.eye_distance()?)))
    }

    /// In perspective, how high the eye is, mm.
    pub fn eye_elevation(&self) -> Option<f64> {
        Some(self.eye()?[2])
    }

    /// The eye raised or lowered to height `z` (in perspective; a parallel view is as it was), looking at the same target from
    /// as far across the plan: it looks down, or up, the more for it.
    pub fn with_eye_elevation(self, z: f64) -> Camera {
        let (Some(eye), Some(f)) = (self.eye(), self.focal()) else { return self };
        if !z.is_finite() {
            return self;
        }
        let across = (eye[0] - self.target[0]).hypot(eye[1] - self.target[1]).max(1e-6);
        let elevation = (z - self.target[2]).atan2(across).to_degrees().clamp(-89.0, 89.0);
        let d = across / elevation.to_radians().cos();
        Camera { elevation, scale: (f / d).clamp(1e-6, 50.0), ..self }
    }

    /// The picture made `width` by `height` px, through `lens` (none for a parallel view). In perspective the eye stays where
    /// it stood, so a wider picture or a longer lens takes in less round the target; a parallel view keeps its scale, and
    /// one turned to perspective keeps it at the target.
    pub fn sized(self, width: u32, height: u32, lens: Option<f64>) -> Camera {
        let next = Camera { width, height, lens, ..self };
        match (self.eye_distance(), next.focal()) {
            (Some(d), Some(f)) => Camera { scale: (f / d).clamp(1e-6, 50.0), ..next },
            _ => next,
        }
    }

    /// The camera that stands at `eye`, looking at `target`, through `lens`, into a picture `width` by `height` px: the
    /// exact view of [`ViewCamera`](crate::model::ViewCamera) (its eye and target), so `eye()` is `eye` and `target` is
    /// `target` — the render path for a camera view. Its azimuth and elevation are the direction from the eye to the
    /// target, as [`axes`](Self::axes) reads them.
    pub fn at(eye: P3, target: P3, lens: f64, width: u32, height: u32) -> Camera {
        let lens = lens.clamp(MIN_LENS, MAX_LENS);
        let back = sub(eye, target);
        let d = dot(back, back).sqrt().max(1e-9);
        let back = mul(back, 1.0 / d);
        // The angle of `back`, as axes() rebuilds it: up within ±89°, and round from east.
        let elevation = back[2].clamp(-1.0, 1.0).asin().to_degrees().clamp(-89.0, 89.0);
        let azimuth = back[1].atan2(back[0]).to_degrees();
        let f = f64::from(width.max(1)) * lens / FILM;
        let scale = (f / d).clamp(1e-6, 50.0);
        Camera { azimuth, elevation, scale, target, width, height, lens: Some(lens) }
    }

    /// The pixel `p` shows at, and how near the camera it is (larger is nearer): mm toward the camera from the target in a
    /// parallel view, and as near as that at the target in perspective (where it is `d² / a - d` for a point `a` in front of
    /// an eye `d` from the target, which runs straight across the picture of a plane). Behind the eye, not a number.
    pub fn project(&self, p: P3) -> (f64, f64, f64) {
        self.projector().at(p)
    }

    /// The model point that pixel `(x, y)` shows at nearness `z`, as [`project`](Self::project) gives it.
    pub fn point_at(&self, (x, y): (f64, f64), z: f64) -> P3 {
        let (back, ..) = self.axes();
        let p = self.unproject((x, y));
        match (self.eye(), self.eye_distance()) {
            (Some(eye), Some(d)) => add(eye, mul(sub(p, eye), d / (z + d))),
            _ => add(p, mul(back, z)),
        }
    }

    /// Toward the camera from `p`: from anywhere the same way in a parallel view, toward the eye in perspective.
    pub fn toward(&self, p: P3) -> P3 {
        match self.eye() {
            Some(eye) => sub(eye, p),
            None => self.axes().0,
        }
    }

    /// What of the line from `a` to `b` is at least [`NEAR`] in front of the eye: all of it in a parallel view.
    pub fn in_front(&self, a: P3, b: P3) -> Option<[P3; 2]> {
        self.projector().line_in_front(a, b)
    }

    /// How much nearer, in nearness as [`project`](Self::project) gives it, a surface may be than a line at nearness `z` and
    /// leave it showing: `px` pixels' worth, which in perspective is less the further off it is.
    pub fn slack(&self, px: f64, z: f64) -> f64 {
        let base = px / self.scale.max(1e-9);
        match self.eye_distance() {
            Some(d) => base * (1.0 + z / d).max(0.0),
            None => base,
        }
    }

    /// The point at pixel `(x, y)` on the horizontal plane at height `z`; none where the view is
    /// level with it, or in perspective where the plane is behind the eye there.
    pub fn on_plane(&self, at: (f64, f64), z: f64) -> Option<P3> {
        let (back, ..) = self.axes();
        let p = self.unproject(at);
        let (from, along) = match self.eye() {
            Some(eye) => (eye, unit(sub(p, eye))),
            None => (p, back),
        };
        let t = (z - from[2]) / along[2];
        (along[2].abs() > 1e-9 && t.is_finite() && (self.lens.is_none() || t > 0.0)).then(|| add(from, mul(along, t)))
    }

    /// The point at pixel `(x, y)` on `plane`, level or sloped; none where the view runs along it, or in perspective where it
    /// is behind the eye there.
    pub fn on_slope(&self, at: (f64, f64), plane: Plane) -> Option<P3> {
        let (back, ..) = self.axes();
        let p = self.unproject(at);
        let (from, along) = match self.eye() {
            Some(eye) => (eye, unit(sub(p, eye))),
            None => (p, back),
        };
        // Along the ray, the height left over the plane falls by `rate` a mm.
        let rate = along[2] - plane.g.0 * along[0] - plane.g.1 * along[1];
        let t = (plane.at(P2(from[0], from[1])) - from[2]) / rate;
        (rate.abs() > 1e-9 && t.is_finite() && (self.lens.is_none() || t > 0.0)).then(|| add(from, mul(along, t)))
    }

    /// The model point at pixel `at`, `z` toward the camera from the plane through the target (as `project` says it).
    pub fn at_depth(&self, at: (f64, f64), z: f64) -> P3 {
        let (back, ..) = self.axes();
        add(self.unproject(at), mul(back, z))
    }

    /// The point at pixel `(x, y)` on the plane through `origin` square to `normal`; none where the view is edge-on to it, or
    /// in perspective where the plane is behind the eye there.
    pub fn on(&self, at: (f64, f64), origin: P3, normal: P3) -> Option<P3> {
        let (back, ..) = self.axes();
        let p = self.unproject(at);
        let (from, along) = match self.eye() {
            Some(eye) => (eye, unit(sub(p, eye))),
            None => (p, back),
        };
        let facing = dot(along, normal);
        let t = dot(sub(origin, from), normal) / facing;
        (facing.abs() > 1e-9 && t.is_finite() && (self.lens.is_none() || t > 0.0)).then(|| add(from, mul(along, t)))
    }

    /// The model point at pixel `(x, y)` on the plane through the target, square to the view.
    pub fn unproject(&self, (x, y): (f64, f64)) -> P3 {
        let (_, right, up) = self.axes();
        let (dx, dy) = ((x - f64::from(self.width) / 2.0) / self.scale, (y - f64::from(self.height) / 2.0) / self.scale);
        add(self.target, sub(mul(right, dx), mul(up, dy)))
    }

    /// Turned `around` degrees about the target and raised `up` degrees. The azimuth stays within
    /// (-180, 180].
    pub fn orbit(self, around: f64, up: f64) -> Camera {
        let a = (self.azimuth + around).rem_euclid(360.0);
        Camera { azimuth: if a > 180.0 { a - 360.0 } else { a }, elevation: (self.elevation + up).clamp(-89.0, 89.0), ..self }
    }

    /// Moved so the model point under pixel `from` comes under pixel `to`: in perspective, the point on the plane through
    /// the target.
    pub fn pan(self, from: (f64, f64), to: (f64, f64)) -> Camera {
        Camera { target: add(self.target, sub(self.unproject(from), self.unproject(to))), ..self }
    }

    /// Zoomed by `factor` about pixel `at`, which keeps its model point (in perspective, on the plane through the target,
    /// which the eye walks toward).
    pub fn zoom(self, factor: f64, at: (f64, f64)) -> Camera {
        let p = self.unproject(at);
        let zoomed = Camera { scale: (self.scale * factor).clamp(1e-6, 50.0), ..self };
        zoomed.pan(zoomed.project_xy(p), at)
    }

    /// Turned as [`orbit`](Self::orbit) turns it, but about `pivot` rather than the target: the whole camera turns round
    /// `pivot` as its axes turn, so `pivot` stays on the pixel it showed at, in perspective too.
    pub fn orbit_about(self, around: f64, up: f64, pivot: P3) -> Camera {
        let turned = self.orbit(around, up);
        let ((b0, r0, u0), (b1, r1, u1)) = (self.axes(), turned.axes());
        let v = sub(self.target, pivot);
        let target = add(pivot, add(add(mul(b1, dot(v, b0)), mul(r1, dot(v, r0))), mul(u1, dot(v, u0))));
        if target.iter().all(|x| x.is_finite()) { Camera { target, ..turned } } else { turned }
    }

    /// Zoomed by `factor` toward `pivot`, which stays on the pixel it showed at: everything closes in on it, the target and
    /// (in perspective) the eye, as [`zoom`](Self::zoom) closes in on the point on the plane through the target.
    pub fn zoom_about(self, factor: f64, pivot: P3) -> Camera {
        let scale = (self.scale * factor).clamp(1e-6, 50.0);
        let k = scale / self.scale;
        let target = add(pivot, mul(sub(self.target, pivot), 1.0 / k));
        if k.is_finite() && k > 0.0 && target.iter().all(|x| x.is_finite()) { Camera { scale, target, ..self } } else { self }
    }

    /// Flown, as the 3D view's fly mode moves it: turned `around` degrees and up `up` degrees about the eye (the target about
    /// the target in a parallel view), as [`orbit`](Self::orbit) turns its axes, so the eye stands still and looks elsewhere;
    /// then carried `step` mm: forward where it now looks, to the picture's right, and straight up. The eye and the target go
    /// together, so it sees as far as before.
    pub fn flown(self, step: P3, around: f64, up: f64) -> Camera {
        let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
        let (around, up) = (finite(around), finite(up));
        let turned = self.orbit_about(around, up, self.eye().unwrap_or(self.target));
        let (back, right, _) = turned.axes();
        let [ahead, aside, rise] = step.map(finite);
        let moved = add(add(mul(back, -ahead), mul(right, aside)), [0.0, 0.0, rise]);
        let target = add(turned.target, moved);
        if target.iter().all(|x| x.is_finite() && x.abs() < 1e12) { Camera { target, ..turned } } else { turned }
    }

    /// How far, mm, a drag on the picture from pixel `from` to pixel `to` moves model point `at` along the model's axis `axis`
    /// (0 for x, 1 for y, 2 for z): the drag's part along that axis as the picture shows it there. None where the axis points
    /// at the camera.
    pub fn along(&self, axis: usize, at: P3, from: (f64, f64), to: (f64, f64)) -> Option<f64> {
        let unit: P3 = std::array::from_fn(|i| if i == axis { 1.0 } else { 0.0 });
        // In perspective, a mm along the axis shows shorter the further off it is: the point on the axis through `at` nearest
        // the line from the eye through each pixel, so what is dragged stays under the pointer.
        if let Some(eye) = self.eye() {
            let on_axis = |q: (f64, f64)| {
                let ray = sub(self.unproject(q), eye);
                let (b, c, w) = (dot(unit, ray), dot(ray, ray), sub(at, eye));
                let square = c - b * b;
                (axis < 3 && square > 1e-9 * c).then(|| (b * dot(ray, w) - c * dot(unit, w)) / square)
            };
            return Some(on_axis(to)? - on_axis(from)?).filter(|d| d.is_finite());
        }
        let (o, e) = (self.project_xy(at), self.project_xy(add(at, unit)));
        let (dx, dy) = (e.0 - o.0, e.1 - o.1);
        let shown = dx * dx + dy * dy;
        // Less than a twentieth of a pixel for 100 m: square to the picture.
        if axis < 3 && shown > (0.05 / 1e5f64).powi(2) { Some(((to.0 - from.0) * dx + (to.1 - from.1) * dy) / shown) } else { None }
    }

    fn project_xy(&self, p: P3) -> (f64, f64) {
        let (x, y, _) = self.project(p);
        (x, y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flown_camera_turns_about_its_eye_and_moves_where_it_looks() {
        let near = |a: P3, b: P3| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        let cam = Camera::at([0.0, -10_000.0, 1_600.0], [0.0, 0.0, 1_600.0], 35.0, 800, 600);
        let eye = cam.eye().unwrap();
        // Turned: the eye stays where it stands, and it looks to its right (east, from looking north).
        let turned = cam.flown([0.0; 3], -90.0, 0.0);
        assert!(near(turned.eye().unwrap(), eye), "{:?} moved from {eye:?}", turned.eye());
        let looks = sub(turned.target, eye);
        assert!(looks[0] > 9_000.0 && looks[1].abs() < 1e-6, "looks along {looks:?}");
        // Looking up: the target rises above the eye.
        assert!(cam.flown([0.0; 3], 0.0, -20.0).target[2] > 1_600.0 + 1_000.0);
        // Forward 1 m, right 0.5 m and up 0.2 m: the eye and the target go together.
        let moved = cam.flown([1_000.0, 500.0, 200.0], 0.0, 0.0);
        assert!(near(moved.eye().unwrap(), [500.0, -9_000.0, 1_800.0]), "{:?}", moved.eye());
        assert!(near(moved.target, [500.0, 1_000.0, 1_800.0]), "{:?}", moved.target);
        assert!((moved.eye_distance().unwrap() - cam.eye_distance().unwrap()).abs() < 1e-6);
        // What isn't a number moves nothing.
        assert_eq!(cam.flown([f64::NAN, f64::INFINITY, 0.0], f64::NAN, 0.0), cam);
    }
}
