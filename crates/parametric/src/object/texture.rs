//! Object texture coordinates. Projection frames follow the object through copies and placement.
//! Explicit vertex coordinates are tile fractions and follow the winding of the triangle.
use super::{Expr, Form, Frame, P3, Piece, Transform};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Projection {
    Plane,
    PlanarBox,
    Box,
    Cylinder,
    Capped,
    Sphere,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Definition {
    Axes {
        projection: Projection,
        /// One set of axes for the entire form array, in the object's
        /// coordinate system. Placing the object still moves those axes.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        shared: bool,
        /// Apply this projection only when the expression is nonzero.
        /// The form itself can remain visible with its ordinary mapping.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enabled: Option<Expr>,
        /// Origin, then endpoints of the three axes. All points are in millimetres.
        points: Box<[[Expr; 3]; 4]>,
        #[serde(default)]
        align: [bool; 3],
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        transforms: Vec<Transform>,
    },
    Vertices {
        uv: Arc<Vec<[Expr; 2]>>,
        /// When present, one zero-based texture index per face corner, in
        /// outline and hole order. An absent list uses geometric vertex IDs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        corner_indices: Option<Arc<Vec<u32>>>,
    },
}

impl Definition {
    pub(super) fn exprs(&self) -> impl Iterator<Item = &Expr> {
        let mut condition = None;
        let (points, steps, pairs): (&[[Expr; 3]], &[Transform], &[[Expr; 2]]) = match self {
            Self::Axes { points, transforms, enabled, .. } => {
                condition = enabled.as_ref();
                (points.as_slice(), transforms, &[])
            }
            Self::Vertices { uv, .. } => (&[], &[], uv.as_slice()),
        };
        condition.into_iter().chain(points.iter().flatten()).chain(steps.iter().flat_map(Transform::exprs)).chain(pairs.iter().flatten())
    }

    pub(super) fn exprs_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        let mut condition = None;
        let (points, steps, pairs): (&mut [[Expr; 3]], &mut [Transform], &mut [[Expr; 2]]) = match self {
            Self::Axes { points, transforms, enabled, .. } => {
                condition = enabled.as_mut();
                (points.as_mut_slice(), transforms, &mut [])
            }
            Self::Vertices { uv, .. } => (&mut [], &mut [], Arc::make_mut(uv).as_mut_slice()),
        };
        condition
            .into_iter()
            .chain(points.iter_mut().flatten())
            .chain(steps.iter_mut().flat_map(Transform::exprs_mut))
            .chain(pairs.iter_mut().flatten())
    }

    pub(super) fn check(&self, form: &Form) -> Result<(), String> {
        match self {
            Self::Vertices { uv, corner_indices } => {
                let p = form.polyhedron.as_ref().ok_or("a vertex texture needs a polyhedron")?;
                if uv.is_empty() || uv.len() > super::MAX_CORNERS {
                    return Err("invalid number of vertex texture coordinates".into());
                }
                if let Some(ids) = corner_indices {
                    if ids.is_empty() || ids.len() != p.faces.iter().flatten().map(Vec::len).sum::<usize>() {
                        return Err("a texture needs one index per face corner".into());
                    }
                    if ids.iter().any(|&i| i as usize >= uv.len()) {
                        return Err("invalid face corner texture index".into());
                    }
                } else if p.points.len() != uv.len() {
                    return Err("a texture needs one pair of coordinates per polyhedron vertex".into());
                }
                Ok(())
            }
            Self::Axes { transforms, .. } if transforms.len() > super::transform::MAX_TRANSFORMS => {
                Err("too many texture transformations".into())
            }
            _ => Ok(()),
        }
    }

    pub(super) fn projection<'a>(&'a self, mut num: impl FnMut(&'a Expr) -> Result<f64, String>) -> Result<Option<Mapping>, String> {
        let Self::Axes { projection, enabled, points, align, transforms, .. } = self else { return Ok(None) };
        if let Some(test) = enabled
            && num(test)? == 0.
        {
            return Ok(None);
        }
        let frame = transforms.iter().rev().try_fold(Frame::LEVEL, |map, step| step.after(map, &mut num))?;
        let mut axes = [[0.; 3]; 4];
        for (out, [x, y, z]) in axes.iter_mut().zip(points.iter()) {
            *out = frame.map([num(x)?, num(y)?, num(z)?]);
        }
        Ok(Some(Mapping::Axes { projection: *projection, axes, align: *align }))
    }
}

pub type TriangleUv = [[f64; 2]; 3];

#[derive(Clone, Debug, PartialEq)]
pub enum Mapping {
    Axes { projection: Projection, axes: [P3; 4], align: [bool; 3] },
    Vertices { uv: Arc<Vec<TriangleUv>>, reversed: bool },
}

impl Mapping {
    pub fn place(&mut self, map: impl Fn(P3) -> P3, flip: bool) {
        match self {
            Self::Axes { axes, .. } => *axes = axes.map(map),
            Self::Vertices { reversed, .. } => *reversed ^= flip,
        }
    }
}

impl Piece {
    pub fn has_vertex_mapping(&self) -> bool {
        matches!(self.texture_map.as_deref(), Some(Mapping::Vertices { .. }))
    }

    /// A cut can reorder triangles without changing their count. Projected axes still apply
    /// to the cut piece, but mesh indices from before the cut would sample unrelated corners.
    pub fn invalidate_vertex_mapping(&mut self) {
        if self.has_vertex_mapping() {
            self.texture_map = None;
        }
    }

    pub fn map_texture(&mut self, map: impl Fn(P3) -> P3, flip: bool) {
        if let Some(texture) = self.texture_map.as_mut() {
            texture.place(map, flip);
        }
    }
}

/// Evaluate each pair once. Triangulation supplies the original corner
/// identities, even for coincident points and bridges across holes.
pub(super) struct Samples<'a> {
    indices: Option<&'a [u32]>,
    pairs: Vec<[f64; 2]>,
    triangles: Vec<TriangleUv>,
}

impl<'a> Samples<'a> {
    pub(super) fn read(form: &'a Form, mut num: impl FnMut(&'a Expr) -> Result<f64, String>) -> Result<Option<Self>, String> {
        let Some(map @ Definition::Vertices { uv, corner_indices }) = form.texture_map.as_deref() else { return Ok(None) };
        map.check(form)?;
        let mut pairs = Vec::with_capacity(uv.len());
        for [u, v] in uv.iter() {
            pairs.push([num(u)?, num(v)?]);
        }
        Ok(Some(Self { indices: corner_indices.as_ref().map(|ids| ids.as_slice()), pairs, triangles: Vec::new() }))
    }

    pub(super) fn indexed(&self) -> bool {
        self.indices.is_some()
    }

    pub(super) fn emit(&mut self, start: usize, ids: [u32; 3]) -> Result<(), String> {
        let sample = |id: u32| {
            let i = match self.indices {
                Some(indices) => *indices.get(start + id as usize)?,
                None => id,
            };
            self.pairs.get(i as usize).copied()
        };
        let [Some(a), Some(b), Some(c)] = ids.map(sample) else { return Err("missing face corner texture".into()) };
        self.triangles.push([a, b, c]);
        Ok(())
    }

    pub(super) fn turn_out(&mut self) {
        self.triangles.iter_mut().for_each(|t| t.swap(1, 2));
    }

    pub(super) fn finish(self, reversed: bool) -> Box<Mapping> {
        Box::new(Mapping::Vertices { uv: Arc::new(self.triangles), reversed })
    }
}
