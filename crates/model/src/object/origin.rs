//! An object's origin (O1): its insertion point, where the planes that define the origin cross ([`ObjectDefinition::origin`]), and what
//! keeps the instances placed of an object where they stand when it moves: a component in the project, a door or a window in
//! its wall, and a nested instance in its host. The object's forms, planes and lines stay where they are in its axes; only the
//! point it is placed by changes. Every way of putting an object's axes in the model goes through
//! [`crate::hosting::Placement::by_origin`], which places the object by this point.
//!
//! An object records the origin its instances were placed against (`placed_origin`, the datums' crossing when a file has none,
//! as every file of a build before this one placed by the datums alone). Reading a project, and after every command, each
//! object whose origin is not that record has its instances moved by the difference, turned and mirrored with each, and the
//! record made its origin ([`Model::settle_origins`]), so a reload that moves the origin and an old file whose object already
//! had a plane marked both leave everything where it was drawn.

use super::*;
use crate::hosting::HostRef;
use crate::model::Element;
use crate::model::Model;
use crate::view3d::P3;
use crate::view3d::dot;
pub use openarchistudio_parametric::object::origin::*;

impl Model {
    /// Every object's instances placed against an origin that is no longer its own, moved by the difference so they stay where
    /// they stand (O1), and each object's record (`placed_origin`) made its origin. The origin each was placed against is
    /// `before`'s record of the object of that name (what a reload or an edit of an object moved it from), else the object's
    /// own (a project read from a file: the datums' crossing for a file of a build that placed by them). A component standing
    /// on a level or a reference plane moves by the difference turned and mirrored with it; one on a face of a wall, a floor,
    /// a ceiling or a roof, and a door or a window in its wall, keep their place along their host only, the host fixing where
    /// they are across it. The objects they nest are settled the same way, in the objects that nest them.
    pub fn settle_origins(&mut self, before: Option<&Model>) {
        for (name, was, now) in self.origins_moved(before) {
            if let Some(f) = self.objects.get_mut(&name) {
                f.settle_nested_origins(1);
                f.placed_origin = PlacedOrigin(now);
            }
            if was != now {
                self.origin_moved(&name, std::array::from_fn(|k| now[k] - was[k]));
            }
        }
    }

    /// Whether [`Model::settle_origins`] after `before` has anything to do.
    pub fn origins_unsettled(&self, before: &Model) -> bool {
        !self.origins_moved(Some(before)).is_empty()
    }

    /// The objects [`Model::settle_origins`] settles: each one's name, the origin its instances were placed against and its
    /// own.
    fn origins_moved(&self, before: Option<&Model>) -> Vec<(String, P3, P3)> {
        if before.is_some_and(|b| b.objects.same_allocation(&self.objects)) {
            return Vec::new();
        }
        self.objects
            .iter()
            .filter_map(|(name, f)| {
                let was = before.and_then(|b| b.objects.get(name)).map_or(f.placed_origin, |b| b.placed_origin).point();
                let now = f.origin();
                (was != now || f.placed_origin.0 != now || f.nested_origins_unsettled(1)).then(|| (name.clone(), was, now))
            })
            .collect()
    }

    /// Object `name`'s instances in the project moved so they stay where they stand after its origin moved `by` (its axes).
    fn origin_moved(&mut self, name: &str, by: P3) {
        let ids: Vec<crate::ids::Id> = self
            .elements
            .iter()
            .filter(|(_, e)| match e {
                Element::Component(c) => c.object == name,
                Element::Door(o) | Element::Window(o) => o.object.as_deref() == Some(name),
                _ => false,
            })
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.instance_origin_moved(id, by);
        }
    }

    /// Element `id`, a component or a door or a window, moved so it stays where it stands after its object's origin moved
    /// `by` (its axes); anything else as it is.
    pub fn instance_origin_moved(&mut self, id: crate::ids::Id, by: P3) {
        let moved = match self.elements.get(id) {
            Some(Element::Component(c)) => self.component_origin_moved(c, by).map(Element::Component),
            Some(Element::Door(o)) => Some(Element::Door(opening_origin_moved(o, by))),
            Some(Element::Window(o)) => Some(Element::Window(opening_origin_moved(o, by))),
            _ => None,
        };
        if let (Some(e), Some(slot)) = (moved, self.elements.get_mut(id)) {
            *slot = e;
        }
    }

    /// The object element `e` is placed of, a component's or a door's or a window's; none for anything else.
    pub fn placed_object(e: &Element) -> Option<&str> {
        match e {
            Element::Component(c) => Some(c.object.as_str()),
            Element::Door(o) | Element::Window(o) => o.object.as_deref(),
            _ => None,
        }
    }

    /// Component `c` where it stands after its object's origin moved `by`; none for one its adaptive points place.
    fn component_origin_moved(&self, c: &crate::model::Component, by: P3) -> Option<crate::model::Component> {
        if self.placed_by_points(c) {
            return None;
        }
        let placed = self.component_placement(c);
        let local = [by[0], if c.mirrored { -by[1] } else { by[1] }, by[2]];
        let [a, b, z] = placed.axes;
        let w: P3 = std::array::from_fn(|i| local[0] * a[i] + local[1] * b[i] + local[2] * z[i]);
        let mut c = c.clone();
        let Some(mut h) = c.host else {
            c.at = crate::geom::P2(c.at.0 + w[0], c.at.1 + w[1]);
            c.offset += w[2];
            return Some(c);
        };
        match h.host {
            HostRef::Plane(_) => {
                let frame = self.host_frame(&h.host)?;
                h.uv = [h.uv[0] + dot(w, frame.x), h.uv[1] + dot(w, frame.y)];
                h.offset += dot(w, frame.z);
            }
            HostRef::Face { .. } => {
                // Along the face only: across it, the face fixes where it stands.
                let n = self.host_at(&h)?.normal;
                let across = dot(w, n);
                let to: P3 = std::array::from_fn(|i| placed.insertion[i] + w[i] - n[i] * across);
                h.uv = self.host_uv(&h, to)?;
            }
        }
        (c.at, c.offset) = self.hosted_at(&h, c.level)?;
        c.host = Some(h);
        Some(c)
    }
}

/// Door or window `o` where it stands after its object's origin moved `by`: along its wall and up it, flipped as it is; across
/// the wall its middle fixes where it is.
fn opening_origin_moved(o: &crate::model::Opening, by: P3) -> crate::model::Opening {
    let fx = if o.flip_hand { -1.0 } else { 1.0 };
    let mut moved = crate::model::Opening { offset: o.offset + fx * by[0], ..o.clone() };
    moved.move_sill(by[2]);
    moved
}
