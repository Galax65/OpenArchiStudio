//! A solid operation changes the Body of an occurrence. Keep its placement,
//! class, identifier, relationships and property sets in the normal writer.
use super::*;
use crate::view3d::{add, cross, dot, mul, sub, unit};
use std::fmt;

/// An opening is already in a tessellated result. Its Reference keeps
/// the relationship without asking the reader to subtract it a second time.
pub(super) fn opening_role(m: &Model, host: Id) -> &'static str {
    if m.solid_target(host) { "Reference" } else { "Body" }
}

/// A fully consumed product still has an identity, but no body.
#[derive(Clone, Copy, Default)]
pub(super) struct Shape(pub Option<u64>);

impl fmt::Display for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(id) => write!(f, "#{id}"),
            None => f.write_str("$"),
        }
    }
}

/// Coordinates below a storey are relative to its placement. Site and map
/// offsets are already in the file's higher placements and must not be baked in.
#[derive(Clone, Copy)]
pub(super) struct Frame {
    origin: P3,
    axes: [P3; 3],
}

impl Frame {
    pub(super) fn storey(z: f64) -> Self {
        Self { origin: [0., 0., z], axes: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]] }
    }

    fn vector(self, [x, y, z]: P3) -> P3 {
        add(add(mul(self.axes[0], x), mul(self.axes[1], y)), mul(self.axes[2], z))
    }

    fn local(self, point: P3) -> P3 {
        self.axes.map(|axis| dot(sub(point, self.origin), axis))
    }
}

impl Step {
    pub(super) fn frame(&mut self, at: u64, parent: u64, offset: P3, x: P3, z: P3) {
        let Some(&basis) = self.frames.get(&parent) else { return };
        let z = unit(basis.vector(z));
        let y = unit(cross(z, basis.vector(x)));
        let frame = Frame { origin: add(basis.origin, basis.vector(offset)), axes: [cross(y, z), y, z] };
        self.frames.insert(at, frame);
    }

    pub(super) fn shape_or(&mut self, m: &Model, id: Id, at: u64, extra: &[u64], original: impl FnOnce(&mut Step) -> u64) -> Shape {
        self.finished(m, id, at, extra, None).unwrap_or_else(|| Shape(Some(original(self))))
    }

    pub(super) fn finished(&mut self, m: &Model, id: Id, at: u64, extra: &[u64], materials: Option<&mut Vec<u64>>) -> Option<Shape> {
        if !m.solid_target(id)
            && !m.elements.get(id).is_some_and(|e| {
                m.column_type(e).is_some_and(|t| !t.steps.is_empty()) && walls::column_after_contacts(m, id, e, None).is_some()
            })
        {
            return None;
        }
        let frame = *self.frames.get(&at)?;
        let mut tris = Vec::new();
        let mut colours = Vec::new();
        let mut slots = BTreeSet::new();
        let mut faces = Vec::new();
        // The scene groups consecutive triangles by finish. Those groups
        // are not individual solids: a reveal by itself is an open patch.
        for solid in crate::view3d::solids_in(m, &[(id, m.elements.get(id)?)], None) {
            solid.tris(&mut faces);
            for t in faces.drain(..) {
                if materials.is_some() && t.texture() != 0 {
                    slots.insert(t.texture() as usize - 1);
                }
                colours.push([t.color.0, t.color.1, t.color.2]);
                tris.push(t.p.map(|p| frame.local(p)));
            }
        }
        if let Some(materials) = materials {
            for (i, name) in m.materials.keys().enumerate() {
                if slots.contains(&i) {
                    materials.push(self.material(m, name));
                }
            }
        }
        let mut reps = Vec::new();
        if !tris.is_empty() {
            let set = self.coloured_mesh(&tris, MeshKind::Solid, &colours);
            reps.push(self.add(format!("IFCSHAPEREPRESENTATION(#{},'Body',{},(#{set}))", self.body, self.meshed())));
        }
        reps.extend_from_slice(extra);
        Some(Shape((!reps.is_empty()).then(|| self.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,({}))", refs(&reps))))))
    }

    /// IFC4 indexes a palette by triangle, in the order of the surviving faces.
    pub(super) fn face_colours(&mut self, set: u64, colours: &[[u8; 3]]) {
        if colours.is_empty() {
            return;
        }
        let mut seen = BTreeMap::new();
        let mut palette = Vec::new();
        let mut indices = Vec::with_capacity(colours.len());
        for &rgb in colours {
            let i = seen.entry(rgb).or_insert_with(|| {
                let [r, g, b] = rgb.map(|v| real(f64::from(v) / 255.));
                palette.push(format!("({r},{g},{b})"));
                palette.len()
            });
            indices.push(i.to_string());
        }
        let list = self.add(format!("IFCCOLOURRGBLIST(({}))", palette.join(",")));
        self.add(format!("IFCINDEXEDCOLOURMAP(#{set},$,#{list},({}))", indices.join(",")));
    }

    /// IFC2x3 has individual IfcFace entities instead.
    pub(super) fn face_styles(&mut self, faces: &[u64], colours: &[[u8; 3]]) {
        let mut styles = BTreeMap::new();
        for (&face, &rgb) in faces.iter().zip(colours) {
            let style = styles.entry(rgb).or_insert_with(|| self.surface_style("$", rgb, "0."));
            self.add(format!("IFCSTYLEDITEM(#{face},(#{style}),$)"));
        }
    }
}
