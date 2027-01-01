//! Combine the drawn polygon and an existing sketch on their common editing plane.
//! Each side is split only against the other outline. Keep the original sketch
//! lines (including their curves and dimensions) wherever the cut leaves them whole.
use super::*;
use crate::geom::{self, Region};

fn inside(r: &Region, p: P2) -> bool {
    geom::contains(&r.outer, p) && !r.holes.iter().any(|h| geom::contains(h, p))
}

fn edges(r: &Region) -> impl Iterator<Item = (P2, P2)> + '_ {
    std::iter::once(&r.outer).chain(&r.holes).flat_map(|ring| geom::ring_edges(ring))
}

fn solve(lines: &[SketchLine]) -> Result<Region, String> {
    sketch::solve_one(lines).map_err(|why| sketch::say(&why, &sketch::namer(lines)))
}

impl Contour {
    /// An extension or a cut, in the same coordinates as the picked outline.
    /// A disconnected result cannot be represented by one slab or shell.
    pub fn combine(&self, points: &[P2], subtract: bool) -> Result<Vec<SketchLine>, String> {
        if self.kind != Kind::Sketch
            || points.len() < 3
            || points.iter().any(|p| !p.is_finite() || p.0.abs() > MAX_COORD || p.1.abs() > MAX_COORD)
        {
            return Err("give a closed sketch and at least three polygon corners".into());
        }
        let drawn = sketch::lines_of(points, &[]);
        let original = solve(&self.lines)?;
        let extra = solve(&drawn)?;
        let count = edges(&original).count().saturating_mul(edges(&extra).count());
        if count > 4_000_000 {
            return Err("too many edges to combine at once".into());
        }
        let mut result = Vec::new();
        let keep = |p| if subtract { inside(&original, p) && !inside(&extra, p) } else { inside(&original, p) || inside(&extra, p) };
        for (from, other, added) in [(&self.lines, &extra, false), (&drawn, &original, true)] {
            let against = edges(other).collect::<Vec<_>>();
            for line in from {
                let mut pieces = Vec::new();
                let mut whole = true;
                for pair in line.points().windows(2) {
                    let [a, b] = [pair[0], pair[1]];
                    let d = b - a;
                    if d.length() < 1e-7 {
                        continue;
                    }
                    let mut cuts = vec![0., 1.];
                    for &(c, e) in &against {
                        cuts.extend(geom::crossing(a, b, c, e));
                        for p in [c, e] {
                            if geom::dist_to_segment(p, a, b) < 1e-6 {
                                cuts.push(geom::param_on_segment(p, a, b).clamp(0., 1.));
                            }
                        }
                    }
                    cuts.sort_by(f64::total_cmp);
                    let mut run = None;
                    for ab in cuts.windows(2) {
                        let (p, q) = (a + d * ab[0], a + d * ab[1]);
                        if p.dist(q) < 1e-6 {
                            continue;
                        }
                        let mid = (p + q) * 0.5;
                        // Shared edges are considered once. The probes disambiguate
                        // adding from outside, cutting from inside and coincident sides.
                        let shared = against.iter().any(|&(u, v)| geom::dist_to_segment(mid, u, v) < 1e-6);
                        let boundary = if shared {
                            let n = d.unit().perp() * 0.001;
                            !added && keep(mid + n) != keep(mid - n)
                        } else {
                            inside(other, mid) == (subtract && added)
                        };
                        if boundary {
                            run.get_or_insert(p);
                        } else {
                            whole = false;
                            if let Some(start) = run.take() {
                                pieces.push((start, p));
                            }
                        }
                    }
                    if let Some(start) = run {
                        pieces.push((start, b));
                    }
                }
                if whole {
                    result.push(line.clone());
                } else {
                    for (i, (a, b)) in pieces.into_iter().enumerate() {
                        let mut part = line.clone();
                        part.curve = Curve::line(a, b);
                        if i != 0 {
                            let fresh = SketchLine::new(a, b);
                            (part.id, part.guid) = (fresh.id, fresh.guid);
                        }
                        result.push(part);
                    }
                }
            }
        }
        let after = solve(&result)?;
        if (after.area() - original.area()).abs() < 1e-5 {
            return Err("the polygon does not change this outline".into());
        }
        Ok(result)
    }
}
