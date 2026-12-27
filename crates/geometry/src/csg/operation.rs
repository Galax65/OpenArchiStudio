//! Solid element operations. Keep the two boundaries separate until the
//! caller has assigned finishes to the newly exposed faces.
use super::*;

#[derive(Clone, Copy, Debug)]
pub enum Operation {
    Subtract,
    SubtractUp,
    SubtractDown,
    Intersect,
    Union,
}

/// Outward-facing triangles of one result. Each source index refers to
/// the same side's input slice, including after a face has been split.
/// The vertical walls of a sweep belong to the face they started from.
#[derive(Debug, Default)]
pub struct Facets {
    pub target: Vec<[P3; 3]>,
    pub operator: Vec<[P3; 3]>,
    pub target_sources: Vec<usize>,
    pub operator_sources: Vec<usize>,
}

impl Facets {
    fn unchanged(target: &[[P3; 3]], operator: &[[P3; 3]]) -> Result<Self, String> {
        if target.len() + operator.len() > MAX_TRIANGLES {
            return Err(TOO_MUCH.into());
        }
        Ok(Self {
            target: target.to_vec(),
            operator: operator.to_vec(),
            target_sources: (0..target.len()).collect(),
            operator_sources: (0..operator.len()).collect(),
        })
    }

    fn finish(a: Bsp, b: Bsp, origin: P3, meter: &mut Meter) -> Result<Self, String> {
        let mut result = Self::default();
        let mut left = MAX_TRIANGLES;
        for (tree, faces, sources) in
            [(a, &mut result.target, &mut result.target_sources), (b, &mut result.operator, &mut result.operator_sources)]
        {
            for p in polygons(tree) {
                meter.work(p.v.len())?;
                for t in p.triangles() {
                    left = left.checked_sub(1).ok_or(TOO_MUCH)?;
                    faces.push(t.map(|v| add(v, origin)));
                    sources.push(p.source);
                }
            }
        }
        Ok(result)
    }
}

fn polygons(tree: Bsp) -> impl Iterator<Item = Poly> {
    tree.nodes.into_iter().flat_map(|node| node.polys)
}

fn tree(faces: Vec<Poly>, meter: &mut Meter) -> Result<Bsp, String> {
    let mut tree = Bsp { nodes: Vec::new() };
    tree.build(faces, meter)?;
    Ok(tree)
}

/// Union keeps the exterior of each shell. On coincident, equally
/// oriented patches the target wins. Clipping the other surface in both
/// windings removes its duplicate there and internal contact faces.
/// Subtraction is the complement of (!A union B), intersection that of
/// (!A union !B). No final BSP rebuild is needed to return the boundaries.
fn boundaries(a: Vec<Poly>, b: Vec<Poly>, op: Operation, meter: &mut Meter) -> Result<(Bsp, Bsp), String> {
    let (mut a, mut b) = (tree(a, meter)?, tree(b, meter)?);
    let complement = !matches!(op, Operation::Union);
    if complement {
        a.invert();
    }
    if matches!(op, Operation::Intersect) {
        b.invert();
    }
    a.clip_to(&b, meter)?;
    b.clip_to(&a, meter)?;
    b.invert();
    b.clip_to(&a, meter)?;
    // B is already reversed for the complement.
    if complement {
        a.invert();
    } else {
        b.invert();
    }
    Ok((a, b))
}

/// A cap parallel to XY and strictly beyond both solids, and a wall for
/// each edge of the original triangle. The inclined starting plane stays.
fn prism(base: Poly, sign: f64, z: f64) -> Vec<Poly> {
    let cap = |[x, y, _]: P3| [x, y, z];
    let mut faces = Vec::with_capacity(5);
    faces.push(Poly { v: base.v.iter().rev().copied().map(cap).collect(), n: [0., 0., sign], w: sign * z, source: base.source });
    for i in 0..3 {
        let (a, b) = (base.v[i], base.v[(i + 1) % 3]);
        let [dx, dy, _] = sub(b, a);
        let n = mul([-dy, dx, 0.], sign / dx.hypot(dy));
        faces.push(Poly { v: vec![b, a, cap(a), cap(b)], n, w: dot(n, a), source: base.source });
    }
    faces.push(base);
    faces
}

fn merge(a: Vec<Poly>, b: Vec<Poly>, meter: &mut Meter) -> Result<Vec<Poly>, String> {
    if a.is_empty() {
        return Ok(b);
    }
    let (a, b) = boundaries(a, b, Operation::Union, meter)?;
    let mut faces = Vec::new();
    for p in polygons(a).chain(polygons(b)) {
        if faces.len() >= MAX_TRIANGLES {
            return Err(TOO_MUCH.into());
        }
        faces.push(p);
    }
    Ok(faces)
}

/// Sweep all entry faces along the vertical ray. Their union takes the
/// first hit at each XY, including where projections overlap. A shaft
/// contains no entry face, so it remains open. Merge equal-size batches
/// first to avoid cutting a growing staircase once per tread triangle.
fn sweep(
    faces: impl Iterator<Item = Poly>,
    (mut lo, mut hi): (P3, P3),
    (bottom, top): (P3, P3),
    up: bool,
    meter: &mut Meter,
) -> Result<Vec<Poly>, String> {
    let (sign, z) = if up {
        lo[2] = f64::NEG_INFINITY;
        (1., hi[2].max(top[2]) + 1.)
    } else {
        hi[2] = f64::INFINITY;
        (-1., lo[2].min(bottom[2]) - 1.)
    };
    let mut batches: Vec<Option<Vec<Poly>>> = Vec::new();
    'face: for face in faces {
        if sign * face.n[2] >= 0. || beyond(&face, lo, hi) {
            continue;
        }
        // A vertical side, including one rotated in plan, must not give
        // the partition a prism narrower than its plane tolerance.
        let (u, v) = (sub(face.v[1], face.v[0]), sub(face.v[2], face.v[0]));
        let longest = [u, v, sub(v, u)].into_iter().map(|d| d[0].hypot(d[1])).fold(0., f64::max);
        if cross(u, v)[2].abs() <= EPS * longest {
            continue;
        }
        meter.work(18)?;
        let mut part = prism(face, sign, z);
        for batch in &mut batches {
            let Some(first) = batch.take() else {
                *batch = Some(part);
                continue 'face;
            };
            part = merge(first, part, meter)?;
        }
        batches.push(Some(part));
    }
    batches.into_iter().rev().flatten().try_fold(Vec::new(), |a, b| merge(a, b, meter))
}

/// Apply a solid operation to two closed, outward-oriented meshes in mm.
/// Both vertical subtractions start at the operator even if there is a gap
/// between the solids. The returned mesh is in the input coordinate system.
pub fn operate(target: &[[P3; 3]], operator: &[[P3; 3]], op: Operation, meter: &mut Meter) -> Result<Facets, String> {
    if target.len().max(operator.len()) > MAX_TRIANGLES {
        return Err(TOO_MUCH.into());
    }
    meter.work(3 * (target.len() + operator.len()))?;
    if target.iter().chain(operator).flatten().flatten().any(|x| !x.is_finite()) {
        return Err("non-finite solid coordinate".into());
    }
    let ((lo, hi), (bottom, top)) = (bounds(target), bounds(operator));
    let away = |k: usize| bottom[k] > hi[k] + EPS || top[k] < lo[k] - EPS;
    let vertical = matches!(op, Operation::SubtractUp | Operation::SubtractDown);
    let separated = match op {
        Operation::SubtractUp => bottom[2] >= hi[2] - EPS,
        Operation::SubtractDown => top[2] <= lo[2] + EPS,
        _ => away(2),
    };
    if target.is_empty() || operator.is_empty() || away(0) || away(1) || separated {
        return match op {
            Operation::Intersect => Ok(Facets::default()),
            Operation::Union => Facets::unchanged(target, operator),
            _ => Facets::unchanged(target, &[]),
        };
    }
    // Work near the target even for a part far from the project origin.
    let origin = mul(add(lo, hi), 0.5);
    let local = |v| sub(v, origin);
    let face = |(source, t): (usize, &[P3; 3])| {
        Poly::of(&t.map(local)).map(|mut p| {
            p.source = source;
            p
        })
    };
    let tool = operator.iter().enumerate().filter_map(face);
    let b = if vertical {
        sweep(tool, (local(lo), local(hi)), (local(bottom), local(top)), matches!(op, Operation::SubtractUp), meter)?
    } else {
        tool.collect()
    };
    if b.is_empty() {
        return if matches!(op, Operation::Intersect) { Ok(Facets::default()) } else { Facets::unchanged(target, &[]) };
    }
    let a: Vec<_> = target.iter().enumerate().filter_map(face).collect();
    if a.is_empty() {
        return if matches!(op, Operation::Union) { Facets::unchanged(&[], operator) } else { Ok(Facets::default()) };
    }
    let (a, b) = boundaries(a, b, op, meter)?;
    Facets::finish(a, b, origin, meter)
}
