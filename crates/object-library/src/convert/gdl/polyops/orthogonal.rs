//! Single straight-sided contours with axis-aligned edges. Only an ordering of
//! coordinates is needed. Keep the actual coordinate formulas for the result.
use super::*;
use std::cmp::Ordering;

type Point = [usize; 2];
type Position = [String; 2];

#[derive(Clone, PartialEq)]
pub(super) struct Polygon {
    points: Vec<Position>,
    marks: Vec<i32>,
    // Some lists repeat the first vertex, others point one past the list.
    closing: Option<i32>,
    default: i32,
}

fn compare(b: &Builder, a: &str, c: &str) -> Result<Ordering> {
    if a == c {
        return Ok(Ordering::Equal);
    }
    if let (Ok(x), Ok(y)) = (number(a), number(c)) {
        return x.partial_cmp(&y).ok_or_else(|| "invalid polygon coordinate".into());
    }
    if let Some(delta) = algebra::together(a, -1., c) {
        return delta.partial_cmp(&0.).ok_or_else(|| "invalid polygon dimension".into());
    }
    let distance = reckon::Reckon(&b.shared).less(a, c)?;
    let delta = b.fixed::<f64>(&distance, "dynamic polygon vertex order")?;
    delta.partial_cmp(&0.).ok_or_else(|| "invalid polygon dimension".into())
}

fn charge(b: &mut Builder, steps: usize) -> Result<()> {
    b.steps += steps;
    b.step()
}

struct Grid([Vec<String>; 2]);

impl Grid {
    fn new(b: &mut Builder, polygons: &[&Polygon]) -> Result<Self> {
        let n = polygons.iter().map(|poly| poly.points.len()).sum::<usize>();
        charge(b, n * n)?;
        let mut axes = [Vec::<String>::new(), Vec::new()];
        for point in polygons.iter().flat_map(|p| &p.points) {
            for (values, coordinate) in axes.iter_mut().zip(point) {
                let mut i = 0;
                while i < values.len() && compare(b, &values[i], coordinate)? == Ordering::Less {
                    i += 1;
                }
                if i == values.len() || compare(b, &values[i], coordinate)? != Ordering::Equal {
                    values.insert(i, coordinate.clone());
                }
            }
        }
        Ok(Self(axes))
    }

    fn ring(&self, b: &Builder, poly: &Polygon) -> Result<Vec<Point>> {
        let rank = |axis: usize, coordinate: &str| {
            for (i, value) in self.0[axis].iter().enumerate() {
                if compare(b, value, coordinate)? == Ordering::Equal {
                    return Ok(i);
                }
            }
            Err("unknown polygon coordinate".to_string())
        };
        poly.points.iter().map(|[x, y]| Ok([rank(0, x)?, rank(1, y)?])).collect()
    }

    fn position(&self, [x, y]: Point) -> Position {
        [self.0[0][x].clone(), self.0[1][y].clone()]
    }
}

fn edges(ring: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    ring.iter().copied().zip(ring.iter().copied().cycle().skip(1))
}

fn direction(a: Point, c: Point) -> [Ordering; 2] {
    [c[0].cmp(&a[0]), c[1].cmp(&a[1])]
}

/// Exact integral orientation on the grid, with simplicity and orthogonality checked first.
fn winding(ring: &[Point]) -> Result<i32> {
    if !(4..=MAX_VERTICES).contains(&ring.len()) {
        return Err("unsupported polygon vertex count".into());
    }
    let mut area = 0;
    for (i, (p, q)) in edges(ring).enumerate() {
        let next = ring[(i + 2) % ring.len()];
        if (p[0] == q[0]) == (p[1] == q[1]) || direction(p, q) == direction(next, q) {
            return Err("expected nondegenerate orthogonal polygon".into());
        }
        for (j, (a, c)) in edges(ring).enumerate().skip(i + 2) {
            if i == 0 && j == ring.len() - 1 {
                continue;
            }
            if [0, 1].into_iter().all(|k| a[k].min(c[k]) <= p[k].max(q[k]) && p[k].min(q[k]) <= a[k].max(c[k])) {
                return Err("self-intersecting polygon".into());
            }
        }
        area += (p[0] * q[1]) as i32 - (p[1] * q[0]) as i32;
    }
    if area == 0 { Err("empty polygon".into()) } else { Ok(area.signum()) }
}

impl Polygon {
    pub(super) fn read(b: &mut Builder, coords: &[String], end: usize, default: i32, infos: &[i32]) -> Result<Self> {
        let mut points = Vec::new();
        let mut marks = infos.to_vec();
        let (triples, extra) = coords.as_chunks::<3>();
        if !extra.is_empty() {
            return Err("incomplete polygon coordinate".into());
        }
        for row in triples {
            if b.fixed::<f64>(&row[2], "dynamic polygon arc")? != 0. {
                return Err("curved polygon edge".into());
            }
            let p = [reckon::known(b, &row[0]), reckon::known(b, &row[1])];
            if p.iter().any(|x| x.starts_with('"') || x.parse::<f64>().is_ok_and(|v| !v.is_finite())) {
                return Err("invalid polygon coordinate".into());
            }
            points.push(p);
        }
        let closing = if end == points.len() && points.first() == points.last() {
            points.pop();
            marks.pop()
        } else if end == points.len() + 1 {
            None
        } else {
            return Err("invalid polygon contour end".into());
        };
        let mut polygon = Self { points, marks, closing, default };
        let grid = Grid::new(b, &[&polygon])?;
        if winding(&grid.ring(b, &polygon)?)? < 0 {
            // Keep the first corner. The tag belongs to the edge, not its starting vertex.
            polygon.points[1..].reverse();
            polygon.marks.reverse();
        }
        Ok(polygon)
    }

    pub(super) fn end(&self) -> usize {
        self.points.len() + 1
    }

    pub(super) fn vertices(&self) -> Vec<String> {
        let closing = self.closing.map(|_| &self.points[0]);
        self.points.iter().chain(closing).flat_map(|[x, y]| [x.clone(), y.clone(), "0".into()]).collect()
    }

    pub(super) fn infos(&self) -> Vec<String> {
        self.marks.iter().copied().chain(self.closing).map(|v| v.to_string()).collect()
    }

    pub(super) fn offset(&self, b: &mut Builder, edge: usize, distance: f64) -> Result<Self> {
        let n = self.points.len();
        if !(1..=n).contains(&edge) {
            return Err("invalid polygon edge index".into());
        }
        let (i, j) = (edge - 1, edge % n);
        let ring = Grid::new(b, &[self])?.ring(b, self)?;
        let k = usize::from(ring[i][0] != ring[j][0]);
        if ring[(i + n - 1) % n][k] == ring[i][k] || ring[j][k] == ring[(j + 1) % n][k] {
            return Err("cannot offset part of a straight side".into());
        }
        let mut poly = self.clone();
        let delta = if (ring[i][1 - k] < ring[j][1 - k]) == (k == 0) { distance } else { -distance };
        let moved = reckon::Reckon(&b.shared).sum(&self.points[i][k], &delta.to_string())?;
        poly.points[i][k] = moved.clone();
        poly.points[j][k] = moved;
        let new = Grid::new(b, &[&poly])?.ring(b, &poly)?;
        if winding(&new)? < 0 || edges(&ring).zip(edges(&new)).any(|((p, q), (a, c))| direction(p, q) != direction(a, c)) {
            return Err("polygon offset changes topology".into());
        }
        Ok(poly)
    }

    pub(super) fn intersect(&self, b: &mut Builder, other: &Self) -> Result<Vec<Self>> {
        let grid = Grid::new(b, &[self, other])?;
        let (a, c) = (grid.ring(b, self)?, grid.ring(b, other)?);
        let (width, height) = (grid.0[0].len(), grid.0[1].len());
        charge(b, width * height * 2)?;
        let inside_a = interior(&a, width, height);
        let inside_c = interior(&c, width, height);
        let mut border = BTreeMap::new();
        keep_edges(&mut border, &a, &self.marks, &inside_c, width)?;
        keep_edges(&mut border, &c, &other.marks, &inside_a, width)?;
        let mut polygons = Vec::new();
        while let Some(&first) = border.keys().next() {
            let mut corners = Vec::new();
            let mut point = first;
            loop {
                let (next, mark) = border.remove(&point).ok_or("open polygon intersection")?;
                corners.push((point, mark));
                point = next;
                if point == first {
                    break;
                }
            }
            // Discard the grid's subdivisions, but keep every change in inherited edge information.
            let mut ring = Vec::new();
            let mut marks = Vec::new();
            let n = corners.len();
            for (i, &(p, tag)) in corners.iter().enumerate() {
                let (prev, last) = corners[(i + n - 1) % n];
                if last != tag || direction(prev, p) != direction(p, corners[(i + 1) % n].0) {
                    ring.push(p);
                    marks.push(tag);
                }
            }
            if ring.len() > MAX_VERTICES || polygons.len() >= MAX_POLYGONS {
                return Err("polygon intersection size limit".into());
            }
            charge(b, ring.len() * ring.len())?;
            if winding(&ring)? < 0 {
                return Err("unsupported polygon intersection hole".into());
            }
            let points = ring.into_iter().map(|p| grid.position(p)).collect();
            let closing = self.closing.map(|_| self.default);
            polygons.push(Self { points, marks, closing, default: self.default });
        }
        Ok(polygons)
    }
}

/// The grid consists of exact intervals between successive source coordinates.
/// A vertical edge switches inside and outside once in every row that it spans.
fn interior(ring: &[Point], width: usize, height: usize) -> Vec<bool> {
    let mut cells = vec![false; width * height];
    for ([x, a], [_, c]) in edges(ring) {
        for y in a.min(c)..a.max(c) {
            cells[y * width + x] = true;
        }
    }
    for row in cells.chunks_exact_mut(width) {
        let mut inside = false;
        for cell in row {
            inside ^= *cell;
            *cell = inside;
        }
    }
    cells
}

type Border = BTreeMap<Point, (Point, i32)>;

/// Each positive boundary has its interior on its left. Keep precisely the
/// segments for which that adjoining cell is inside the second polygon too.
fn keep_edges(border: &mut Border, ring: &[Point], marks: &[i32], inside: &[bool], width: usize) -> Result<()> {
    for ((mut p, q), &mark) in edges(ring).zip(marks) {
        let axis = usize::from(p[0] == q[0]);
        while p != q {
            let mut next = p;
            if p[axis] < q[axis] {
                next[axis] += 1;
            } else {
                next[axis] -= 1;
            }
            let x = p[0].min(next[0]).checked_sub(usize::from(p[1] < next[1])).ok_or("invalid polygon winding")?;
            let y = p[1].min(next[1]).checked_sub(usize::from(p[0] > next[0])).ok_or("invalid polygon winding")?;
            if inside[y * width + x]
                && let Some(previous) = border.insert(p, (next, mark))
                && previous != (next, mark)
            {
                return Err("ambiguous polygon intersection boundary".into());
            }
            p = next;
        }
    }
    Ok(())
}
