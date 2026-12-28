//! Shells: a surface that a profile sweeps along a line, round an axis or over to another profile, and the layers laid on it.
//! The profile stays a line with its arcs; what is drawn is built of flat panels, as many as `segments` says. Its outline
//! and its holes are drawn on planes of their own and pass through the shell square to them.

use crate::curves::Curve;
use crate::geom::P2;
use crate::model::Guid;
use crate::model::MAX_COORD;
use crate::view3d::P3;
use crate::view3d::add;
use crate::view3d::dot;
use crate::view3d::mul;
use crate::view3d::sub;
pub use body::Body;
pub use placed::middle;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;

pub mod body;

pub mod placed;

pub mod surface;

pub mod tool;

/// The most holes one shell has.
pub const MAX_HOLES: usize = 256;

/// The fewest and the most panels of a whole turn.
pub const SEGMENTS: std::ops::RangeInclusive<u16> = 12..=256;

/// The shallowest edge a shell is cut at, degrees from its surface.
pub const MIN_EDGE: f64 = 15.;

/// Lines and arcs one after another. A profile whose last point is its first is closed; an outline always is, and says each
/// point once.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Path {
    pub points: Vec<P2>,
    /// The degrees each piece turns, counter-clockwise positive; none where all are straight.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arcs: Vec<f64>,
}

impl Path {
    /// A profile's last point is its first.
    pub fn closes(&self) -> bool {
        self.points.len() > 2 && self.points.first().zip(self.points.last()).is_some_and(|(a, b)| a.dist(*b) < 1e-6)
    }

    pub fn curve(&self, outline: bool) -> Curve {
        Curve::Poly { points: self.points.clone(), arcs: self.arcs.clone(), closed: outline }
    }

    pub fn of(curve: &Curve) -> Option<Path> {
        let Curve::Poly { points, arcs, closed } = curve else { return None };
        let mut points = points.clone();
        if *closed && let Some(first) = points.first().copied() {
            points.push(first);
        }
        Some(Path { points, arcs: arcs.clone() })
    }

    pub fn length(&self) -> f64 {
        self.curve(false).length()
    }

    fn check(&self, who: &str, outline: bool) -> Result<(), String> {
        self.curve(outline).sound(who)
    }

    /// Mirrored across its own up axis.
    fn mirrored(&self) -> Path {
        Path { points: self.points.iter().map(|p| P2(-p.0, p.1)).collect(), arcs: self.arcs.iter().map(|a| -a).collect() }
    }

    fn scaled(&self, by: f64) -> Path {
        Path { points: self.points.iter().map(|p| *p * by).collect(), arcs: self.arcs.clone() }
    }
}

/// A plane in the shell's own axes that a line is drawn on: its origin, how far its x is turned from the shell's, counter-clockwise
/// from above, and how far it is tilted about that x: 0 lies flat, 90 stands upright.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sheet {
    #[serde(default)]
    pub at: P3,
    #[serde(default, skip_serializing_if = "zero")]
    pub angle: f64,
    #[serde(default, skip_serializing_if = "zero")]
    pub tilt: f64,
}

fn zero(v: &f64) -> bool {
    *v == 0.
}

fn right(v: &f64) -> bool {
    *v == 90.
}

fn square() -> f64 {
    90.
}

impl Sheet {
    pub fn frame(&self) -> Frame {
        Frame { origin: self.at, axes: turned(self.angle, self.tilt, 0.) }
    }

    /// The plane through `at` that `normal` stands on.
    pub fn facing(at: P3, normal: P3) -> Sheet {
        let level = normal[0].hypot(normal[1]);
        let tidy = |v: f64| (v.to_degrees() * 1e9).round() / 1e9 + 0.;
        let angle = if level < 1e-9 { 0. } else { tidy(normal[0].atan2(-normal[1])) };
        Sheet { at, angle, tilt: tidy(level.atan2(normal[2])) }
    }

    fn check(&self, who: &str) -> Result<(), String> {
        point(who, self.at)?;
        degrees(who, "angle", self.angle)?;
        degrees(who, "tilt", self.tilt)
    }

    fn mirrored(&self) -> Sheet {
        Sheet { at: [-self.at[0], self.at[1], self.at[2]], angle: -self.angle, tilt: self.tilt }
    }
}

/// An origin and the three axes about it, each a unit vector.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub origin: P3,
    pub axes: [P3; 3],
}

impl Frame {
    /// The point `p` of these axes, in those they are given in.
    pub fn out(&self, p: P3) -> P3 {
        add(self.origin, self.turn(p))
    }

    pub fn turn(&self, v: P3) -> P3 {
        let [x, y, z] = self.axes;
        add(add(mul(x, v[0]), mul(y, v[1])), mul(z, v[2]))
    }

    /// The point `p` in these axes.
    pub fn local(&self, p: P3) -> P3 {
        self.unturn(sub(p, self.origin))
    }

    pub fn unturn(&self, v: P3) -> P3 {
        self.axes.map(|a| dot(a, v))
    }

    /// The `angle`, `tilt` and `roll` a shell stands at to have these axes, which are right-handed.
    pub fn angles(&self) -> (f64, f64, f64) {
        let [x, y, z] = self.axes;
        let tidy = |v: f64| {
            let near = (v.to_degrees() * 1e9).round() / 1e9;
            if near == -180. { 180. } else { near + 0. }
        };
        let level = y[0].hypot(y[1]);
        // Its y upright, turning about it and about the vertical are the same.
        if level < 1e-9 {
            return (tidy(x[1].atan2(x[0])), 90f64.copysign(y[2]), 0.);
        }
        (tidy((-y[0]).atan2(y[1])), tidy(y[2].atan2(level)), tidy((-x[2]).atan2(z[2])))
    }
}

/// The axes turned `roll` degrees about their y, then `tilt` about their x, then `angle` about the vertical.
pub(crate) fn turned(angle: f64, tilt: f64, roll: f64) -> [P3; 3] {
    // A right angle leaves no dust behind.
    let turn = |degrees: f64| {
        let (s, c) = degrees.to_radians().sin_cos();
        if (degrees / 90.).fract() == 0. { (s.round(), c.round()) } else { (s, c) }
    };
    let ((sa, ca), (st, ct), (sr, cr)) = (turn(angle), turn(tilt), turn(roll));
    [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(|[x, y, z]| {
        let (x, z) = (x * cr + z * sr, z * cr - x * sr);
        let (y, z) = (y * ct - z * st, y * st + z * ct);
        [x * ca - y * sa, x * sa + y * ca, z]
    })
}

/// How the profile makes the surface. The profile is drawn in the shell's own upright plane: x to the right, z up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Sweep {
    /// Moved along a line, mm in the shell's own axes; one out of square with the profile makes a skewed or a rising shell.
    Extruded { along: P3 },
    /// Turned about the shell's own z, `turn` degrees counter-clockwise; 360 closes it.
    Revolved { turn: f64 },
    /// Joined by straight lines to a second profile, on a plane of its own.
    Ruled { second: Path, sheet: Sheet },
}

impl Default for Sweep {
    fn default() -> Self {
        Sweep::Extruded { along: [0., 1000., 0.] }
    }
}

impl Sweep {
    pub fn name(&self) -> &'static str {
        match self {
            Sweep::Extruded { .. } => "extruded",
            Sweep::Revolved { .. } => "revolved",
            Sweep::Ruled { .. } => "ruled",
        }
    }
}

/// How a shell's edges are cut, its ends' and those of its outline and holes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    /// Square to its surface.
    #[default]
    Perpendicular,
    /// Plumb, however the surface lies.
    Vertical,
    /// At `edge_angle` to its surface.
    Custom,
}

/// A closed line on a plane. What it keeps or cuts is what lies over it and under it, square to the plane.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cut {
    #[serde(default)]
    pub sheet: Sheet,
    pub path: Path,
}

/// A shell, Archicad's: see the module.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shell {
    /// Its type: how thick it is and its layers (`Types::shell`).
    #[serde(rename = "type")]
    pub type_name: String,
    pub level: Guid,
    /// How far its origin is over its level, mm.
    #[serde(default)]
    pub offset: f64,
    /// Its origin in plan, and how far its own axes are turned about the vertical, degrees.
    pub at: P2,
    #[serde(default, skip_serializing_if = "zero")]
    pub angle: f64,
    /// Turned first about its own y (`roll`), then about its own x (`tilt`), before `angle`: a shell that leans or lies down.
    #[serde(default, skip_serializing_if = "zero")]
    pub tilt: f64,
    #[serde(default, skip_serializing_if = "zero")]
    pub roll: f64,
    pub profile: Path,
    pub sweep: Sweep,
    /// Its body is to the left of its profile as that is drawn; flipped, to the right.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flip: bool,
    #[serde(default, skip_serializing_if = "perpendicular")]
    pub edge: Edge,
    #[serde(default = "square", skip_serializing_if = "right")]
    pub edge_angle: f64,
    /// The panels of a whole turn; none, as many as keep it smooth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segments: Option<u16>,
    /// What of the surface it keeps; none, all of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Cut>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Cut>,
    /// The elements whose bodies are cut out of it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub solid_cuts: Vec<Guid>,
    /// Its values of the project's parameters, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
}

fn perpendicular(edge: &Edge) -> bool {
    *edge == Edge::Perpendicular
}

fn point(who: &str, p: P3) -> Result<(), String> {
    if p.iter().any(|v| !v.is_finite() || v.abs() > MAX_COORD) {
        return Err(format!("{who}: a point isn't within {MAX_COORD} mm"));
    }
    Ok(())
}

fn degrees(who: &str, what: &str, v: f64) -> Result<(), String> {
    if !v.is_finite() || v.abs() > 360. {
        return Err(format!("{who}: its {what} is {v}°; it is within a whole turn either way"));
    }
    Ok(())
}

impl Shell {
    /// Its own axes, over its level's elevation.
    pub fn frame(&self, elevation: f64) -> Frame {
        Frame { origin: [self.at.0, self.at.1, elevation + self.offset], axes: turned(self.angle, self.tilt, self.roll) }
    }

    /// Whether its fields say a shell that can be built, `thickness` thick.
    pub fn check(&self, who: &str, thickness: f64) -> Result<(), String> {
        point(who, [self.at.0, self.at.1, self.offset])?;
        for (what, v) in [("angle", self.angle), ("tilt", self.tilt), ("roll", self.roll)] {
            degrees(who, what, v)?;
        }
        self.profile.check(&format!("{who}: its profile"), false)?;
        match &self.sweep {
            Sweep::Extruded { along } => point(who, *along)?,
            Sweep::Revolved { turn } => {
                degrees(who, "turn", *turn)?;
                if turn.abs() < 1. {
                    return Err(format!("{who}: it turns {turn}°; it turns a degree or more"));
                }
            }
            Sweep::Ruled { second, sheet } => {
                second.check(&format!("{who}: its second profile"), false)?;
                sheet.check(who)?;
            }
        }
        if let Some(n) = self.segments.filter(|n| !SEGMENTS.contains(n)) {
            return Err(format!("{who}: {n} panels to a whole turn; it takes {} to {}", SEGMENTS.start(), SEGMENTS.end()));
        }
        if !self.edge_angle.is_finite() || !(MIN_EDGE..=180. - MIN_EDGE).contains(&self.edge_angle) {
            return Err(format!("{who}: its edge angle is {}°; it is between {MIN_EDGE}° and {}°", self.edge_angle, 180. - MIN_EDGE));
        }
        if self.holes.len() > MAX_HOLES {
            return Err(format!("{who}: it has {} holes, more than {MAX_HOLES}", self.holes.len()));
        }
        for (what, cut) in self.outline.iter().map(|c| ("outline", c)).chain(self.holes.iter().map(|c| ("hole", c))) {
            cut.sheet.check(who)?;
            cut.path.check(&format!("{who}: its {what}"), true)?;
        }
        self.body(thickness, &[0., thickness]).map_err(|why| format!("{who}: {why}")).map(|_| ())
    }

    /// Its body in its own axes, `thickness` thick, a solid between each two of `depths`, mm from its reference surface.
    pub fn body(&self, thickness: f64, depths: &[f64]) -> Result<Body, String> {
        body::build(self, thickness, depths)
    }

    /// The area of its reference surface before anything is cut from it, its arcs measured as arcs, mm².
    pub(crate) fn whole_area(&self) -> Option<f64> {
        match &self.sweep {
            Sweep::Extruded { along } => {
                let area = |a: &crate::walls::Axis| match a.arc() {
                    // Out of square, an arc's strips lean each its own way.
                    Some(_) if along[0].abs() + along[2].abs() > 1e-9 => None,
                    Some(_) => Some(a.length() * along[1].abs()),
                    None => {
                        let d = a.end - a.start;
                        let n = crate::view3d::cross([d.0, 0., d.1], *along);
                        Some(dot(n, n).sqrt())
                    }
                };
                self.profile.curve(false).segments().iter().map(area).sum()
            }
            _ => None,
        }
    }

    /// Stands at `at` with its x along `angle`; mirrored, `angle` is where its x went, and it is its own mirror image.
    pub fn stand(&mut self, at: P2, angle: f64, mirrored: bool) {
        self.at = at;
        if !mirrored {
            self.angle = whole(angle);
            return;
        }
        // The image of its axes is left-handed: with its x turned round they are a shell's again, and it runs the other way.
        self.angle = whole(angle + 180.);
        self.roll = -self.roll;
        self.profile = self.profile.mirrored();
        self.flip = !self.flip;
        match &mut self.sweep {
            Sweep::Extruded { along } => along[0] = -along[0],
            Sweep::Revolved { turn } => *turn = -*turn,
            Sweep::Ruled { second, sheet } => (*second, *sheet) = (second.mirrored(), sheet.mirrored()),
        }
        for cut in self.outline.iter_mut().chain(&mut self.holes) {
            *cut = Cut { sheet: cut.sheet.mirrored(), path: cut.path.mirrored() };
        }
    }

    /// Every length of it, but its thickness and where it stands, `by` as much.
    pub fn scale(&mut self, by: f64) {
        self.profile = self.profile.scaled(by);
        match &mut self.sweep {
            Sweep::Extruded { along } => *along = mul(*along, by),
            Sweep::Revolved { .. } => {}
            Sweep::Ruled { second, sheet } => (*second, sheet.at) = (second.scaled(by), mul(sheet.at, by)),
        }
        for cut in self.outline.iter_mut().chain(&mut self.holes) {
            cut.path = cut.path.scaled(by);
            cut.sheet.at = mul(cut.sheet.at, by);
        }
    }
}

/// An angle within half a turn either way.
fn whole(degrees: f64) -> f64 {
    let turned = (degrees + 180.).rem_euclid(360.) - 180.;
    if turned == -180. { 180. } else { turned }
}

#[cfg(test)]
mod tests;
