//! What a front end draws a shell with: the clicks its tool takes, its profile on the upright plane it is drawn in, and its
//! outline and holes as lines in plan.

use super::Cut;
use super::Path;
use super::Sheet;
use super::Shell;
use super::Sweep;
use crate::curves;
use crate::curves::Curve;
use crate::geom;
use crate::geom::P2;
use crate::handles::Handle;
use crate::model::Model;
use crate::model::TOL;
use crate::sketch;
use crate::sketch::SketchLine;
use crate::view3d::P3;
use crate::view3d::add;
use crate::view3d::dot;
use crate::view3d::mul;
use crate::view3d::sub;
use crate::workplane;
use openarchistudio_i18n::msg;

/// How the clicks of the Shell tool make a shell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Method {
    /// The profile's start and end, then how far across it is extruded.
    #[default]
    Extruded,
    /// The axis, then how far out the profile goes and the way it starts.
    Revolved,
    /// The start and end of one profile, then of the other.
    Ruled,
}

/// The profile the clicks give a line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    Flat,
    Slanted,
    #[default]
    Arched,
}

impl Method {
    pub const ALL: [Method; 3] = [Method::Extruded, Method::Revolved, Method::Ruled];

    pub fn name(self) -> &'static str {
        match self {
            Method::Extruded => msg!("Extruded"),
            Method::Revolved => msg!("Revolved"),
            Method::Ruled => msg!("Ruled"),
        }
    }

    pub fn clicks(self) -> usize {
        match self {
            Method::Extruded => 3,
            Method::Revolved => 2,
            Method::Ruled => 4,
        }
    }
}

impl Shape {
    pub const ALL: [Shape; 3] = [Shape::Arched, Shape::Slanted, Shape::Flat];

    pub fn name(self) -> &'static str {
        match self {
            Shape::Flat => msg!("Flat"),
            Shape::Slanted => msg!("Slanted"),
            Shape::Arched => msg!("Arched"),
        }
    }
}

/// The Shell tool as it is set: how high the profile rises, mm, and how far a revolved one turns, degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawn {
    pub method: Method,
    pub shape: Shape,
    pub rise: f64,
    pub turn: f64,
}

impl Drawn {
    /// The shell the clicks make, its type and level still to be given.
    pub fn shell(&self, clicks: &[P2]) -> Result<Shell, String> {
        let apart = |a: P2, b: P2| if a.dist(b) > TOL { Ok(a.dist(b)) } else { Err("the points are too close to each other".to_string()) };
        let of = |at: P2, way: P2, profile: Path, sweep: Sweep| Shell {
            at,
            angle: degrees(way),
            profile,
            sweep,
            edge_angle: 90.,
            ..Shell::default()
        };
        match (self.method, clicks) {
            (Method::Extruded, &[a, b, c, ..]) => {
                let length = apart(a, b)?;
                let across = (c - a).dot((b - a).unit().perp());
                if across.abs() <= TOL {
                    return Err("the points are too close to each other".into());
                }
                Ok(of(a, b - a, self.over(length)?, Sweep::Extruded { along: [0., across, 0.] }))
            }
            (Method::Revolved, &[a, b, ..]) => {
                let radius = apart(a, b)?;
                // Half of what stands over the whole width, from the axis out.
                let arcs = match self.shape {
                    Shape::Arched => vec![-2. * self.up()?.atan2(radius).to_degrees()],
                    _ => Vec::new(),
                };
                let top = if self.shape == Shape::Flat { 0. } else { self.up()? };
                Ok(of(a, b - a, Path { points: vec![P2(0., top), P2(radius, 0.)], arcs }, Sweep::Revolved { turn: self.turn }))
            }
            (Method::Ruled, &[a, b, c, d, ..]) => {
                let (first, second) = (apart(a, b)?, apart(c, d)?);
                let mut far = self.over(second)?;
                // Clicked round about, it runs back: joined so that the two don't cross.
                let (start, end) = if (b - a).dot(d - c) < 0. {
                    far.points = far.points.iter().rev().map(|p| P2(second - p.0, p.1)).collect();
                    (d, c)
                } else {
                    (c, d)
                };
                let (x, y) = ((b - a).unit(), (b - a).unit().perp());
                let to = P2((start - a).dot(x), (start - a).dot(y));
                let sheet = Sheet { at: [to.0, to.1, 0.], angle: degrees(end - start) - degrees(b - a), tilt: 90. };
                Ok(of(a, b - a, self.over(first)?, Sweep::Ruled { second: far, sheet }))
            }
            _ => Err("it takes more points".into()),
        }
    }

    fn up(&self) -> Result<f64, String> {
        if self.rise.is_finite() && self.rise > TOL { Ok(self.rise) } else { Err("its height is more than 0".into()) }
    }

    /// The profile over a line `length` long.
    fn over(&self, length: f64) -> Result<Path, String> {
        let (end, arcs) = match self.shape {
            Shape::Flat => (0., Vec::new()),
            Shape::Slanted => (self.up()?, Vec::new()),
            Shape::Arched => (0., vec![-4. * (2. * self.up()?).atan2(length).to_degrees()]),
        };
        Ok(Path { points: vec![P2(0., 0.), P2(length, end)], arcs })
    }
}

fn degrees(way: P2) -> f64 {
    way.1.atan2(way.0).to_degrees()
}

/// The lines and arcs of `path`, one line of a sketch each, every point put where `f` says.
fn lines(path: &Path, outline: bool, f: impl Fn(P2) -> P2) -> Vec<SketchLine> {
    curves::explode(&path.curve(outline)).into_iter().map(|c| SketchLine::from(c.map(&f))).collect()
}

/// The lines of a sketch that meet end to end, as chains; a curve that is no arc in the straight pieces it is drawn in.
fn chains(lines: &[SketchLine]) -> Result<Vec<Curve>, String> {
    let mut left: Vec<Curve> = lines
        .iter()
        .map(|l| match &l.curve {
            Curve::Poly { .. } => l.curve.clone(),
            &Curve::Circle { centre, radius: r } => {
                let points = [P2(r, 0.), P2(0., r), P2(-r, 0.), P2(0., -r)].map(|p| centre + p).to_vec();
                Curve::Poly { points, arcs: vec![90.; 4], closed: true }
            }
            _ => Curve::Poly { points: l.points(), arcs: Vec::new(), closed: false },
        })
        .collect();
    let mut out = Vec::new();
    while let Some(mut chain) = left.pop() {
        while !chain.is_closed() && chain.start().dist(chain.end()) > TOL {
            let meets = |c: &Curve| {
                !c.is_closed() && [c.start(), c.end()].iter().any(|p| p.dist(chain.start()) <= TOL || p.dist(chain.end()) <= TOL)
            };
            let Some(k) = left.iter().position(meets) else { break };
            let next = left.remove(k);
            chain = curves::join(&[chain, next]).ok_or("Join the lines end to end, with no gaps and no branches")?;
        }
        out.push(chain);
    }
    Ok(out)
}

/// A chain that comes back to its start, as an outline says it: each point once.
fn ring(chain: Curve) -> Option<Path> {
    let Curve::Poly { mut points, arcs, closed } = chain else { return None };
    if !closed && points.first().zip(points.last()).is_some_and(|(a, b)| points.len() > 2 && a.dist(*b) <= TOL) {
        points.pop();
    } else if !closed {
        return None;
    }
    Some(Path { points, arcs })
}

impl Shell {
    /// The plane its profile is drawn on where it stands, seen with its body going away from it.
    pub fn profile_plane(&self, m: &Model) -> workplane::Frame {
        let f = self.frame(m.elevation(self.level));
        workplane::Frame { origin: f.origin, normal: mul(f.axes[1], -1.) }
    }

    /// Its profile as the lines of a sketch on [`Shell::profile_plane`].
    pub fn profile_lines(&self, m: &Model) -> Vec<SketchLine> {
        let (f, plane) = (self.frame(m.elevation(self.level)), self.profile_plane(m));
        lines(&self.profile, false, |p| plane.coordinates(f.out([p.0, 0., p.1])))
    }

    /// The profile a sketch on [`Shell::profile_plane`] draws: one line end to end, running the way it did.
    pub fn profile_drawn(&self, m: &Model, sketch: &[SketchLine]) -> Result<Path, String> {
        let mut chains = chains(sketch)?;
        let (Some(chain), None) = (chains.pop(), chains.pop()) else {
            return Err("A shell's profile is one line, its pieces joined end to end".into());
        };
        let (f, plane) = (self.frame(m.elevation(self.level)), self.profile_plane(m));
        let chain = chain.map(|p| {
            let p = f.local(plane.point(p));
            P2(p[0], p[2])
        });
        let way = |c: &Curve| {
            let points = c.points();
            let across = c.end() - c.start();
            if across.length() > TOL { across } else { P2(geom::area(&points), 0.) }
        };
        let was = self.profile.curve(false);
        let alike = (was.start().dist(was.end()) > TOL) == (chain.start().dist(chain.end()) > TOL);
        let chain = if alike && way(&chain).dot(way(&was)) < 0. { chain.reversed() } else { chain };
        Path::of(&chain).ok_or_else(|| "A shell's profile is made of lines and arcs".to_string())
    }

    /// Its outline and its holes as lines in plan: those drawn on a level plane, and where it has no outline of its own, its
    /// edge as it is seen from above.
    pub fn plan_lines(&self, m: &Model) -> Vec<SketchLine> {
        let mut out = match &self.outline {
            Some(cut) => self.level_cut(m, cut).unwrap_or_default(),
            None => self.seen_from_above(m),
        };
        out.extend(self.holes.iter().filter_map(|h| self.level_cut(m, h)).flatten());
        out
    }

    fn seen_from_above(&self, m: &Model) -> Vec<SketchLine> {
        let bare = Shell { holes: Vec::new(), ..self.clone() };
        sketch::lines_of(&bare.outlines(m).into_iter().next().unwrap_or_default(), &[])
    }

    fn level_cut(&self, m: &Model, cut: &Cut) -> Option<Vec<SketchLine>> {
        let (f, sheet) = (self.frame(m.elevation(self.level)), cut.sheet.frame());
        (f.turn(sheet.axes[2])[2].abs() > 1. - 1e-9).then(|| {
            lines(&cut.path, true, |p| {
                let p = f.out(sheet.out([p.0, p.1, 0.]));
                P2(p[0], p[1])
            })
        })
    }

    /// With the outline and the holes a sketch in plan draws: the outer loop is its outline, unless it is its own edge, the
    /// loops in it its holes. An outline or a hole drawn on a plane that isn't level stays as it is.
    pub fn with_plan(&self, m: &Model, sketch: &[SketchLine]) -> Result<Shell, String> {
        let solved = |lines: &[SketchLine]| sketch::solve_one(lines).map_err(|e| sketch::say(&e, &sketch::namer(lines)));
        let drawn = sketch::lines_of(&solved(sketch)?.outer, &[]);
        let f = self.frame(m.elevation(self.level));
        let sheet = Sheet::facing([0.; 3], f.unturn([0., 0., 1.]));
        let on = sheet.frame();
        let mut rings = Vec::new();
        for chain in chains(sketch)? {
            let size = geom::area(&chain.points()).abs();
            let local = chain.map(|p| {
                let p = on.local(f.local([p.0, p.1, f.origin[2]]));
                P2(p[0], p[1])
            });
            rings.push((size, Cut { sheet, path: ring(local).ok_or("Close each outline: its lines join end to end")? }));
        }
        rings.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut rings = rings.into_iter().map(|(_, cut)| cut);
        let outer = rings.next().ok_or("Draw an outline")?;
        let mut new = self.clone();
        new.holes.retain(|h| self.level_cut(m, h).is_none());
        new.holes.extend(rings);
        // Its own edge left as it was is no outline: it goes on following the shell.
        let own = self.outline.is_none() && solved(&self.seen_from_above(m)).is_ok_and(|r| sketch::draws(&drawn, &r.outer, &[]));
        if self.outline.as_ref().is_none_or(|c| self.level_cut(m, c).is_some()) {
            new.outline = (!own).then_some(outer);
        }
        Ok(new)
    }

    /// The way an extruded one goes, where that is level: its ends are dragged along it.
    pub fn level_way(&self, m: &Model) -> Option<P2> {
        let Sweep::Extruded { along } = &self.sweep else { return None };
        let [x, y, z] = self.frame(m.elevation(self.level)).turn(*along);
        (z.abs() <= 1e-6 * x.hypot(y)).then(|| P2(x, y).unit())
    }

    /// The handles of its ends: an extruded one's two, at the middle of its profile, and where a revolved one's turn ends.
    pub fn ends(&self, m: &Model) -> Vec<(Handle, P3)> {
        let f = self.frame(m.elevation(self.level));
        let mid = self.profile.curve(false).middle();
        let start = [mid.0, 0., mid.1];
        match &self.sweep {
            Sweep::Extruded { along } if self.level_way(m).is_some() => {
                vec![(Handle::Face(0), f.out(start)), (Handle::Face(1), f.out(add(start, *along)))]
            }
            Sweep::Revolved { turn } if self.tilt == 0. && self.roll == 0. => {
                let (sin, cos) = turn.to_radians().sin_cos();
                vec![(Handle::End, f.out([mid.0 * cos, mid.0 * sin, mid.1]))]
            }
            _ => Vec::new(),
        }
    }

    /// It with the end `handle` holds dragged over to plan point `to`: an extruded one stretched along its way, its holes staying
    /// where they are; a revolved one turned as far as there. None where nothing would be left of it.
    pub fn dragged(&self, m: &Model, handle: Handle, to: P2) -> Option<Shell> {
        let (_, from) = self.ends(m).into_iter().find(|(h, _)| *h == handle)?;
        let mut new = self.clone();
        match (&mut new.sweep, handle) {
            (Sweep::Extruded { along }, Handle::Face(k)) => {
                let way = self.level_way(m)?;
                let by = (to - P2(from[0], from[1])).dot(way);
                let long = dot(*along, *along).sqrt();
                let left = if k == 0 { long - by } else { long + by };
                if !left.is_finite() || left <= TOL {
                    return None;
                }
                let step = mul(*along, by / long);
                *along = mul(*along, left / long);
                if k == 0 {
                    new.at = self.at + way * by;
                    for cut in new.outline.iter_mut().chain(&mut new.holes) {
                        cut.sheet.at = sub(cut.sheet.at, step);
                    }
                }
            }
            (Sweep::Revolved { turn }, Handle::End) => {
                let out = to - self.at;
                if out.length() <= TOL {
                    return None;
                }
                let side = if self.profile.curve(false).middle().0 < 0. { 180. } else { 0. };
                let angle = (degrees(out) - self.angle - side).rem_euclid(360.);
                let angle = ((angle * 10.).round() / 10.).rem_euclid(360.);
                *turn = match (*turn < 0., angle) {
                    (_, 0.) => 360f64.copysign(*turn),
                    (true, a) => a - 360.,
                    (false, a) => a,
                };
            }
            _ => return None,
        }
        Some(new)
    }

    /// Closed lines that show it while it is dragged: its outline from above, at its foot and at its top.
    pub fn wires(&self, m: &Model) -> Vec<Vec<P3>> {
        let Some((low, high)) = self.span(m) else { return Vec::new() };
        let rings = self.outlines(m);
        [low, high].iter().flat_map(|z| rings.iter().map(|r| r.iter().map(|p| [p.0, p.1, *z]).collect())).collect()
    }
}
