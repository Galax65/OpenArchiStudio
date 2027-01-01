//! Roofs with a separate bearing line for each eave. The drawn contour
//! is the outer edge. Pitches turn about the bearing lines at the base
//! level, so the underside and finish can have different ridge stations.

use crate::geom;
use crate::geom::P2;
use crate::ids::Id;
use crate::model::Element;
use crate::model::Model;
use crate::model::Roof;
use crate::model::Slope;
use crate::model::TOL;
use crate::walls;
use crate::walls::Plane;
use crate::walls::Prism;

type Patch = (Vec<P2>, Plane, Plane);

impl Roof {
    /// Half-planes of the reference polygon. A positive offset is
    /// measured towards the interior, in plan, from the finished edge.
    fn bearings(&self) -> impl Iterator<Item = (P2, P2)> + '_ {
        let sign = geom::area(&self.boundary).signum();
        geom::ring_edges(&self.boundary).zip(&self.pivot_offsets).map(move |((a, b), d)| {
            let inward = (b - a).unit().perp() * sign;
            (a + inward * *d, inward)
        })
    }

    pub(crate) fn bearing_clip(&self, mut ring: Vec<P2>) -> Vec<P2> {
        for (axis, inward) in self.bearings() {
            ring = geom::clip(&ring, |q| (q - axis).dot(inward));
            if ring.len() < 3 {
                return Vec::new();
            }
        }
        ring
    }

    pub(crate) fn validate_bearings(&self) -> Result<(), String> {
        if self.pivot_offsets.is_empty() {
            return Ok(());
        }
        if self.extrusion.is_some() || !self.courtyards.is_empty() || self.overhang != 0. {
            return Err("individual eave offsets need a footprint without courtyards or a shared overhang".into());
        }
        if self.pivot_offsets.len() != self.boundary.len() || self.pivot_offsets.iter().any(|d| !d.is_finite() || *d < 0.) {
            return Err("give a non-negative pivot offset for every footprint edge".into());
        }
        for ((a, _), (_, n)) in geom::ring_edges(&self.boundary).zip(self.bearings()) {
            if self.boundary.iter().any(|&p| (p - a).dot(n) < -TOL) {
                return Err("individual eave offsets need a convex footprint".into());
            }
        }
        if geom::area(&self.bearing_clip(self.boundary.clone())).abs() <= 1. {
            return Err("the eave offsets leave no bearing polygon".into());
        }
        Ok(())
    }
}

impl Model {
    /// The lower envelope of the planes. Apply the normal layer thickness
    /// before intersecting the upper faces, so pitches of different angles
    /// still meet at one ridge without an exposed vertical step.
    pub(crate) fn bearing_faces(&self, r: &Roof, top: bool) -> Result<Vec<(Option<usize>, Slope)>, String> {
        r.validate_bearings()?;
        let up = self.roof_uprights(r)?;
        let base = self.elevation(r.level) + r.offset;
        let mut planes = Vec::new();
        for (edge, ((axis, normal), pitch)) in r.bearings().zip(r.edge_slopes()).enumerate() {
            if up[edge] {
                continue;
            }
            let g = normal * pitch.to_radians().tan();
            let mut plane = Plane { z: base - g.dot(axis), g };
            if top {
                plane.z += self.roof_rise(r, &plane);
            }
            if !planes.iter().any(|(_, p): &(usize, Plane)| p.g.dist(g) < 1e-10 && (p.z - plane.z).abs() < 1e-6) {
                planes.push((edge, plane));
            }
        }
        if planes.is_empty() {
            return Err("a pitched roof needs at least one sloping edge".into());
        }
        let mut outline = r.boundary.clone();
        if geom::area(&outline) < 0. {
            outline.reverse();
        }
        let mut faces = Vec::new();
        for &(i, plane) in &planes {
            let mut ring = outline.clone();
            for &(j, other) in &planes {
                if i != j {
                    ring = geom::clip(&ring, |q| other.at(q) - plane.at(q));
                }
            }
            if ring.len() >= 3 && geom::area(&ring) > 1. {
                faces.push((Some(i), (vec![ring], plane)));
            }
        }
        Ok(faces)
    }

    pub(crate) fn bearing_prisms(&self, r: &Roof) -> Vec<Patch> {
        let mut out = Vec::new();
        let upper = self.bearing_faces(r, true).unwrap_or_default();
        for (ring, bottom) in self.roof_pieces(r).unwrap_or_default() {
            for (_, (face, top)) in &upper {
                if let Some(part) = walls::split(ring.clone(), &face[0]).0 {
                    out.push((part, bottom, *top));
                }
            }
        }
        out
    }

    /// Keep the continuous support planes for attached walls. Material
    /// in the wall heads is removed only from the finished roof body.
    pub fn roof_body(&self, id: Id, r: &Roof) -> Vec<Patch> {
        let parts = self.roof_prisms(r);
        if r.pivot_offsets.is_empty() || r.slope == 0. {
            return parts;
        }
        let guid = self.guid(id);
        let mut pieces: Vec<_> =
            parts.into_iter().map(|(ring, bottom, top)| Prism { ring, bottom, top, curve: None, section_skin: None }).collect();
        for wall in self.lookup().referrers(&guid) {
            let Some(Element::Wall(w)) = self.elements.get(wall) else { continue };
            if w.attach_top != Some(guid) || !w.trim_top || !w.join || !self.layers_join(0, id, wall) || walls::roof_outranks(self, w, r) {
                continue;
            }
            for part in walls::body_prisms(self, wall, None, true, true, walls::Purpose::Model) {
                pieces = walls::subtract_prism(pieces, &part.ring, part.bottom, part.top);
            }
        }
        pieces.into_iter().map(|piece| (piece.ring, piece.bottom, piece.top)).collect()
    }
}
