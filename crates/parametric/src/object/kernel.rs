//! Object forms and the voids that cut them. A backend receives the original form recipe, including
//! analytic sketch curves, and borrows the object's formula cache. Only the finished solids need to
//! become mesh pieces for existing consumers. Adaptive and project-view booleans have separate builders.

use super::Form;
use super::Node;
use super::ObjectDefinition;
use super::Piece;
use super::Val;
use super::cutting::Reach;
use super::cutting::round;
use super::heights;
use crate::csg;
use crate::view3d::P3;
use std::collections::BTreeMap;
use std::collections::HashMap;

pub trait FormKernel {
    type Solid: Into<Piece>;
    type Cutter;

    /// Build the visible form in object coordinates. Hidden forms return `None`.
    fn form<'a>(
        &self,
        object: &'a ObjectDefinition,
        form: &'a Form,
        values: &BTreeMap<String, Val>,
        read: &mut HashMap<&'a str, Result<Node, String>>,
    ) -> Result<Option<Self::Solid>, String>;

    /// Turn another member about a local axis, including its material coordinates.
    fn turn(&self, seed: &Self::Solid, frame: super::Frame, arrays: &mut super::array::Budget) -> Result<Self::Solid, String>;

    /// Place another member before applying cuts to the array.
    fn copy(&self, seed: &Self::Solid, offset: P3, arrays: &mut super::array::Budget) -> Result<Self::Solid, String>;

    /// Build a void with no end of its own, large enough for `solids`. None where it takes nothing of them.
    fn endless<'a>(
        &self,
        object: &'a ObjectDefinition,
        form: &'a Form,
        reach: Reach,
        solids: &[&mut Self::Solid],
        values: &BTreeMap<String, Val>,
        read: &mut HashMap<&'a str, Result<Node, String>>,
    ) -> Result<Option<Self::Cutter>, String>;

    /// Keep just the geometry that subtraction needs.
    fn cutter(&self, solid: Self::Solid, inside: bool) -> Self::Cutter;

    /// Cut by this void using the CSG budget shared by the object build.
    fn cut(&self, solid: &mut Self::Solid, cutter: &mut Self::Cutter, budget: &mut csg::Meter) -> Result<(), String>;
}

pub struct MeshKernel;

/// During repeated cuts the untrimmed piece encloses every remaining face.
/// It supplies conservative bounds for voids with no fixed end.
pub struct MeshSolid {
    piece: Piece,
    shared_projection: bool,
    pending: Option<csg::Difference>,
    trim: bool,
    cuts: usize,
}

impl From<Piece> for MeshSolid {
    fn from(piece: Piece) -> Self {
        Self { piece, shared_projection: false, pending: None, trim: false, cuts: 0 }
    }
}

impl MeshSolid {
    fn replace(&mut self, tris: Vec<[P3; 3]>, trim: bool) {
        let p = &mut self.piece;
        if tris != p.tris {
            (p.bottom, p.top) = heights(&tris);
            p.caps = tris.len();
            p.round = false;
            p.invalidate_vertex_mapping();
            p.tris = tris;
            if trim {
                p.trim_outline();
            }
        }
    }

    fn finish(&mut self) {
        if let Some(tree) = self.pending.take() {
            self.replace(tree.finish(), self.trim);
            self.trim = false;
        }
    }
}

impl From<MeshSolid> for Piece {
    fn from(mut solid: MeshSolid) -> Self {
        solid.finish();
        solid.piece
    }
}

pub struct MeshCutter {
    blade: csg::Cutter<'static>,
    /// It may take a whole side of what it cuts, and its outline from above with it.
    endless: bool,
    /// It leaves only what is inside it.
    inside: bool,
}

impl FormKernel for MeshKernel {
    type Solid = MeshSolid;
    type Cutter = MeshCutter;

    fn form<'a>(
        &self,
        object: &'a ObjectDefinition,
        form: &'a Form,
        values: &BTreeMap<String, Val>,
        read: &mut HashMap<&'a str, Result<Node, String>>,
    ) -> Result<Option<MeshSolid>, String> {
        let shared_projection = matches!(form.texture_map.as_deref(), Some(super::texture::Definition::Axes { shared: true, .. }));
        Ok(object.mesh_form(form, values, read)?.map(|piece| MeshSolid { shared_projection, ..piece.into() }))
    }

    fn turn(&self, seed: &Self::Solid, frame: super::Frame, arrays: &mut super::array::Budget) -> Result<Self::Solid, String> {
        let mut piece = arrays.turn(&seed.piece, frame)?;
        if !seed.shared_projection {
            piece.map_texture(|p| frame.map(p), false);
        }
        Ok(MeshSolid { shared_projection: seed.shared_projection, ..piece.into() })
    }

    fn copy(&self, seed: &Self::Solid, offset: P3, arrays: &mut super::array::Budget) -> Result<Self::Solid, String> {
        let mut piece = arrays.copy(&seed.piece, offset)?;
        if !seed.shared_projection {
            piece.map_texture(|p| std::array::from_fn(|i| p[i] + offset[i]), false);
        }
        Ok(MeshSolid { shared_projection: seed.shared_projection, ..piece.into() })
    }

    fn endless<'a>(
        &self,
        object: &'a ObjectDefinition,
        form: &'a Form,
        reach: Reach,
        solids: &[&mut MeshSolid],
        values: &BTreeMap<String, Val>,
        read: &mut HashMap<&'a str, Result<Node, String>>,
    ) -> Result<Option<MeshCutter>, String> {
        let Some(around) = round(solids.iter().flat_map(|s| s.piece.tris.iter().flatten())) else { return Ok(None) };
        Ok(object.endless(form, reach, around, values, read)?.map(|tris| MeshCutter {
            blade: csg::Cutter::new(tris),
            endless: true,
            inside: form.inside,
        }))
    }

    fn cutter(&self, mut solid: MeshSolid, inside: bool) -> Self::Cutter {
        // Several planes may have trimmed this blade in one pending BSP.
        solid.finish();
        MeshCutter { blade: csg::Cutter::new(solid.piece.tris), endless: false, inside }
    }

    fn cut(&self, solid: &mut MeshSolid, cutter: &mut MeshCutter, budget: &mut csg::Meter) -> Result<(), String> {
        let blade = &mut cutter.blade;
        // Intersections need the actual boundary, including every preceding subtraction.
        if cutter.inside {
            solid.finish();
        } else if !blade.overlaps(&solid.piece.tris)? {
            return Ok(());
        }
        let p = &solid.piece;
        let tris = match (cutter.inside, p.surface) {
            (true, true) => csg::enclosed_faces(&p.tris, blade.triangles(), budget)?,
            (true, false) => csg::enclosed(&p.tris, blade.triangles(), budget)?,
            (false, true) => blade.exposed(p.tris.clone(), budget, true)?,
            (false, false) => {
                solid.cuts += 1;
                // Keep isolated cuts identical to a normal mesh subtraction. Once
                // cuts repeat, rebuilding from triangles can multiply distant faces.
                if solid.cuts > 2 || budget.batch() {
                    let tree = match &mut solid.pending {
                        Some(tree) => tree,
                        slot => slot.insert(csg::Difference::new(&p.tris, budget)?),
                    };
                    solid.trim |= cutter.endless;
                    return tree.take(blade, budget);
                }
                blade.cut(&p.tris, budget)?
            }
        };
        solid.replace(tris, cutter.endless || cutter.inside);
        Ok(())
    }
}
