//! A flat face cut into triangles: its holes joined to its outline by a cut each, then ears clipped off.

use crate::geom;
use crate::geom::P2;

/// Corners nearer than this are one place, mm.
const SAME: f64 = 1e-6;

struct Corners {
    at: Vec<P2>,
}

impl Corners {
    fn at(&self, i: usize) -> P2 {
        self.at.get(i).copied().unwrap_or_default()
    }

    /// Twice the area of the triangle of three corners, above zero when it runs counter-clockwise.
    fn turn(&self, a: usize, b: usize, c: usize) -> f64 {
        (self.at(b) - self.at(a)).cross(self.at(c) - self.at(a))
    }

    fn same(&self, a: usize, b: usize) -> bool {
        self.at(a).dist(self.at(b)) < SAME
    }

    /// Whether the way from corner `at` to `p` starts inside the ring, whose corners there are `before` and `after`.
    fn opens(&self, before: usize, at: usize, after: usize, p: usize) -> bool {
        let (left, right) = (self.turn(before, at, p) > 0., self.turn(at, after, p) > 0.);
        if self.turn(before, at, after) > 0. { left && right } else { left || right }
    }

    /// Whether the segments between corners `a` and `b`, `c` and `d` cross or touch, but for an end they share.
    fn crosses(&self, a: usize, b: usize, c: usize, d: usize) -> bool {
        if [c, d].iter().any(|&q| self.same(q, a) || self.same(q, b)) {
            return false;
        }
        let across = |a, b, c, d| {
            let (x, y) = (self.turn(a, b, c), self.turn(a, b, d));
            (x >= 0. && y <= 0.) || (x <= 0. && y >= 0.)
        };
        across(a, b, c, d) && across(c, d, a, b)
    }
}

/// `rings`, an outline and its holes, in triangles: places among all their corners one after another, each counter-clockwise.
/// None where they cross themselves or each other.
pub(super) fn cut(rings: &[Vec<P2>]) -> Option<Vec<[usize; 3]>> {
    let corners = Corners { at: rings.iter().flatten().copied().collect() };
    let mut from = 0;
    let mut loops: Vec<Vec<usize>> = Vec::new();
    for r in rings {
        loops.push((from..from + r.len()).collect());
        from += r.len();
    }
    let (outer, holes) = loops.split_first()?;
    let want = rings.iter().map(|r| geom::area(r)).sum::<f64>();
    if want <= 0. {
        return None;
    }
    let mut ring = outer.clone();
    // From the rightmost hole on, so a cut never has to pass a hole still to be joined.
    let mut holes: Vec<&Vec<usize>> = holes.iter().collect();
    let right = |h: &[usize]| h.iter().map(|&i| corners.at(i).0).fold(f64::NEG_INFINITY, f64::max);
    holes.sort_by(|a, b| right(b).total_cmp(&right(a)));
    for (k, hole) in holes.iter().enumerate() {
        join(&corners, &mut ring, hole, holes.get(k + 1..).unwrap_or_default())?;
    }
    let out = if holes.is_empty() && convex(&corners, &ring) { fan(&ring) } else { clip(&corners, ring) };
    let got: f64 = out.iter().map(|&[a, b, c]| corners.turn(a, b, c) / 2.).sum();
    ((got - want).abs() <= 1e-6 * want.max(1.)).then_some(out)
}

fn convex(c: &Corners, ring: &[usize]) -> bool {
    let n = ring.len();
    let at = |k: usize| ring.get(k % n.max(1)).copied().unwrap_or_default();
    n == 3 || (n < 64 && (0..n).all(|k| (0..n).all(|j| j == k || j == (k + 1) % n || c.turn(at(k), at(k + 1), at(j)) > 0.)))
}

fn fan(ring: &[usize]) -> Vec<[usize; 3]> {
    let first = ring.first().copied().unwrap_or_default();
    ring.windows(2).skip(1).filter_map(|w| if let [a, b] = w { Some([first, *a, *b]) } else { None }).collect()
}

/// `hole` made a part of `ring`, by the shortest way from its rightmost corner to one of the ring's that crosses nothing.
fn join(c: &Corners, ring: &mut Vec<usize>, hole: &[usize], others: &[&Vec<usize>]) -> Option<()> {
    let start = (0..hole.len()).max_by(|&a, &b| {
        let at = |k: usize| hole.get(k).map_or(f64::NEG_INFINITY, |&i| c.at(i).0);
        at(a).total_cmp(&at(b))
    })?;
    let from = *hole.get(start)?;
    let n = ring.len();
    let at = |k: usize| ring.get(k % n).copied().unwrap_or_default();
    let mut ways: Vec<(f64, usize)> = (0..n).map(|k| (c.at(at(k)).dist(c.at(from)), k)).collect();
    ways.sort_by(|a, b| a.0.total_cmp(&b.0));
    let sides = |r: &[usize]| -> Vec<(usize, usize)> { r.iter().copied().zip(r.iter().copied().cycle().skip(1)).take(r.len()).collect() };
    let mut walls = sides(ring);
    walls.extend(sides(hole));
    others.iter().for_each(|h| walls.extend(sides(h)));
    let to = ways
        .into_iter()
        .map(|(_, k)| k)
        .find(|&k| c.opens(at(k + n - 1), at(k), at(k + 1), from) && !walls.iter().any(|&(a, b)| c.crosses(at(k), from, a, b)))?;
    // Out along the cut, round the hole, and back along it.
    let round: Vec<usize> = hole.iter().copied().cycle().skip(start).take(hole.len() + 1).chain(std::iter::once(at(to))).collect();
    ring.splice(to + 1..to + 1, round);
    Some(())
}

/// Ears clipped off `ring` until none is left. A corner that lies on the line of its neighbours waits until an ear beside it
/// takes it, so no triangle's side runs through a corner; what is left at the end has no area.
fn clip(c: &Corners, mut left: Vec<usize>) -> Vec<[usize; 3]> {
    let mut out = Vec::with_capacity(left.len().saturating_sub(2));
    let mut k = 0;
    let mut missed = 0;
    while left.len() >= 3 && missed < left.len() {
        let n = left.len();
        let at = |k: usize| left.get(k % n).copied().unwrap_or_default();
        let (a, b, d) = (at(k + n - 1), at(k), at(k + 1));
        let size = c.turn(a, b, d);
        let ear = size > 1e-9
            && left.iter().all(|&j| {
                let coincident = c.same(j, a) || c.same(j, b) || c.same(j, d);
                coincident || !(c.turn(a, b, j) >= 0. && c.turn(b, d, j) >= 0. && c.turn(d, a, j) >= 0.)
            });
        // A corner twice in a row, or a spike out and back along one line, has nothing to give.
        if ear || c.same(a, b) || c.same(a, d) {
            if ear {
                out.push([a, b, d]);
            }
            left.remove(k % n);
            missed = 0;
            // The next ear is looked for past this one's far corner, so a round ring isn't fanned from one point.
            k = if left.is_empty() { 0 } else { (k + 1) % left.len() };
        } else {
            missed += 1;
            k = (k + 1) % n;
        }
    }
    out
}
