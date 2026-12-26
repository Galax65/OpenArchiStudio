//! The reference surface of a shell as flat panels, and at each corner of them the way its thickness goes.

use super::Path;
use super::Shell;
use super::Sweep;
use crate::geom::P2;
use crate::view3d::P3;
use crate::view3d::add;
use crate::view3d::cross;
use crate::view3d::dot;
use crate::view3d::mul;
use crate::view3d::sub;
use crate::view3d::unit;
use crate::walls::Axis;
use std::f64::consts::TAU;

/// The most panels one shell is built of.
pub const MAX_PANELS: usize = 8192;

/// How closely neighbouring panels may fold back on each other: one more than the cosine of the turn between them.
const FOLD: f64 = 0.03;

/// A four-cornered panel out of flat by more than this is two, mm.
const FLAT: f64 = 0.01;

pub(super) struct Surface {
    pub at: Vec<P3>,
    /// From each corner, the way to the same corner of the surface a millimetre further on.
    pub out: Vec<P3>,
    /// The corners of each, counter-clockwise seen from the far side of the shell. Of a four-cornered one the first two
    /// and the last two are parallel sides.
    pub panels: Vec<Vec<u32>>,
}

/// The points of a line, its arcs met by tangents: `pitch` says how many radians of an arc of a radius one panel takes.
/// The arc starts and ends at half a panel, whichever way it was drawn, so that two skins of one shell agree.
pub(crate) fn tangents(axis: &Axis, pitch: f64) -> Vec<P2> {
    let Some((centre, _, _, sweep)) = axis.arc() else { return vec![axis.start, axis.end] };
    let (a, b) = if sweep > 0. { (axis.start, axis.end) } else { (axis.end, axis.start) };
    let mut points = vec![a];
    let spoke = (a - centre) * (1. / (pitch * 0.5).cos());
    let short = |turn: &f64| centre.dist(a) * (sweep.abs() - turn) > crate::model::TOL;
    points.extend(halves(sweep.abs(), pitch).filter(short).map(|turn| centre + spoke * turn.cos() + spoke.perp() * turn.sin()));
    points.push(b);
    if sweep < 0. {
        points.reverse();
    }
    points
}

/// Where the tangents to a turn of `sweep` meet each other: half a panel in, and then a panel apart.
fn halves(sweep: f64, pitch: f64) -> impl Iterator<Item = f64> {
    let n = (sweep / pitch).round().min(MAX_PANELS as f64) as usize;
    (0..n).map(move |i| pitch * (i as f64 + 0.5))
}

fn pitch_of(s: &Shell, radius: f64) -> f64 {
    s.segments.map_or_else(|| crate::object::sketch::contour_pitch(radius), |n| TAU / f64::from(n))
}

/// The profile's corners; a closed one's last is not said again.
fn profile(s: &Shell) -> Result<(Vec<P2>, bool), String> {
    let closed = s.profile.closes();
    let mut points: Vec<P2> = Vec::new();
    for axis in s.profile.curve(false).segments() {
        let piece = tangents(&axis, axis.radius().map_or(1., |r| pitch_of(s, r)));
        points.extend(piece.into_iter().skip(usize::from(!points.is_empty())));
        if points.len() > MAX_PANELS {
            return Err(format!("its profile takes more than {MAX_PANELS} panels"));
        }
    }
    if closed {
        points.pop();
    }
    Ok((points, closed))
}

/// The way a corner between two panels goes, so that both keep the thickness: `a` and `b` their unit normals.
fn mitre(a: P3, b: P3) -> Result<P3, String> {
    let k = 1. + dot(a, b);
    if k < FOLD {
        return Err("its profile folds back on itself".into());
    }
    Ok(mul(add(a, b), 1. / k))
}

impl Surface {
    pub fn of(s: &Shell, thickness: f64) -> Result<Surface, String> {
        let surface = match &s.sweep {
            Sweep::Extruded { along } => extruded(s, *along)?,
            Sweep::Revolved { turn } => revolved(s, turn.to_radians())?,
            Sweep::Ruled { second, sheet } => ruled(s, second, sheet)?,
        };
        surface.keeps_its_way(thickness)?;
        Ok(surface)
    }

    /// A panel at one corner after another: at this one, on the reference surface or `depth` mm from it.
    pub fn place(&self, i: u32, depth: f64) -> P3 {
        let i = i as usize;
        add(self.at[i], mul(self.out[i], depth))
    }

    pub fn normal(&self, panel: &[u32]) -> P3 {
        normal(&panel.iter().map(|i| self.at[*i as usize]).collect::<Vec<_>>())
    }

    /// On the far side of a bend tighter than the shell is thick, its panels would turn over.
    fn keeps_its_way(&self, thickness: f64) -> Result<(), String> {
        for panel in &self.panels {
            let n = self.normal(panel);
            let far: Vec<P3> = panel.iter().map(|i| self.place(*i, thickness)).collect();
            for (k, i) in panel.iter().enumerate() {
                let next = (k + 1) % panel.len();
                let (here, there) = (sub(self.at[panel[next] as usize], self.at[*i as usize]), sub(far[next], far[k]));
                if dot(here, there) < -1e-6 * dot(here, here) {
                    return Err(format!("it is thicker, {thickness} mm, than its bend is round: thin it, or flip it"));
                }
            }
            if dot(area(&far), n) < -1e-6 {
                return Err(format!("it is thicker, {thickness} mm, than its bend is round: thin it, or flip it"));
            }
        }
        Ok(())
    }

    fn push(&mut self, mut corners: Vec<u32>, way: P3) {
        corners.dedup();
        if corners.len() > 1 && corners.first() == corners.last() {
            corners.pop();
        }
        if corners.len() < 3 {
            return;
        }
        if dot(self.normal(&corners), way) < 0. {
            // The parallel sides stay the first and the last two.
            if let [a, b, c, d] = corners[..] { corners = vec![b, a, d, c] } else { corners.reverse() }
        }
        self.panels.push(corners);
    }
}

/// Twice the area of a flat ring, along its normal.
fn area(ring: &[P3]) -> P3 {
    let from = ring.first().copied().unwrap_or_default();
    ring.windows(2).fold([0.; 3], |sum, w| add(sum, cross(sub(w[0], from), sub(w[1], from))))
}

fn normal(ring: &[P3]) -> P3 {
    unit(area(ring))
}

fn upright(p: P2) -> P3 {
    [p.0, 0., p.1]
}

fn extruded(s: &Shell, along: P3) -> Result<Surface, String> {
    let (points, closed) = profile(s)?;
    let side = if s.flip != (along[1] < 0.) { -1. } else { 1. };
    let n = points.len();
    let count = if closed { n } else { n - 1 };
    let ways: Vec<P3> = (0..count)
        .map(|i| {
            let across = upright(points[(i + 1) % n] - points[i]);
            let way = cross(across, along);
            let long = dot(across, across) * dot(along, along);
            if dot(way, way) <= 1e-6 * long || long == 0. {
                return Err("it is moved along its own profile: it makes no surface".to_owned());
            }
            Ok(mul(unit(way), side))
        })
        .collect::<Result<_, _>>()?;
    let mut surface = Surface { at: Vec::with_capacity(2 * n), out: Vec::with_capacity(2 * n), panels: Vec::with_capacity(count) };
    for (i, p) in points.iter().enumerate() {
        let before = if i > 0 { ways.get(i - 1) } else { ways.last().filter(|_| closed) };
        let after = ways.get(i);
        let out = match (before, after) {
            (Some(a), Some(b)) => mitre(*a, *b)?,
            (one, other) => one.or(other).copied().unwrap_or_default(),
        };
        surface.at.extend([upright(*p), add(upright(*p), along)]);
        surface.out.extend([out, out]);
    }
    for (i, way) in ways.iter().enumerate() {
        let (a, b) = (2 * i as u32, 2 * ((i + 1) % n) as u32);
        surface.push(vec![a, a + 1, b + 1, b], *way);
    }
    Ok(surface)
}

fn revolved(s: &Shell, turn: f64) -> Result<Surface, String> {
    let (points, closed) = profile(s)?;
    let near = |p: &P2| p.0.abs() < 1e-6;
    let left = points.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let right = points.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    if left < -1e-6 && right > 1e-6 {
        return Err("its profile crosses the axis it turns about".into());
    }
    let reach = left.abs().max(right.abs());
    if reach < 1e-3 {
        return Err("its profile lies on the axis it turns about".into());
    }
    let side = if s.flip { -1. } else { 1. };
    let n = points.len();
    let count = if closed { n } else { n - 1 };
    let ways: Vec<P2> = (0..count).map(|i| (points[(i + 1) % n] - points[i]).unit().perp() * side).collect();
    let outs = (0..n)
        .map(|i| {
            let before = if i > 0 { ways.get(i - 1) } else { ways.last().filter(|_| closed) }.copied();
            let after = ways.get(i).copied();
            // On the axis a shell goes on as its own mirror image.
            let mirrored = |way: P2| P2(-way.0, way.1);
            let (a, b) = match (before, after) {
                (Some(a), Some(b)) => (a, b),
                (Some(a), None) | (None, Some(a)) => (a, if near(&points[i]) { mirrored(a) } else { a }),
                (None, None) => return Err("its profile has no length".to_owned()),
            };
            mitre(upright(a), upright(b)).map(|v| P2(v[0], v[2]))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let full = turn.abs() >= TAU - 1e-9;
    let mut pitch = pitch_of(s, reach);
    // Where each ring of corners stands, and how far out of the circle.
    let mut spokes: Vec<(f64, f64)> = Vec::new();
    if full {
        let panels = (TAU / pitch).round().max(3.);
        pitch = TAU / panels;
        spokes.extend(halves(TAU, pitch).map(|at| (at, 1. / (pitch * 0.5).cos())));
    } else {
        pitch = pitch.min(turn.abs());
        spokes.push((0., 1.));
        spokes.extend(halves(turn.abs(), pitch).filter(|at| turn.abs() - at > 1e-6).map(|at| (at, 1. / (pitch * 0.5).cos())));
        spokes.push((turn.abs(), 1.));
    }
    let cols = spokes.len();
    if cols * n > 2 * MAX_PANELS {
        return Err(format!("it takes more than {MAX_PANELS} panels"));
    }
    let mut surface = Surface { at: Vec::with_capacity(n * cols), out: Vec::with_capacity(n * cols), panels: Vec::new() };
    for (p, out) in points.iter().zip(&outs) {
        for &(at, k) in &spokes {
            let (sin, cos) = (at * turn.signum()).sin_cos();
            surface.at.push([p.0 * k * cos, p.0 * k * sin, p.1]);
            surface.out.push([out.0 * k * cos, out.0 * k * sin, out.1]);
        }
    }
    let corner = |i: usize, j: usize| ((i % n) * cols + if near(&points[i % n]) { 0 } else { j % cols }) as u32;
    for (i, way) in ways.iter().enumerate() {
        for j in 0..if full { cols } else { cols - 1 } {
            let next = if j + 1 == cols { TAU } else { spokes[j + 1].0 };
            let (sin, cos) = ((spokes[j].0 + next) * 0.5 * turn.signum()).sin_cos();
            surface.push(vec![corner(i, j), corner(i, j + 1), corner(i + 1, j + 1), corner(i + 1, j)], [way.0 * cos, way.0 * sin, way.1]);
        }
    }
    if surface.panels.is_empty() {
        return Err("its profile lies on the axis it turns about".into());
    }
    Ok(surface)
}

/// The points of both profiles, as many on each. Two of as many pieces meet piece by piece, others by how far along they are.
fn paired(s: &Shell, second: &Path) -> Result<Vec<[P2; 2]>, String> {
    let sides = [s.profile.curve(false).segments(), second.curve(false).segments()];
    let by_piece = sides[0].len() == sides[1].len();
    // Where each piece ends, as a share of its whole line.
    let ends = sides.each_ref().map(|side| {
        let of = |a: &Axis| if by_piece { 1. } else { a.length() };
        let long: f64 = side.iter().map(of).sum();
        let mut at = 0.;
        side.iter()
            .map(|a| {
                at += of(a);
                at / long
            })
            .collect::<Vec<f64>>()
    });
    let mut stops: Vec<f64> = std::iter::once(0.).chain(ends.iter().flatten().copied()).collect();
    stops.sort_by(f64::total_cmp);
    stops.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    let mut out: Vec<[P2; 2]> = Vec::new();
    for w in stops.windows(2) {
        let middle = (w[0] + w[1]) * 0.5;
        // The piece of each side between the two, and which lengths of it they are.
        let on = [0, 1].map(|k| {
            let i = ends[k].iter().position(|end| middle < *end).unwrap_or(ends[k].len() - 1);
            let from = if i == 0 { 0. } else { ends[k][i - 1] };
            let axis = sides[k][i];
            (axis, [0, 1].map(|e| (w[e] - from) / (ends[k][i] - from) * axis.length()))
        });
        let steps = on.iter().map(|(a, [from, to])| a.radius().map_or(1., |r| ((to - from) / r / pitch_of(s, r)).ceil()));
        let steps = steps.fold(1., f64::max) as usize;
        if out.len() + steps > MAX_PANELS {
            return Err(format!("it takes more than {MAX_PANELS} panels"));
        }
        let point = |t: f64| on.map(|(a, [from, to])| a.at(from + (to - from) * t, 0.));
        out.extend((usize::from(!out.is_empty())..=steps).map(|k| point(k as f64 / steps as f64)));
    }
    Ok(out)
}

fn ruled(s: &Shell, second: &Path, sheet: &super::Sheet) -> Result<Surface, String> {
    let closed = s.profile.closes();
    if closed != second.closes() {
        return Err("one of its profiles is closed and the other is open".into());
    }
    let mut pairs = paired(s, second)?;
    if closed {
        pairs.pop();
    }
    let frame = sheet.frame();
    let ends: Vec<[P3; 2]> = pairs.iter().map(|[a, b]| [upright(*a), frame.out([b.0, b.1, 0.])]).collect();
    let n = ends.len();
    let count = if closed { n } else { n - 1 };
    // Between lines that aren't parallel the surface twists: more panels follow it.
    let flat = (0..count).all(|i| {
        let [[a, d], [b, c]] = [ends[i], ends[(i + 1) % n]];
        let way = normal(&[a, b, c]);
        dot(sub(d, a), way).abs() < FLAT
    });
    let rows: usize = if flat { 1 } else { 12 };
    if 2 * rows * count > MAX_PANELS {
        return Err(format!("it takes more than {MAX_PANELS} panels"));
    }
    let mut surface = Surface { at: Vec::new(), out: Vec::new(), panels: Vec::new() };
    for [a, b] in &ends {
        surface.at.extend((0..=rows).map(|k| add(*a, mul(sub(*b, *a), k as f64 / rows as f64))));
    }
    let side = if s.flip { -1. } else { 1. };
    let corner = |i: usize, k: usize| ((i % n) * (rows + 1) + k) as u32;
    let mut ways: Vec<P3> = Vec::new();
    for i in 0..count {
        for k in 0..rows {
            let ring = [corner(i, k), corner(i, k + 1), corner(i + 1, k + 1), corner(i + 1, k)];
            let [a, b, c, d] = ring.map(|i| surface.at[i as usize]);
            // Seen from where the profile is drawn, the left of it.
            let way = mul(cross(sub(d, a), sub(b, a)), side);
            let way = if dot(way, way) > 0. { way } else { mul(cross(sub(c, a), sub(b, a)), side) };
            let parallel = |p: P3, q: P3| {
                let v = cross(p, q);
                dot(v, v) <= 1e-12 * dot(p, p) * dot(q, q)
            };
            let level = dot(normal(&[a, b, c]), sub(d, a)).abs() < FLAT;
            let before = surface.panels.len();
            if level && parallel(sub(b, a), sub(c, d)) {
                surface.push(ring.to_vec(), way);
            } else if level && parallel(sub(d, a), sub(c, b)) {
                surface.push(vec![ring[0], ring[3], ring[2], ring[1]], way);
            } else {
                surface.push(vec![ring[0], ring[1], ring[2]], way);
                surface.push(vec![ring[0], ring[2], ring[3]], way);
            }
            let made: Vec<P3> = surface.panels[before..].iter().map(|p| surface.normal(p)).collect();
            ways.extend(made);
        }
    }
    let mut around: Vec<Vec<P3>> = vec![Vec::new(); surface.at.len()];
    for (panel, way) in surface.panels.iter().zip(&ways) {
        for i in panel {
            // Two panels of one plane count once.
            let near = &mut around[*i as usize];
            if !near.iter().any(|v| dot(*v, *way) > 1. - 1e-9) {
                near.push(*way);
            }
        }
    }
    surface.out = around
        .iter()
        .map(|near| {
            let sum = near.iter().fold([0.; 3], |sum, v| add(sum, *v));
            let kept: f64 = near.iter().map(|v| dot(sum, *v)).sum();
            if near.is_empty() {
                Ok([0.; 3])
            } else if kept < FOLD {
                Err("it folds back on itself".to_owned())
            } else {
                Ok(mul(sum, near.len() as f64 / kept))
            }
        })
        .collect::<Result<_, _>>()?;
    Ok(surface)
}
