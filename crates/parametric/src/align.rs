//! What `align` has for the crates below `openarchistudio-model`, which holds the rest of it.

use crate::geom::P2;
use crate::model::Line;
use crate::model::TOL;

/// A turn around the target line's midpoint, then the shortest translation onto the reference.
/// Parallel lines pointing in opposite directions do not cause a half turn.
pub struct Placement {
    pub(crate) about: P2,
    pub angle: f64,
    pub by: P2,
}

impl Placement {
    pub fn new(reference: Line, line: Line) -> Result<Self, String> {
        if reference.0.dist(reference.1) <= TOL || line.0.dist(line.1) <= TOL {
            return Err("align: a reference or target line has no length".into());
        }
        let (u, v) = ((reference.1 - reference.0).unit(), (line.1 - line.0).unit());
        let angle = (v.cross(u).atan2(v.dot(u)).to_degrees() + 90.0).rem_euclid(180.0) - 90.0;
        let about = (line.0 + line.1) * 0.5;
        let n = u.perp();
        Ok(Self { about, angle, by: n * (reference.0 - about).dot(n) })
    }

    /// The Object Editor's Align of a line that turns: about where it crosses the reference when it reaches it there, else
    /// about its end nearer the crossing, then slid square onto the reference. Already parallel, it only slides.
    pub fn onto(reference: Line, line: Line) -> Result<Self, String> {
        let mut p = Self::new(reference, line)?;
        let (u, v) = ((reference.1 - reference.0).unit(), line.1 - line.0);
        let across = v.cross(u);
        if across.abs() > 1e-12 {
            // Along the line from its start to the reference's line, as a share of its length.
            let s = (reference.0 - line.0).cross(u) / across;
            p.about = line.0 + v * s.clamp(0.0, 1.0);
            let n = u.perp();
            p.by = n * (reference.0 - p.about).dot(n);
        }
        Ok(p)
    }

    pub fn map(&self, q: P2) -> P2 {
        let (s, c) = self.angle.to_radians().sin_cos();
        let d = q - self.about;
        crate::commands::micron(self.about + P2(d.0 * c - d.1 * s, d.0 * s + d.1 * c) + self.by)
    }
}
