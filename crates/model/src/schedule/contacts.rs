//! Area of a finish in contact with other faces in the same plane.
//! Test only coincident, oppositely oriented surfaces. A nearby parallel
//! wall and a different layer combination must not hide this finish.

use crate::geom;
use crate::geom::P2;
use crate::model::Id;
use crate::view3d::P3;
use crate::view3d::cross;
use crate::view3d::dot;
use crate::view3d::sub;
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub(super) struct Face {
    owner: Id,
    points: [P2; 3],
    pub normal: P3,
    distance: f64,
    scale: f64,
    lo: P2,
    hi: P2,
}

type Bucket = [i64; 4];

impl Face {
    pub(super) fn new(owner: Id, [a, b, c]: [P3; 3]) -> Option<Self> {
        let n = cross(sub(b, a), sub(c, a));
        let len = dot(n, n).sqrt();
        if len <= 1e-8 || !len.is_finite() {
            return None;
        }
        let normal = n.map(|q| q / len);
        let k = (0..3).max_by(|&i, &j| n[i].abs().total_cmp(&n[j].abs()))?;
        let points = [a, b, c].map(|p| P2(p[(k + 1) % 3], p[(k + 2) % 3]));
        let lo = points.iter().fold(points[0], |v, q| P2(v.0.min(q.0), v.1.min(q.1)));
        let hi = points.iter().fold(points[0], |v, q| P2(v.0.max(q.0), v.1.max(q.1)));
        Some(Self { owner, points, normal, distance: dot(a, normal), scale: normal[k].abs().recip(), lo, hi })
    }

    fn key(&self, sign: f64) -> Bucket {
        let [x, y, z] = self.normal.map(|n| (n * sign * 1e6).round() as i64);
        [x, y, z, (self.distance * sign * 10.).round() as i64]
    }
}

#[derive(Default)]
struct Masks {
    faces: Vec<Face>,
    reach: Vec<f64>,
}

#[derive(Default)]
pub(super) struct Contacts(HashMap<Bucket, Masks>);

impl Contacts {
    pub(super) fn add(&mut self, f: Face) {
        self.0.entry(f.key(1.)).or_default().faces.push(f);
    }

    /// The common planes of floors and tops may contain thousands of
    /// small faces. Skip runs whose entire horizontal extent is outside.
    pub(super) fn index(&mut self) {
        for masks in self.0.values_mut() {
            masks.faces.sort_by(|a, b| a.lo.0.total_cmp(&b.lo.0));
            let mut end = f64::NEG_INFINITY;
            masks.reach.clear();
            masks.reach.extend(masks.faces.iter().map(|f| {
                end = end.max(f.hi.0);
                end
            }));
        }
    }

    pub(super) fn area(&self, face: Face) -> f64 {
        let gross = geom::area(&face.points).abs() * face.scale;
        let Some(masks) = self.0.get(&face.key(-1.)) else { return gross };
        let mut pieces = Vec::new();
        let start = masks.reach.partition_point(|&x| x <= face.lo.0);
        for other in &masks.faces[start..] {
            if other.lo.0 >= face.hi.0 {
                break;
            }
            if other.owner == face.owner
                || face.lo.0 >= other.hi.0
                || face.lo.1 >= other.hi.1
                || face.hi.0 <= other.lo.0
                || face.hi.1 <= other.lo.1
                || (face.distance + other.distance).abs() > 0.01
                || dot(face.normal, other.normal) > -1. + 1e-12
            {
                continue;
            }
            if pieces.is_empty() {
                pieces.push(face.points.to_vec());
            }
            pieces = pieces
                .into_iter()
                .flat_map(|p| {
                    if p.iter().all(|v| v.0 <= other.lo.0)
                        || p.iter().all(|v| v.0 >= other.hi.0)
                        || p.iter().all(|v| v.1 <= other.lo.1)
                        || p.iter().all(|v| v.1 >= other.hi.1)
                    {
                        vec![p]
                    } else {
                        geom::subtract_convex(&p, &other.points)
                    }
                })
                .collect();
            if pieces.is_empty() {
                return 0.;
            }
        }
        if pieces.is_empty() { gross } else { pieces.iter().map(|p| geom::area(p).abs()).sum::<f64>() * face.scale }
    }
}
