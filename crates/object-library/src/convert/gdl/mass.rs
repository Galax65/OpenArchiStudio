//! Bodies whose top runs through given points: a slab whose corners stand at heights of their own, and a mass with ridges.
use super::*;
use reckon::{Body, P3, Reckon, known};

type Point = [f64; 2];

/// Twice the area of a triangle, positive where it turns to the left.
fn turn(a: Point, b: Point, c: Point) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Triangles over points, each turning to the left.
struct Net<'a> {
    points: &'a [Point],
    triangles: Vec<[usize; 3]>,
    /// Edges that stay whatever triangles they part.
    fixed: BTreeSet<[usize; 2]>,
    /// How large twice an area must be to be one.
    least: f64,
}

fn edge(a: usize, b: usize) -> [usize; 2] {
    [a.min(b), a.max(b)]
}

impl<'a> Net<'a> {
    /// The triangles of an outline that turns to the left.
    fn of(points: &'a [Point], count: usize) -> Result<Self> {
        let size = points.iter().flatten().fold(0_f64, |a, x| a.max(x.abs()));
        let mut net = Self { points, triangles: Vec::new(), fixed: BTreeSet::new(), least: (size * 1e-9).max(1e-9) };
        net.fixed.extend((0..count).map(|i| edge(i, (i + 1) % count)));
        let mut ring: Vec<usize> = (0..count).collect();
        while ring.len() > 3 {
            let n = ring.len();
            let corner = |i: usize| [ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]];
            let free = |i: usize| {
                let own = corner(i);
                let [a, b, c] = own.map(|k| points[k]);
                turn(a, b, c) > net.least
                    && !ring.iter().any(|k| {
                        let p = points[*k];
                        !own.contains(k) && turn(a, b, p) >= -net.least && turn(b, c, p) >= -net.least && turn(c, a, p) >= -net.least
                    })
            };
            // A corner on a straight line has no triangle of its own, and is cut off last.
            let ear = (0..n).find(|&i| free(i)).ok_or("outline that crosses itself")?;
            net.triangles.push(corner(ear));
            ring.remove(ear);
        }
        let [a, b, c] = ring[..] else { return Err("empty outline".into()) };
        if turn(points[a], points[b], points[c]) <= net.least {
            return Err("outline that crosses itself".into());
        }
        net.triangles.push([a, b, c]);
        Ok(net)
    }

    /// The triangle with this edge in this direction, and the corner across it.
    fn beside(&self, a: usize, b: usize) -> Option<(usize, usize)> {
        self.triangles
            .iter()
            .enumerate()
            .find_map(|(i, own)| (0..3).find(|&k| own[k] == a && own[(k + 1) % 3] == b).map(|k| (i, own[(k + 2) % 3])))
    }

    /// Put a point where it lies.
    fn insert(&mut self, p: usize) -> Result<()> {
        let at = self.points[p];
        let found = self
            .triangles
            .iter()
            .position(|own| (0..3).all(|k| turn(self.points[own[k]], self.points[own[(k + 1) % 3]], at) >= -self.least));
        let own = self.triangles.swap_remove(found.ok_or("ridge outside of its outline")?);
        for k in 0..3 {
            let (a, b, c) = (own[k], own[(k + 1) % 3], own[(k + 2) % 3]);
            if turn(self.points[a], self.points[b], at).abs() <= self.least {
                // On an edge it parts the triangles on both sides.
                self.triangles.extend([[a, p, c], [p, b, c]]);
                if let Some((other, d)) = self.beside(b, a) {
                    self.triangles.swap_remove(other);
                    self.triangles.extend([[b, p, d], [p, a, d]]);
                }
                if self.fixed.remove(&edge(a, b)) {
                    self.fixed.extend([edge(a, p), edge(p, b)]);
                }
                return Ok(());
            }
        }
        self.triangles.extend((0..3).map(|k| [own[k], own[(k + 1) % 3], p]));
        Ok(())
    }

    /// The other diagonal of the two triangles at an edge, where they make a shape without a dent.
    fn flip(&mut self, a: usize, b: usize) -> Option<[usize; 2]> {
        let ((i, c), (j, d)) = (self.beside(a, b)?, self.beside(b, a)?);
        let [pa, pb, pc, pd] = [a, b, c, d].map(|k| self.points[k]);
        if turn(pd, pb, pc) <= self.least || turn(pc, pa, pd) <= self.least {
            return None;
        }
        (self.triangles[i], self.triangles[j]) = ([d, b, c], [c, a, d]);
        Some([c, d])
    }

    /// Make an edge of the line between two points.
    fn hold(&mut self, a: usize, b: usize) -> Result<()> {
        for _ in 0..self.triangles.len() * self.triangles.len() {
            if self.beside(a, b).is_some() || self.beside(b, a).is_some() {
                self.fixed.insert(edge(a, b));
                return Ok(());
            }
            let [pa, pb] = [a, b].map(|k| self.points[k]);
            let sides = self.triangles.iter().flat_map(|t| [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]]);
            let crossing: Vec<_> = sides
                .filter(|&[c, d]| c < d && ![c, d].iter().any(|k| [a, b].contains(k)))
                .filter(|&[c, d]| {
                    let [pc, pd] = [c, d].map(|k| self.points[k]);
                    turn(pa, pb, pc) * turn(pa, pb, pd) < 0. && turn(pc, pd, pa) * turn(pc, pd, pb) < 0.
                })
                .collect();
            if crossing.iter().any(|[c, d]| self.fixed.contains(&edge(*c, *d))) {
                return Err("ridges that cross".into());
            }
            if !crossing.into_iter().any(|[c, d]| self.flip(c, d).is_some()) {
                break;
            }
        }
        Err("ridge through a corner".into())
    }

    /// Turn the edges nothing holds so that no triangle is slimmer than it need be.
    fn settle(&mut self) {
        for _ in 0..self.triangles.len() {
            let mut still = true;
            for i in 0..self.triangles.len() {
                for k in 0..3 {
                    let (a, b, c) = (self.triangles[i][k], self.triangles[i][(k + 1) % 3], self.triangles[i][(k + 2) % 3]);
                    let Some((_, d)) = self.beside(b, a).filter(|_| !self.fixed.contains(&edge(a, b))) else { continue };
                    let [pa, pb, pc, pd] = [a, b, c, d].map(|k| self.points[k]);
                    let wide = |p: Point, q: Point, r: Point| {
                        let (u, v) = ([q[0] - p[0], q[1] - p[1]], [r[0] - p[0], r[1] - p[1]]);
                        (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1])
                    };
                    if wide(pc, pa, pb) + wide(pd, pb, pa) > std::f64::consts::PI + 1e-9 && self.flip(a, b).is_some() {
                        still = false;
                        break;
                    }
                }
            }
            if still {
                break;
            }
        }
    }
}

impl Context<'_> {
    /// The rows of a body whose points have heights: each point in millimetres, and its status.
    fn heights(b: &mut Builder, rows: &[String]) -> Result<Vec<(P3, i32)>> {
        let mut found = Vec::with_capacity(rows.len() / 4);
        for row in rows.as_chunks::<4>().0 {
            let status = b.whole(&row[3], "dynamic polygon edge")?;
            let r = Reckon(&b.shared);
            let [x, y, z] = [0, 1, 2].map(|k| r.name(mm(&known(b, &row[k]))));
            found.push(([x?, y?, z?], status));
        }
        Ok(found)
    }

    /// Where a point lies in plan. Which triangles there are depends on it.
    fn spot(b: &Builder, p: &P3) -> Result<Point> {
        let part = |x: &String| {
            b.fixed::<f64>(x, "dynamic outline of a body").and_then(|x| if x.is_finite() { Ok(x) } else { Err("invalid outline".into()) })
        };
        Ok([part(&p[0])?, part(&p[1])?])
    }

    /// A slab of one thickness whose corners stand at heights of their own.
    pub(super) fn slab(&mut self, b: &mut Builder, frame: &Frame, args: &[String]) -> Result<()> {
        let [count, thickness, rows @ ..] = args else { return Err("invalid slab".into()) };
        let count = b.fixed::<usize>(count, "dynamic vertex count")?;
        if !(3..=256).contains(&count) || rows.len() != count * 4 {
            return Err("invalid slab".into());
        }
        let mut rows = Self::heights(b, rows)?;
        if rows.iter().any(|(_, status)| status / 100 != 0) || rows.iter().rev().skip(1).any(|(_, status)| *status < 0) {
            return Err("unsupported outline of a slab".into());
        }
        if rows.len() > 3 && rows.first().map(|(p, _)| p) == rows.last().map(|(p, _)| p) {
            rows.pop();
        }
        let mut points: Vec<P3> = rows.into_iter().map(|(p, _)| p).collect();
        let plan = points.iter().map(|p| Self::spot(b, p)).collect::<Result<Vec<_>>>()?;
        let around = |k: usize| turn([0., 0.], plan[k], plan[(k + 1) % plan.len()]);
        if (0..plan.len()).map(around).sum::<f64>() < 0. {
            points.reverse();
        }
        let r = Reckon(&b.shared);
        let thickness = mm(&known(b, thickness));
        let raised =
            points.iter().map(|[x, y, z]| Ok([x.clone(), y.clone(), r.name(r.sum(z, &thickness)?)?])).collect::<Result<Vec<P3>>>()?;
        let mut body = Body::default();
        let (low, high) = (body.corners(&points)?, body.corners(&raised)?);
        for i in 0..low.len() {
            let j = (i + 1) % low.len();
            body.face([vec![low[i], low[j], high[j], high[i]]]);
        }
        body.face([low.into_iter().rev().collect()]);
        body.face([high]);
        self.cover(b, frame, body)
    }

    /// A body over a flat base whose top runs through the corners of its outline and through its ridges.
    pub(super) fn mass(&mut self, b: &mut Builder, frame: &Frame, args: &[String]) -> Result<()> {
        let [count, ridges, mask, skirt, rows @ ..] = args else { return Err("invalid mass".into()) };
        let count = b.fixed::<usize>(count, "dynamic vertex count")?;
        let ridges = b.fixed::<usize>(ridges, "dynamic vertex count")?;
        let mask = b.fixed::<i32>(mask, "dynamic face mask")?;
        if !(3..=512).contains(&count) || ridges > 512 || rows.len() != (count + ridges) * 4 {
            return Err("invalid mass".into());
        }
        let mut rows = Self::heights(b, rows)?;
        let lines = rows.split_off(count);
        if rows.iter().chain(&lines).any(|(_, status)| status / 100 != 0) {
            return Err("unsupported outline of a mass".into());
        }
        // The outline ends where it is said to be closed. What comes after are its holes.
        let end = rows.iter().position(|(_, status)| *status < 0).map_or(count, |k| k + 1);
        if end < count {
            return Err("mass with holes".into());
        }
        let mut points: Vec<P3> = Vec::with_capacity(count + ridges);
        let mut plan: Vec<Point> = Vec::with_capacity(count + ridges);
        let near = |a: &Point, c: &Point| (a[0] - c[0]).hypot(a[1] - c[1]) < 1e-3;
        for (p, _) in rows {
            let spot = Self::spot(b, &p)?;
            if plan.last().is_none_or(|last| !near(last, &spot)) {
                points.push(p);
                plan.push(spot);
            }
        }
        while plan.len() > 1 && near(&plan[0], &plan[plan.len() - 1]) {
            plan.pop();
            points.pop();
        }
        let outline = plan.len();
        if outline < 3 {
            return Err("empty outline".into());
        }
        if (0..outline).map(|k| turn([0., 0.], plan[k], plan[(k + 1) % outline])).sum::<f64>() < 0. {
            plan.reverse();
            points.reverse();
        }
        let mut chains: Vec<[usize; 2]> = Vec::new();
        let mut last = None;
        for (p, status) in lines {
            let spot = Self::spot(b, &p)?;
            let own = plan.iter().position(|q| near(q, &spot)).unwrap_or_else(|| {
                plan.push(spot);
                points.push(p);
                plan.len() - 1
            });
            chains.extend(last.filter(|k| *k != own).map(|k| [k, own]));
            last = (status >= 0).then_some(own);
        }
        b.steps += plan.len() * 8;
        b.step()?;
        let mut net = Net::of(&plan, outline)?;
        for p in outline..plan.len() {
            net.insert(p)?;
        }
        for [a, c] in chains {
            if net.hold(a, c).is_err() {
                self.warn("ridges of a mass that meet each other or its outline are joined where they can be");
            }
        }
        net.settle();
        let r = Reckon(&b.shared);
        let floor = r.name(frame::scale(&mm(&known(b, skirt)), -1.))?;
        // Under its base a body hangs down from it.
        let over: f64 = points.iter().filter_map(|p| number(&p[2]).ok()).map(|z| z - number(&floor).unwrap_or(0.)).sum();
        let facing = |mut ring: Vec<u32>| {
            if over < 0. {
                ring.reverse();
            }
            ring
        };
        let mut body = Body::default();
        let top = body.corners(&points)?;
        for own in &net.triangles {
            body.face([facing(own.iter().map(|k| top[*k]).collect())]);
        }
        let below = points[..outline].iter().map(|[x, y, _]| [x.clone(), y.clone(), floor.clone()]).collect::<Vec<P3>>();
        let low = if mask & 5 != 0 { body.corners(&below)? } else { Vec::new() };
        if mask & 4 != 0 {
            for i in 0..outline {
                let j = (i + 1) % outline;
                body.face([facing(vec![low[i], low[j], top[j]])]);
                body.face([facing(vec![low[i], top[j], top[i]])]);
            }
        }
        if mask & 1 != 0 {
            body.face([facing(low.into_iter().rev().collect())]);
        }
        self.cover(b, frame, body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_outline_with_a_dent_and_a_ridge_is_covered_once() {
        let points = [[0., 0.], [10., 0.], [10., 10.], [5., 4.], [0., 10.], [2., 2.], [8., 2.], [5., 0.]];
        let mut net = Net::of(&points, 5).unwrap();
        let area = |net: &Net| net.triangles.iter().map(|t| turn(points[t[0]], points[t[1]], points[t[2]])).sum::<f64>();
        let whole = area(&net);
        for p in 5..8 {
            net.insert(p).unwrap();
        }
        net.hold(5, 6).unwrap();
        net.settle();
        assert!((area(&net) - whole).abs() < 1e-9 && net.triangles.iter().all(|t| turn(points[t[0]], points[t[1]], points[t[2]]) > 0.));
        assert!(net.beside(5, 6).is_some() && net.beside(6, 5).is_some());
        assert!(net.triangles.iter().flatten().any(|k| *k == 7) && net.beside(0, 1).is_none());
        assert!(Net::of(&[[0., 0.], [10., 10.], [10., 0.], [0., 10.]], 4).is_err());
    }
}
