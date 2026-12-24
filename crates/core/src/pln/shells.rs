//! Planar extruded shells. Their boundary and each cut have their own
//! projection plane. Retain the curves and constraints in an object sketch.
use super::{Data, Id, Project, Result, object_definitions::Shape, require, round};
use crate::geom::{self, P2};
use serde_json::json;

#[derive(Clone, Copy)]
struct Edge {
    a: P2,
    b: P2,
    turn: f64,
}

const JOIN: f64 = 0.005;

// Two copies of one aperture remove material only once. Compare whole
// contours before cancelling shared edges, including reversed arc sweeps.
fn same_cut(a: &[Edge], b: &[Edge]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let n = a.len();
    b.iter().enumerate().any(|(i, e)| {
        if a[0].a.dist(e.a) > JOIN {
            return false;
        }
        a.iter().enumerate().all(|(j, p)| {
            let q = b[(i + j) % n];
            p.a.dist(q.a) <= JOIN && (p.turn - q.turn).abs() < 1e-8
        }) || a.iter().enumerate().all(|(j, p)| {
            let q = b[(i + n - 1 - j) % n];
            p.a.dist(q.b) <= JOIN && (p.turn + q.turn).abs() < 1e-8
        })
    })
}

/// Clip the edges of a rectangular base where a cut reaches its side.
/// A side can coincide with several shorter segments. An arc and a
/// chord with the same endpoints still bound a region.
fn stitch(edges: &[Edge]) -> Result<Vec<Edge>> {
    require(edges.len() <= 2048, "shell sketch complexity")?;
    let mut points = Vec::<P2>::new();
    let mut vertex = |p: P2| {
        points.iter().position(|q| q.dist(p) <= JOIN).unwrap_or_else(|| {
            points.push(p);
            points.len() - 1
        })
    };
    let indices: Vec<_> = edges.iter().map(|e| (vertex(e.a), vertex(e.b))).collect();
    let mut result = Vec::new();
    let mut lines = std::collections::BTreeSet::new();
    for (&e, (i, j)) in edges.iter().zip(indices) {
        require(i != j, "collapsed shell edge")?;
        if e.turn != 0. {
            result.push(Edge { a: points[i], b: points[j], turn: e.turn });
            continue;
        }
        let mut cuts: Vec<_> = points
            .iter()
            .enumerate()
            .filter(|&(_, p)| geom::dist_to_segment(*p, e.a, e.b) < JOIN)
            .map(|(k, p)| (geom::param_on_segment(*p, e.a, e.b), k))
            .collect();
        cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
        for w in cuts.windows(2) {
            let (i, j) = (w[0].1, w[1].1);
            let key = (i.min(j), i.max(j));
            if !lines.insert(key) {
                lines.remove(&key);
            }
        }
    }
    result.extend(lines.into_iter().map(|(i, j)| Edge { a: points[i], b: points[j], turn: 0. }));
    require(!result.is_empty() && result.len() <= 2048, "shell sketch edges")?;
    Ok(result)
}

fn boundary(v: Data<'_>, at: usize, matrix: usize, axis: usize, flip: f64, edges: &mut Vec<Edge>) -> Result<()> {
    let n = v.int(at + 32)?;
    let arcs = v.int(at + 36)?;
    require((3..=2049).contains(&n) && arcs < n && v.int(at + 40)? == 1 && edges.len() + n <= 2049, "shell contour counts")?;
    let row = matrix + 32 * axis;
    let (a, b, x) = (flip * v.number(row)?, flip * v.number(row + 8)?, flip * v.mm(row + 24)?);
    let (c, d, y) = (v.number(matrix + 64)?, v.number(matrix + 72)?, v.mm(matrix + 88)?);
    let det = a * d - b * c;
    require((det.abs() - 1.).abs() < 1e-6, "oblique shell contour")?;
    let mut turns = vec![0.; n - 1];
    for j in 0..arcs {
        let i = at + 76 + 16 * (n + j);
        let k = v.int(i)?;
        require(k > 0 && k < n && v.int(i + 4)? == k + 1, "shell arc edge")?;
        let angle = v.number(i + 8)?.to_degrees() * det.signum();
        require(angle.abs() < 360. && angle.abs() > 1e-6, "shell contour angle")?;
        turns[k - 1] = angle;
    }
    let point = |i: usize| -> Result<P2> {
        let [u, w] = v.point(at + 60 + 16 * i)?;
        Ok(P2(round(a * u + b * w + x), round(c * u + d * w + y)))
    };
    require(point(0)?.dist(point(n - 1)?) <= JOIN, "open shell contour")?;
    for (j, turn) in turns.into_iter().enumerate() {
        edges.push(Edge { a: point(j)?, b: point(j + 1)?, turn });
    }
    Ok(())
}

struct Extrusion {
    span_limits: Option<[f64; 2]>,
    edges: Vec<Edge>,
    /// Count of edges on the reference side of a folded sheet. Zero
    /// means the sketch itself is the reference surface.
    reference_edges: usize,
    offset: P2,
    xz: bool,
    depth: f64,
    height: f64,
    base: f64,
}

/// A folded sheet swept horizontally. Build its section with mitred
/// returns. The open ends stay square to the first and last segment.
fn folded(v: Data<'_>, tail: usize, thickness: f64) -> Result<Extrusion> {
    let [dx, dy, dz] = v.point(tail + 289)?;
    let normal = P2(v.number(336)?, v.number(368)?);
    let tangent = P2(v.number(344)?, v.number(376)?);
    let xz = tangent.0.abs() > tangent.1.abs();
    let flip = if xz { tangent.0 } else { tangent.1 };
    require(
        dx > 0.
            && dy.abs() < JOIN
            && dz.abs() < JOIN
            && (flip.abs() - 1.).abs() < 1e-6
            && normal.dot(tangent).abs() < 1e-6
            && (normal.length() - 1.).abs() < 1e-6
            && (v.number(tail + 321)? + 1.).abs() < 1e-6
            && v.byte(tail + 4)? == 0,
        "folded shell axes",
    )?;
    let mut path = Vec::new();
    for i in 0..4 {
        let [u, z] = v.point(tail + 79 + 16 * i)?;
        path.push(P2(-u, z));
    }
    // A retraced profile has only two distinct segments. A profile
    // returning along the base has its other three sides enabled.
    match v.int(tail + 169)? {
        2 if path[1].dist(path[3]) <= JOIN => {
            path.pop();
        }
        4 if (path[0].1 - path[1].1).abs() <= JOIN => path[1..].reverse(),
        _ => return Err("unsupported shell return".into()),
    }
    let sides: Vec<_> = path.windows(2).map(|p| (p[1] - p[0]).unit().perp()).collect();
    let mut ring = path.clone();
    for (i, &p) in path.iter().enumerate().rev() {
        let a = sides[i.saturating_sub(1)];
        let b = sides[i.min(sides.len() - 1)];
        let d = 1. + a.dot(b);
        require(d > 1e-6, "reversed shell edge")?;
        ring.push(p + (a + b) * (thickness / d));
    }
    let mut top = f64::NEG_INFINITY;
    let mut low = f64::INFINITY;
    for p in &mut ring {
        p.0 = round(flip * p.0);
        top = top.max(p.1);
        low = low.min(p.1);
    }
    for p in &mut ring {
        p.1 = round(p.1 - low);
    }
    let edges = geom::ring_edges(&ring).map(|(a, b)| Edge { a, b, turn: 0. }).collect();
    Ok(Extrusion {
        span_limits: None,
        edges,
        reference_edges: path.len() - 1,
        offset: normal * (dx / 2.),
        xz,
        depth: dx,
        height: round(top - low),
        base: low,
    })
}

/// Sweep a straight or circular profile lying in a vertical plane. The
/// shell's local generator origin is independent of the model transform.
fn vaulted(v: Data<'_>, tail: usize, thickness: f64, arcs: usize) -> Result<(Extrusion, f64)> {
    let at = tail + 207 + 32 * arcs;
    let [x, y, z] = v.point(at)?;
    let [dx, dy, dz] = v.point(at + 24)?;
    let dir = P2(v.number(at + 48)?, v.number(at + 56)?);
    let sweep = P2(dx, dy);
    require(
        dz.abs() < JOIN
            && sweep.length() > JOIN
            && (dir.length() - 1.).abs() < 1e-6
            && dir.dot(sweep).abs() < JOIN
            && (v.number(416)? - 1.).abs() < 1e-6,
        "inclined shell axes",
    )?;
    let vector = |p: P2| -> Result<P2> { Ok(P2(p.0 * v.number(336)? + p.1 * v.number(344)?, p.0 * v.number(368)? + p.1 * v.number(376)?)) };
    let axis = vector(dir)?;
    let mut edges = Vec::new();
    let a = P2(v.mm(tail + 79)?, v.mm(tail + 87)?);
    let b = P2(v.mm(tail + 95)?, v.mm(tail + 103)?);
    require(a.dist(b) > JOIN, "shell generator span")?;
    let side = if v.byte(tail + 4)? == 0 { -thickness } else { thickness };
    let (c, d, turn, crest) = if arcs == 0 {
        let n = (b - a).unit().perp() * side;
        (b + n, a + n, 0., f64::NEG_INFINITY)
    } else {
        require(v.int(tail + 143)? == 1 && v.int(tail + 147)? == 2, "shell generator arc")?;
        let angle = v.number(tail + 151)?;
        require(angle.abs() > 0.001 && angle.abs() < std::f64::consts::TAU - 0.001, "shell generator turn")?;
        let center = (a + b) * 0.5 + (b - a).perp() * (0.5 / (angle * 0.5).tan());
        let radius = a.dist(center);
        require(radius > thickness, "shell generator radius")?;
        let inner = |p: P2| p + (p - center).unit() * (angle.signum() * side);
        (inner(b), inner(a), angle.to_degrees(), center.1 + radius)
    };
    let base = a.1.min(b.1).min(c.1).min(d.1);
    let height = a.1.max(b.1).max(c.1).max(d.1).max(crest) - base;
    let lift = |p: P2| P2(p.0, p.1 - base);
    for (p, q, turn) in [(a, b, turn), (b, c, 0.), (c, d, -turn), (d, a, 0.)] {
        edges.push(Edge { a: lift(p), b: lift(q), turn });
    }
    let offset = vector(P2(x, y) + sweep * 0.5)?;
    let angle = axis.1.atan2(axis.0).to_degrees();
    Ok((Extrusion { span_limits: None, edges, reference_edges: 1, offset, xz: true, depth: sweep.length(), height, base: z + base }, angle))
}

impl Project<'_> {
    pub(super) fn shell(&mut self, id: Id, v: Data<'_>, floor: i32) -> Result<()> {
        let thickness = v.mm(135)?;
        let size = v.int(438)?;
        let vertices = v.int(477)?;
        let plane = match (size, vertices) {
            (59, 0) => 554,
            (271, 4) | (279, 5) | (319, 6) => 445 + size + 139 + (vertices - 4) * 27,
            _ => return Err("unsupported shell contour format".into()),
        };
        let count = v.int(plane + 98)?;
        require(count <= 256 && thickness > 0., "shell cuts and thickness")?;
        let mut tail = plane + 102;
        let mut cuts = Vec::new();
        for _ in 0..count {
            let n = v.int(tail + 2)?;
            require(n >= 170 && tail + n + 6 <= v.0.len(), "shell cut record")?;
            cuts.push((tail + 17, tail + n - 102));
            tail += n + 6;
        }
        if vertices == 0 && cuts.is_empty() && v.int(tail + 51)? == 5 && v.int(tail + 55)? == 0 {
            return self.extrusion(id, v, floor, folded(v, tail, thickness)?, 0.);
        }
        let arcs = v.int(tail + 55)?;
        if vertices == 0 && cuts.is_empty() && v.int(tail + 51)? == 3 && arcs <= 1 && v.mm(tail + 247 + 32 * arcs)?.abs() < JOIN {
            let (section, angle) = vaulted(v, tail, thickness, arcs)?;
            return self.extrusion(id, v, floor, section, angle);
        }
        require(v.int(tail + 51)? == 3 && arcs == 0, "nonlinear shell generator")?;
        let local = |i| -> Result<P2> {
            let [u, w] = v.point(i)?;
            Ok(P2(u * v.number(tail + 255)?, w))
        };
        let (p, q) = (local(tail + 79)?, local(tail + 95)?);
        let [dx, dy, height] = v.point(tail + 231)?;
        require(dx.abs() < JOIN && dy.abs() < JOIN && height > 0. && p.dist(q) > JOIN, "inclined shell sweep")?;
        let dir = (q - p).unit();
        let normal = dir.perp() * if v.byte(tail + 4)? == 0 { 1. } else { -1. };
        let axis = usize::from(dir.1.abs() > dir.0.abs());
        let vector =
            |p: P2| -> Result<P2> { Ok(P2(p.0 * v.number(336)? + p.1 * v.number(344)?, p.0 * v.number(368)? + p.1 * v.number(376)?)) };
        let unit = vector(if axis == 0 { P2(1., 0.) } else { P2(0., 1.) })?;
        let xz = unit.0.abs() > unit.1.abs();
        let flip = if xz { unit.0 } else { unit.1 };
        require(
            (flip.abs() - 1.).abs() < 1e-6 && dir.0.abs().min(dir.1.abs()) < 1e-6 && (v.number(416)? - 1.).abs() < 1e-6,
            "tilted shell",
        )?;
        let [x, y, z] = v.point(tail + 207)?;
        let origin = P2(x, y);
        let station = |p: P2| if axis == 0 { flip * p.0 } else { flip * p.1 };
        let (a, b) = (station(origin + p), station(origin + q));
        let (left, right) = (a.min(b), a.max(b));
        let mut edges = Vec::new();
        if vertices == 0 {
            let ring = [P2(a, z), P2(b, z), P2(b, z + height), P2(a, z + height)];
            edges.extend(geom::ring_edges(&ring).map(|(a, b)| Edge { a, b, turn: 0. }));
        } else {
            boundary(v, 445, plane, axis, flip, &mut edges)?;
        }
        let mut seen = Vec::<std::ops::Range<usize>>::new();
        for (start, matrix) in cuts {
            let begin = edges.len();
            boundary(v, start, matrix, axis, flip, &mut edges)?;
            let ring = &edges[begin..];
            // A disjoint cutting polygon is not a second solid. Curved
            // contours may extend past their end stations, so trim them later.
            if ring.iter().all(|e| e.turn == 0.)
                && (ring.iter().all(|e| e.a.0 <= left)
                    || ring.iter().all(|e| e.a.0 >= right)
                    || ring.iter().all(|e| e.a.1 <= z)
                    || ring.iter().all(|e| e.a.1 >= z + height))
                || seen.iter().any(|range| same_cut(&edges[range.clone()], ring))
            {
                edges.truncate(begin);
            } else {
                seen.push(begin..edges.len());
            }
        }
        if z != 0. {
            for edge in &mut edges {
                edge.a.1 -= z;
                edge.b.1 -= z;
            }
        }
        let edges = stitch(&edges)?;
        let offset = vector(normal * (thickness / 2.))? + if xz { P2(0., vector(origin + p)?.1) } else { P2(vector(origin + p)?.0, 0.) };
        let section =
            Extrusion { span_limits: Some([left, right]), edges, reference_edges: 0, offset, xz, depth: thickness, height, base: z };
        self.extrusion(id, v, floor, section, 0.)
    }

    fn extrusion(&mut self, id: Id, v: Data<'_>, floor: i32, section: Extrusion, angle: f64) -> Result<()> {
        let Extrusion { span_limits, edges, reference_edges, offset, xz, depth: thickness, height, base } = section;
        require(height > JOIN, "shell height")?;
        let curves: Vec<_> = edges
            .iter()
            .map(|e| {
                let mut line = crate::sketch::SketchLine::new(e.a, e.b);
                if e.turn != 0. {
                    line.curve = crate::curves::Curve::Poly { points: vec![e.a, e.b], arcs: vec![e.turn], closed: false };
                }
                line
            })
            .collect();
        crate::sketch::solve(&curves).map_err(|why| format!("invalid shell sketch: {:?}", why.first()))?;
        let lo = edges.iter().flat_map(|e| [e.a.0, e.b.0]).fold(f64::INFINITY, f64::min);
        let hi = edges.iter().flat_map(|e| [e.a.0, e.b.0]).fold(f64::NEG_INFINITY, f64::max);
        require(hi - lo > JOIN, "shell width")?;
        let centre = (hi + lo) / 2.;
        let (span, depth) = if xz { ("Width", "Depth") } else { ("Depth", "Width") };
        let factor = |name: &str, r: f64| format!("{}{name} * {:.12}", if r < 0. { "-" } else { "" }, r.abs());
        let u = |p: P2| [factor(span, (p.0 - centre) / (hi - lo)), factor("Height", p.1 / height)];
        let sketch: Vec<_> = edges
            .iter()
            .map(|e| {
                let mut line = json!({"start":u(e.a),"end":u(e.b)});
                if e.turn != 0. {
                    line["turn"] = json!(e.turn);
                }
                line
            })
            .collect();
        let at = P2(v.mm(360)?, v.mm(392)?)
            + offset
            + if xz { P2(centre * angle.to_radians().cos(), centre * angle.to_radians().sin()) } else { P2(0., centre) };
        let mat = self.finish(v.int(148)?)?;
        let mut dims = json!({(span):round(hi-lo),(depth):thickness,"Height":height,"Finish":mat});
        if reference_edges != 0 {
            dims["Reference Edges"] = json!(reference_edges);
        }
        let mut form = json!({"plane":if xz{"xz"}else{"yz"},"sketch":sketch,
            "from":format!("-{depth} / 2"),"to":format!("{depth} / 2"),"material":"Finish"});
        if let Some([left, right]) = span_limits {
            let curved = edges.iter().any(|e| e.turn != 0.);
            if curved {
                form["tangent_arcs"] = json!(true);
            }
            if curved
                || lo < left - JOIN
                || hi > right + JOIN
                || edges.iter().flat_map(|e| [e.a.1, e.b.1]).any(|v| v < -JOIN || v > height + JOIN)
            {
                let limit = |v| factor(span, (v - centre) / (hi - lo));
                form["profile_bounds"] = json!([limit(left), 0, limit(right), "Height"]);
            }
        }
        // The observed barrel vault uses tangents at ten-degree intervals.
        // Its supporting wall follows those same planes, including when
        // the wall is the operator cutting other construction elements.
        if xz && reference_edges == 1 && edges.len() == 4 && edges[0].turn != 0. {
            form["tangent_segments"] = json!(36);
        }
        let shape = Shape { dims, forms: vec![form], ..Default::default() };
        self.objects.register(
            "generic",
            "Оболочка",
            shape,
            Some((id, json!({"level":super::native_guid(self.levels[&floor].source),"at":at,"angle":angle,"offset":v.mm(424)?+base}))),
        );
        self.report.partial(id, "shell converted to an editable profile and extrusion");
        Ok(())
    }
}
