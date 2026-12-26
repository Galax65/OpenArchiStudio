/// Pin sustained turns, not each step of a raster diagonal. A sharp turn lights up a short run of nearby vertices.
fn corners(points: &[[u32; 2]], closed: bool) -> Vec<usize> {
    const WINDOW: isize = 8;
    let n = points.len() - usize::from(closed);
    let at = |i: usize, d: isize| {
        let j = if closed { (i as isize + d).rem_euclid(n as isize) as usize } else { i.saturating_add_signed(d).min(n - 1) };
        points[j].map(f64::from)
    };
    let arms = |i, w: isize| {
        let ([ax, ay], [bx, by], [cx, cy]) = (at(i, -w), at(i, 0), at(i, w));
        (bx - ax, by - ay, cx - bx, cy - by)
    };
    let sustained_turn = |i: usize| {
        let supported = closed || i.min(n - 1 - i) >= WINDOW as usize / 2;
        let (u, v, x, y) = arms(i, WINDOW);
        supported && u * x + v * y < 0.82 * u.hypot(v) * x.hypot(y)
    };
    let exact = |i| {
        let (a, b, c, d) = arms(i, 1);
        if a * d == b * c {
            return false;
        }
        let (u, v, x, y) = arms(i, 2);
        let (l, m, r, s) = arms(i, WINDOW);
        let long = (WINDOW * WINDOW) as f64;
        // A lone long arm can be a shallow staircase's tread, not a corner.
        (u * u + v * v == 4.0 && x * x + y * y == 4.0) || ((l * l + m * m == long || r * r + s * s == long) && sustained_turn(i))
    };
    let bends = |i| sustained_turn(i) || exact(i);
    let Some(start) = (0..n).find(|&i| !closed || (0..3).all(|j| !bends((i + j) % n))) else { return Vec::new() };
    let candidates: Vec<_> = (start..start + n).filter(|i| bends(i % n)).collect();
    let mut pins = Vec::new();
    for group in candidates.chunk_by(|a, b| b - a <= 2) {
        let before = pins.len();
        // Prefer exact grid corners where sustained cardinal runs meet, even on short sides.
        pins.extend(group.iter().map(|&j| j % n).filter(|&j| exact(j)));
        if pins.len() == before {
            pins.push(group[group.len() / 2] % n);
        }
    }
    pins.sort_unstable();
    pins
}

fn simplify(points: &[[u32; 2]], closed: bool) -> Vec<[u32; 2]> {
    fn arc(points: &[[u32; 2]], out: &mut Vec<[u32; 2]>, force_split: bool) {
        let mut pending = vec![(0, points.len() - 1, force_split)];
        while let Some((start, end, force_split)) = pending.pop() {
            // Doubled coordinates keep the edge midpoints exact without rounding the output corners.
            let [ax, ay] = points[start].map(|coord| 2.0 * f64::from(coord));
            let [bx, by] = points[end].map(|coord| 2.0 * f64::from(coord));
            let (dx, dy) = (bx - ax, by - ay);
            let length_squared = dx * dx + dy * dy;
            let mut farthest = (start, -1.0);
            for (index, unit_edge) in points[start..=end].windows(2).enumerate() {
                let midpoint = |axis| (u64::from(unit_edge[0][axis]) + u64::from(unit_edge[1][axis])) as f64;
                let (x, y) = (midpoint(0) - ax, midpoint(1) - ay);
                let along = if length_squared == 0.0 { 0.0 } else { ((x * dx + y * dy) / length_squared).clamp(0.0, 1.0) };
                let (rx, ry) = (x - along * dx, y - along * dy);
                let distance_squared = rx * rx + ry * ry;
                if distance_squared > farthest.1 {
                    farthest = (start + index, distance_squared);
                }
            }
            if end > start + 1 && (force_split || farthest.1 > 4.0) {
                // Split at an interior corner next to the farthest midpoint. Neither arc drops an edge.
                let split = (farthest.0 + 1).min(end - 1);
                pending.push((split, end, false));
                pending.push((start, split, false));
            } else {
                out.push(points[end]);
            }
        }
    }
    let mut cuts = corners(points, closed);
    let ring: Vec<_>;
    let points = if closed {
        let n = points.len() - 1;
        let anchor = cuts.first().copied().unwrap_or(0);
        ring = points[anchor..n].iter().chain(&points[..=anchor]).copied().collect();
        cuts.iter_mut().for_each(|i| *i -= anchor);
        if cuts.len() < 2 {
            cuts = vec![0, n / 2];
        }
        &ring
    } else {
        cuts.insert(0, 0);
        points
    };
    // With only two ring anchors, do not let the two arcs collapse to a backtracking chord.
    let force = closed && cuts.len() == 2;
    cuts.push(points.len() - 1);
    let mut out = vec![points[0]];
    for pair in cuts.windows(2) {
        arc(&points[pair[0]..=pair[1]], &mut out, force);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangle_keeps_only_its_four_corners() {
        // Start along a side, not at one of the true corners.
        let ring: Vec<_> = (24..61)
            .map(|x| [x, 11])
            .chain((11..39).map(|y| [61, y]))
            .chain((5..=61).rev().map(|x| [x, 39]))
            .chain((12..=39).rev().map(|y| [4, y]))
            .chain((4..=24).map(|x| [x, 11]))
            .collect();
        let mut corners = simplify(&ring, true);
        assert_eq!(corners.pop(), corners.first().copied());
        corners.sort_unstable();
        assert_eq!(corners, [[4, 11], [4, 39], [61, 11], [61, 39]]);
    }
}
