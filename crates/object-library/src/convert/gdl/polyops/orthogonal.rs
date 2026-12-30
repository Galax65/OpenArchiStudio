//! Straight-sided contours. Axis-aligned cuts work on the ordering of
//! the coordinates. Triangles and squares may use a common scale.
use super::*;
use std::cmp::Ordering;

mod order;
mod triangle;

type Point = [usize; 2];
type Position = [String; 2];

#[derive(Clone, PartialEq)]
pub(super) struct Polygon {
    points: Vec<Position>,
    marks: Vec<String>,
    // Some lists repeat the first vertex, others point one past the list.
    closing: Option<String>,
    // Index of the first vertex of a strictly enclosed second ring.
    hole: Option<usize>,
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
    if let Some(order) = cases::interval_order(&b.shared, a, c).or_else(|| order::opposite(b, a, c)) {
        return Ok(order);
    }
    let distance = reckon::Reckon(&b.shared).less(a, c)?;
    let delta = b.fixed::<f64>(&distance, "dynamic polygon vertex order")?;
    delta.partial_cmp(&0.).ok_or_else(|| "invalid polygon dimension".into())
}

#[test]
fn polygon_scope_grid_orders_a_clamped_edge_without_freezing_its_coordinate() {
    let mut b = Builder::new();
    b.shared.on = true;
    let edge = "if((Span)<(0.8),0.8,Span)";
    let points = ["0", "0", "0", edge, "0", "0", edge, "1", "0", "0", "1", "0"].map(str::to_owned);
    let tags = ["1", "2", "3", "4"].map(str::to_owned);
    let polygon = Polygon::read(&mut b, &points, 5, 0, &tags).unwrap();
    let moved = polygon.offset(&mut b, 2, -0.1).unwrap();
    assert_eq!(moved.infos(), tags);
    for (span, expected) in [(0.3, 0.7), (1.3, 1.2)] {
        let value =
            openarchistudio_oas::formula::eval(&moved.vertices()[3], &mut |name| (name == "Span").then_some(span).ok_or_else(String::new))
                .unwrap();
        assert!((value - expected).abs() < 1e-10);
    }
    assert!(b.needs.borrow().is_empty());
    assert_eq!(compare(&b, edge, edge), Ok(Ordering::Equal));
    for other in ["0.8", "0.7999999999", "1", "Other"] {
        assert!(compare(&b, edge, other).is_err(), "{other}");
    }
}

fn charge(b: &mut Builder, steps: usize) -> Result<()> {
    b.steps += steps;
    b.step()
}

struct Grid([Vec<String>; 2], Option<order::Order>);

impl Grid {
    fn new(b: &mut Builder, polygons: &[&Polygon]) -> Result<Self> {
        Self::ordered(b, polygons, None)
    }

    fn ordered(b: &mut Builder, polygons: &[&Polygon], order: Option<order::Order>) -> Result<Self> {
        let n = polygons.iter().map(|poly| poly.points.len()).sum::<usize>();
        charge(b, n * n)?;
        let mut axes = [Vec::<String>::new(), Vec::new()];
        for point in polygons.iter().flat_map(|p| &p.points) {
            for (axis, (values, coordinate)) in axes.iter_mut().zip(point).enumerate() {
                let relation =
                    |a: &str| order.as_ref().and_then(|o| o.compare(axis, a, coordinate)).map_or_else(|| compare(b, a, coordinate), Ok);
                let mut i = 0;
                while i < values.len() && relation(&values[i])? == Ordering::Less {
                    i += 1;
                }
                if i == values.len() || relation(&values[i])? != Ordering::Equal {
                    values.insert(i, coordinate.clone());
                }
            }
        }
        Ok(Self(axes, order))
    }

    fn ring(&self, b: &Builder, poly: &Polygon) -> Result<Vec<Point>> {
        let rank = |axis: usize, coordinate: &str| {
            for (i, value) in self.0[axis].iter().enumerate() {
                let relation =
                    self.1.as_ref().and_then(|o| o.compare(axis, value, coordinate)).map_or_else(|| compare(b, value, coordinate), Ok)?;
                if relation == Ordering::Equal {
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
    pub(super) fn read(b: &mut Builder, coords: &[String], end: usize, default: i32, infos: &[String]) -> Result<Self> {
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
        let closed = end == points.len();
        if closed && (end == 4 || end == 5 && b.loop_cases.as_ref().is_some_and(|c| c.try_contours)) {
            for point in points.iter_mut().flatten() {
                *point = triangle::arm(b, std::mem::take(point))?;
            }
        }
        let closing = if end == points.len() && points.first() == points.last() {
            points.pop();
            marks.pop()
        } else if end == points.len() + 1 {
            None
        } else {
            return Err("invalid polygon contour end".into());
        };
        let mut polygon = Self { points, marks, closing, default, hole: None };
        if closed && end == 4 {
            polygon.orient_scaled::<3>(b)?;
            return Ok(polygon);
        }
        let prior = b.needs.borrow().len();
        let grid = match Grid::new(b, &[&polygon]) {
            Ok(grid) => grid,
            Err(reason) if reason == "dynamic polygon vertex order" && polygon.is_box(b) => {
                // Storage followed by direct retrieval needs no relative
                // order of the two x (or y) formulas. Keep the four corners
                // and their edge tags together even when the axes reverse.
                // Subsequent operations must prove their own ordering.
                b.needs.borrow_mut().truncate(prior);
                return Ok(polygon);
            }
            Err(reason) if closed && end == 5 && reason == "dynamic polygon vertex order" => {
                if let Err(problem) = polygon.orient_scaled::<4>(b) {
                    return Err(if problem == "dynamic polygon scale" { problem } else { reason });
                }
                b.needs.borrow_mut().truncate(prior);
                return Ok(polygon);
            }
            Err(reason) => return Err(reason),
        };
        let direction = match winding(&grid.ring(b, &polygon)?) {
            Ok(sign) => sign,
            Err(reason) => {
                // A fixed snapshot can look square only because the
                // search froze its dimensions. Never use that shortcut
                // to displace an editable contour.
                if closed && end == 5 && !b.fixed_size && polygon.orient_scaled::<4>(b).is_ok() {
                    return Ok(polygon);
                }
                return Err(reason);
            }
        };
        if direction < 0 {
            // Keep the first corner. The tag belongs to the edge, not its starting vertex.
            polygon.points[1..].reverse();
            polygon.marks.reverse();
        }
        Ok(polygon)
    }

    fn is_box(&self, b: &Builder) -> bool {
        let [a, c, d, e] = self.points.as_slice() else { return false };
        let spans = |x: &str, y: &str| {
            if x == y || algebra::together(x, -1., y) == Some(0.) {
                return false;
            }
            reckon::Reckon(&b.shared).less(x, y).is_ok_and(|delta| cases::settled(&b.shared, &b.guard, &delta) != Some(0.))
        };
        let sides = |axis: usize| a[axis] == c[axis] && d[axis] == e[axis] && c[1 - axis] == d[1 - axis] && e[1 - axis] == a[1 - axis];
        (sides(0) || sides(1)) && spans(&a[0], &d[0]) && spans(&a[1], &d[1])
    }

    /// A stored contour may be retrieved directly, without clipping. Validate
    /// both rings on one grid. Every occupied cell of the opening must be
    /// surrounded by occupied cells of the outer ring, even at its corners.
    pub(super) fn with_hole(mut self, b: &mut Builder, mut hole: Self) -> Result<Self> {
        if self.closing.is_none() || hole.closing.is_none() {
            return Err("unclosed polygon contours".into());
        }
        let grid = Grid::new(b, &[&self, &hole])?;
        let (width, height) = (grid.0[0].len(), grid.0[1].len());
        charge(b, width * height * 11)?;
        let outer = interior(&grid.ring(b, &self)?, width, height);
        let inner = interior(&grid.ring(b, &hole)?, width, height);
        for (i, &filled) in inner.iter().enumerate() {
            if !filled {
                continue;
            }
            let (x, y) = (i % width, i / width);
            if x == 0
                || y == 0
                || x + 1 >= width
                || y + 1 >= height
                || (y - 1..=y + 1).any(|j| (x - 1..=x + 1).any(|k| !outer[j * width + k]))
            {
                return Err("polygon hole touches or escapes outer contour".into());
            }
        }
        // The hole is clockwise. Retain the tag of each edge when reversing.
        hole.points[1..].reverse();
        hole.marks.reverse();
        self.closing = None;
        self.hole = Some(self.points.len());
        self.points.extend(hole.points);
        self.marks.extend(hole.marks);
        Ok(self)
    }

    pub(super) fn single(&self) -> Result<&Self> {
        if self.hole.is_some() {
            return Err("unsupported operation on polygon with holes".into());
        }
        Ok(self)
    }

    pub(super) fn ends(&self) -> Vec<String> {
        // Multi-contour pends has a leading zero and counts the closing
        // vertex of each ring. The flat coordinate list omits those copies.
        if let Some(at) = self.hole {
            vec!["0".into(), (at + 1).to_string(), (self.points.len() + 2).to_string()]
        } else {
            vec![(self.points.len() + 1).to_string()]
        }
    }

    pub(super) fn vertices(&self) -> Vec<String> {
        let closing = self.closing.as_ref().map(|_| &self.points[0]);
        self.points.iter().chain(closing).flat_map(|[x, y]| [x.clone(), y.clone(), "0".into()]).collect()
    }

    pub(super) fn infos(&self) -> Vec<String> {
        self.marks.iter().chain(&self.closing).cloned().collect()
    }

    /// ResizeContour displaces all sides simultaneously. A positive offset
    /// grows the outer ring. Keep the starting corner, edge data and closure
    /// exactly as stored. No vertex may vanish or cross its opposite side.
    pub(super) fn resize(&self, b: &mut Builder, distance: &str) -> Result<Vec<Self>> {
        if self.points.len() == 3 {
            return self.resize_scaled::<3>(b, distance);
        }
        if !self.is_box(b) {
            if self.points.len() == 4 && self.closing.is_some() {
                return self.resize_scaled::<4>(b, distance);
            }
            return Err("expected rectangular polygon contour".into());
        }
        charge(b, 16)?;
        let less = |a: &str, c: &str| {
            if let (Ok(x), Ok(y)) = (number(a), number(c)) {
                return x < y;
            }
            cases::settled(&b.shared, &b.guard, &format!("({a})<({c})")) == Some(1.)
        };
        let calc = reckon::Reckon(&b.shared);
        let mut moved = self.clone();
        for axis in 0..2 {
            // Opposite corners span each axis, whatever the first side.
            let (a, c) = (&self.points[0][axis], &self.points[2][axis]);
            let (lo, hi) = if less(a, c) {
                (a, c)
            } else if less(c, a) {
                (c, a)
            } else {
                return Err("dynamic polygon vertex order".into());
            };
            let low = calc.less(lo, distance)?;
            let high = calc.sum(hi, distance)?;
            if !less(&low, &high) {
                return Err("polygon resize may change topology".into());
            }
            for point in &mut moved.points {
                let side = &mut point[axis];
                side.clone_from(if side == lo { &low } else { &high });
            }
        }
        Ok(vec![moved])
    }

    pub(super) fn offset(&self, b: &mut Builder, edge: usize, distance: f64) -> Result<Self> {
        if self.points.len() == 3 {
            return Err("expected orthogonal polygon".into());
        }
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

    pub(super) fn clip(&self, b: &mut Builder, other: &Self, subtract: bool) -> Result<Vec<Self>> {
        if self.points.len() == 3 || other.points.len() == 3 {
            return Err("expected orthogonal polygon".into());
        }
        let prior = b.needs.borrow().len();
        match Grid::new(b, &[self, other]) {
            Ok(grid) => self.on_grid(b, other, subtract, grid),
            Err(why) if !subtract && b.size_trial && !b.shared.structural && why == "dynamic polygon vertex order" => {
                b.needs.borrow_mut().truncate(prior);
                let (p, q) = (order::corners(self), order::corners(other));
                let order = order::Order::new(b, &p, &q)?;
                let grid = Grid::ordered(b, &[&p, &q], Some(order))?;
                let result = p.on_grid(b, &q, false, grid)?;
                b.needs.borrow_mut().truncate(prior);
                b.ordered_plan = true;
                Ok(result)
            }
            Err(why) => Err(why),
        }
    }

    fn on_grid(&self, b: &mut Builder, other: &Self, subtract: bool, grid: Grid) -> Result<Vec<Self>> {
        let (a, c) = (grid.ring(b, self)?, grid.ring(b, other)?);
        if grid.1.is_some() && (winding(&a)? < 0 || winding(&c)? < 0) {
            return Err("invalid moving polygon winding".into());
        }
        let (width, height) = (grid.0[0].len(), grid.0[1].len());
        charge(b, width * height * 2)?;
        let inside_a = interior(&a, width, height);
        let inside_c = interior(&c, width, height);
        let mut border = BTreeMap::new();
        let (first, second) = if subtract { (Side::Outside, Side::Cut) } else { (Side::Inside, Side::Inside) };
        let mut tie = Tie { order: grid.1.as_ref(), b, pair: None };
        keep_edges(&mut border, &a, &self.marks, &inside_c, width, first, &mut tie)?;
        keep_edges(&mut border, &c, &other.marks, &inside_a, width, second, &mut tie)?;
        let mut polygons = Vec::new();
        while let Some(&first) = border.keys().next() {
            let mut corners = Vec::new();
            let mut point = first;
            loop {
                let (next, mark, _) = border.remove(&point).ok_or("open polygon clip")?;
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
                    marks.push(tag.to_owned());
                }
            }
            if ring.len() > MAX_VERTICES || polygons.len() >= MAX_POLYGONS {
                return Err("polygon clip size limit".into());
            }
            charge(b, ring.len() * ring.len())?;
            if winding(&ring)? < 0 {
                return Err("unsupported polygon clip hole".into());
            }
            let points = ring.into_iter().map(|p| grid.position(p)).collect();
            let closing = self.closing.as_ref().map(|_| self.default.to_string());
            polygons.push(Self { points, marks, closing, default: self.default, hole: None });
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

type Border<'a> = BTreeMap<Point, (Point, &'a str, usize)>;

struct Tie<'a> {
    order: Option<&'a order::Order>,
    b: &'a mut Builder,
    pair: Option<(usize, usize)>,
}

impl Tie<'_> {
    fn second(&mut self, sources: (usize, usize)) -> Result<bool> {
        // Several grid cells can split the same coincident pair. Separate
        // pairs could choose independently; one replay cannot prove them.
        if !self.order.is_some_and(|o| o.exact) || self.pair.is_some_and(|p| p != sources) || self.pair.is_none() && self.b.edge_seen {
            return Err("ambiguous polygon boundary".into());
        }
        let Some(answer) = self.b.edge_choice else {
            self.b.edge_valid_if = self.order.and_then(|o| o.valid_if.clone());
            return Err("ambiguous inherited polygon edge".into());
        };
        self.b.edge_seen = true;
        self.pair = Some(sources);
        Ok(answer)
    }
}

/// The interior of each input ring is to the left of its edges. For a
/// subtraction the new edges run backwards along the cutter. Both adjacent
/// cells must be in the original ring, or the edge is merely a shared seam.
#[derive(Clone, Copy)]
enum Side {
    Inside,
    Outside,
    Cut,
}

fn keep_edges<'a>(
    border: &mut Border<'a>,
    ring: &[Point],
    marks: &'a [String],
    inside: &[bool],
    width: usize,
    side: Side,
    tie: &mut Tie<'_>,
) -> Result<()> {
    for (index, ((mut p, q), mark)) in edges(ring).zip(marks.iter().map(String::as_str)).enumerate() {
        let axis = usize::from(p[0] == q[0]);
        while p != q {
            let mut next = p;
            if p[axis] < q[axis] {
                next[axis] += 1;
            } else {
                next[axis] -= 1;
            }
            let adjacent = |left: bool| {
                let x = p[0].min(next[0]).checked_sub(usize::from(axis == 1 && (p[1] < next[1]) == left))?;
                let y = p[1].min(next[1]).checked_sub(usize::from(axis == 0 && (p[0] > next[0]) == left))?;
                inside.get(y * width + x).copied()
            };
            let left = adjacent(true).ok_or("invalid polygon winding")?;
            let retain = match side {
                Side::Inside => left,
                Side::Outside => !left,
                Side::Cut => left && adjacent(false).unwrap_or(false),
            };
            let (start, end) = if matches!(side, Side::Cut) { (next, p) } else { (p, next) };
            if retain && let Some(previous) = border.insert(start, (end, mark, index)) {
                if previous.0 != end {
                    return Err("ambiguous polygon boundary".into());
                }
                if previous.1 != mark && !tie.second((previous.2, index))? {
                    border.insert(start, previous);
                }
            }
            p = next;
        }
    }
    Ok(())
}
