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
    fn cut(&self, solid: &mut Self::Solid, cutter: &Self::Cutter, budget: &mut csg::Meter) -> Result<(), String>;
}

pub struct MeshKernel;

pub struct MeshCutter {
    tris: Vec<[P3; 3]>,
    /// It may take a whole side of what it cuts, and its outline from above with it.
    endless: bool,
    /// It leaves only what is inside it.
    inside: bool,
}

impl FormKernel for MeshKernel {
    type Solid = Piece;
    type Cutter = MeshCutter;

    fn form<'a>(
        &self,
        object: &'a ObjectDefinition,
        form: &'a Form,
        values: &BTreeMap<String, Val>,
        read: &mut HashMap<&'a str, Result<Node, String>>,
    ) -> Result<Option<Piece>, String> {
        object.mesh_form(form, values, read)
    }

    fn copy(&self, seed: &Self::Solid, offset: P3, arrays: &mut super::array::Budget) -> Result<Self::Solid, String> {
        arrays.copy(seed, offset)
    }

    fn endless<'a>(
        &self,
        object: &'a ObjectDefinition,
        form: &'a Form,
        reach: Reach,
        solids: &[&mut Piece],
        values: &BTreeMap<String, Val>,
        read: &mut HashMap<&'a str, Result<Node, String>>,
    ) -> Result<Option<MeshCutter>, String> {
        let Some(around) = round(solids.iter().flat_map(|s| s.tris.iter().flatten())) else { return Ok(None) };
        Ok(object.endless(form, reach, around, values, read)?.map(|tris| MeshCutter { tris, endless: true, inside: form.inside }))
    }

    fn cutter(&self, solid: Piece, inside: bool) -> Self::Cutter {
        MeshCutter { tris: solid.tris, endless: false, inside }
    }

    fn cut(&self, solid: &mut Piece, cutter: &Self::Cutter, budget: &mut csg::Meter) -> Result<(), String> {
        let tris = match (cutter.inside, solid.surface) {
            (false, true) => csg::exposed_faces(solid.tris.clone(), &cutter.tris, budget, true)?,
            (false, false) => csg::subtract(&solid.tris, &cutter.tris, budget)?,
            (true, true) => csg::enclosed_faces(&solid.tris, &cutter.tris, budget)?,
            (true, false) => csg::enclosed(&solid.tris, &cutter.tris, budget)?,
        };
        if tris != solid.tris {
            // The outline seen from above is retained, unless the cut may have taken a side of it.
            (solid.bottom, solid.top) = heights(&tris);
            solid.caps = tris.len();
            solid.round = false;
            solid.tris = tris;
            if cutter.endless || cutter.inside {
                solid.trim_outline();
            }
        }
        Ok(())
    }
}
