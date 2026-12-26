//! What `object::views` has for the crates below `openarchistudio-drawing`, which holds the rest of it.

use crate::geom::P2;
use crate::ids::Guid;
use crate::view3d::P3;

/// The side of the object an elevation shows, as Revit names them: Front shows its front (-y), looking north (+y).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    Back,
    Front,
    Left,
    Right,
}

impl Side {
    /// In the order the Project Browser lists them.
    pub const ALL: [Side; 4] = [Side::Back, Side::Front, Side::Left, Side::Right];

    /// Its English name: the elevation's.
    pub fn name(self) -> &'static str {
        match self {
            Side::Back => "Back",
            Side::Front => "Front",
            Side::Left => "Left",
            Side::Right => "Right",
        }
    }

    /// The way it looks, in plan.
    pub fn looking(self) -> P2 {
        match self {
            Side::Front => P2(0.0, 1.0),
            Side::Back => P2(0.0, -1.0),
            Side::Left => P2(1.0, 0.0),
            Side::Right => P2(-1.0, 0.0),
        }
    }

    /// Its picture's right, in plan: along its line, start to end.
    pub fn right(self) -> P2 {
        let l = self.looking();
        P2(l.1, -l.0)
    }
}

/// One of an object's views besides {3D}.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Which {
    Plan,
    Ceiling,
    Elevation(Side),
}

impl Which {
    /// Every view besides {3D}, as the Project Browser lists them: the plans, then the elevations.
    pub const ALL: [Which; 6] = [
        Which::Plan,
        Which::Ceiling,
        Which::Elevation(Side::Back),
        Which::Elevation(Side::Front),
        Which::Elevation(Side::Left),
        Which::Elevation(Side::Right),
    ];

    /// The way it looks along, in the object's axes, either way: up and down for the plans, level for an elevation.
    pub fn eye(self) -> P3 {
        match self {
            Which::Plan | Which::Ceiling => [0.0, 0.0, 1.0],
            Which::Elevation(side) => {
                let l = side.looking();
                [l.0, l.1, 0.0]
            }
        }
    }

    /// Whether it shows a plane of `normal` flat, looking straight at it (either side): what can be sketched on in it.
    pub fn faces(self, normal: P3) -> bool {
        let e = self.eye();
        let n = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        n > 0.0 && ((normal[0] * e[0] + normal[1] * e[1] + normal[2] * e[2]) / n).abs() > 1.0 - 1e-9
    }
}

/// A reference {3D} picks: a reference plane (a datum too), by the line it was drawn as; a reference line; or an edge of
/// form `usize` as drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reference3d {
    Plane(Guid),
    Line(Guid),
    Edge(usize),
}

/// How near the eye triangle `q` (its corners projected: pixel and nearness) is at pixel `p`, where it covers it.
pub fn depth_at(q: [(f64, f64, f64); 3], p: (f64, f64)) -> Option<f64> {
    if q.iter().any(|(x, y, z)| !(x.is_finite() && y.is_finite() && z.is_finite())) {
        return None;
    }
    let [a, b, c] = q;
    let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    if area.abs() < 1e-9 {
        return None;
    }
    let wb = ((p.0 - a.0) * (c.1 - a.1) - (p.1 - a.1) * (c.0 - a.0)) / area;
    let wc = ((b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)) / area;
    let wa = 1.0 - wb - wc;
    let e = -1e-9;
    (wa >= e && wb >= e && wc >= e).then_some(a.2 * wa + b.2 * wb + c.2 * wc)
}
