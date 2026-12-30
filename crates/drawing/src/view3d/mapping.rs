//! Sparse texture data by ranges of object triangles. Ordinary triangles, including instanced
//! copies without an individual mapping, retain the same representation on both renderers.
use super::{Element, Model, P3, Sampler, Span, Tri, cross, dot, sub, tris::Tris, unit};
use crate::component_geometry::Built;
use crate::object::texture::{Mapping, Projection, TriangleUv};
use crate::render::Rgb;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Maps(BTreeMap<usize, (usize, Surface)>);

enum Surface {
    Projected { mode: Projection, origin: P3, axes: [P3; 3], dual: [P3; 3] },
    Custom { uv: Arc<Vec<TriangleUv>>, reversed: bool },
}

impl Maps {
    pub(super) fn for_scene(
        m: &Model,
        spans: &[Span],
        tris: &Tris,
        skins: &[Option<Sampler>],
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Self> {
        let mut maps = Self::default();
        if !skins.iter().any(Option::is_some) {
            return Some(maps);
        }
        let names: BTreeSet<_> = m
            .objects
            .iter()
            .filter(|(_, object)| object.forms.iter().any(|f| f.texture_map.is_some()) || !object.nested_instances.is_empty())
            .map(|(name, _)| name.as_str())
            .collect();
        if names.is_empty() {
            return Some(maps);
        }
        let mapped = |name: &str| names.contains(name);
        let textured = |i: usize| tris.get(i).is_some_and(|t: Tri| skins.get(t.texture() as usize).is_some_and(Option::is_some));
        for span in spans {
            if cancelled() {
                return None;
            }
            let Some(element) = m.elements.get(span.id) else { continue };
            let (pieces, placement) = match element {
                Element::Component(c) if mapped(&c.object) && span.at.clone().any(textured) => {
                    // Reuse the same cached, cut and mirrored local geometry as the scene builder.
                    let Ok(pieces) = c.body(m, &Built::shape_key(c, m)) else { continue };
                    (pieces, m.component_placement(c))
                }
                Element::Door(o) | Element::Window(o) if o.object.as_deref().is_some_and(mapped) && span.at.clone().any(textured) => {
                    let (Some((pieces, _)), Some(placement)) = (m.opening_local(element), m.opening_placement(o)) else { continue };
                    (Arc::new(pieces), placement)
                }
                _ => continue,
            };
            // Only a whole object's ordered meshes can use its local triangle indices.
            if pieces.iter().map(|p| p.tris.len()).sum::<usize>() != span.at.len() {
                continue;
            }
            let mut start = span.at.start;
            for piece in pieces.iter() {
                let end = start + piece.tris.len();
                if let Some(mapping) = piece.texture_map.as_deref()
                    && (start..end).any(textured)
                    && let Some(surface) = Surface::placed(mapping, end - start, |p| placement.place(p))
                {
                    maps.0.insert(start, (end, surface));
                }
                start = end;
            }
        }
        Some(maps)
    }

    pub(super) fn contains(&self, i: usize) -> bool {
        self.0.range(..=i).next_back().is_some_and(|(_, (end, _))| i < *end)
    }

    pub(super) fn overlaps(&self, first: usize, end: usize) -> bool {
        self.0.range(..end).next_back().is_some_and(|(_, (last, _))| first < *last)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn turn(&mut self, turn: impl Fn(P3) -> P3, spin: impl Fn(P3) -> P3 + Copy) {
        for (_, surface) in self.0.values_mut() {
            if let Surface::Projected { origin, axes, dual, .. } = surface {
                *origin = turn(*origin);
                *axes = axes.map(spin);
                *dual = dual.map(spin);
            }
        }
    }

    fn surface(&self, i: usize) -> Option<(usize, &Surface)> {
        let (&start, (end, surface)) = self.0.range(..=i).next_back()?;
        (i < *end).then_some((i - start, surface))
    }

    /// Only projections affine over this triangle can be evaluated at its corners. The processor
    /// evaluates a cylindrical or spherical projection at the actual surface point instead.
    pub(super) fn card_uv(&self, i: usize, tri: [P3; 3], sampler: &Sampler) -> Result<Option<[[f32; 2]; 3]>, &'static str> {
        let Some((index, surface)) = self.surface(i) else { return Ok(None) };
        let (points, fractions) = match surface {
            Surface::Projected { mode, origin, axes, dual } => {
                if matches!(mode, Projection::Cylinder | Projection::Sphere) || (*mode == Projection::Capped && !face_axes(*axes, tri).1) {
                    return Err("this view uses a curved object texture projection");
                }
                (tri.map(|p| project(*mode, *axes, *dual, sub(p, *origin), tri)), false)
            }
            Surface::Custom { uv, reversed } => {
                let corners = oriented(uv, index, *reversed).ok_or("missing object texture coordinates")?;
                (corners, true)
            }
        };
        sampler.triangle_uv(points, fractions).map(Some).ok_or("object texture coordinates exceed graphics card precision")
    }

    pub(super) fn at(&self, i: usize, t: &Tri, p: P3, sampler: &Sampler, foot: f64) -> Option<(Rgb, u8)> {
        let (index, surface) = self.surface(i)?;
        match surface {
            Surface::Projected { mode, origin, axes, dual } => {
                let [u, v] = project(*mode, *axes, *dual, sub(p, *origin), t.p);
                Some(sampler.sample(u, v, foot))
            }
            Surface::Custom { uv, reversed } => {
                let corners = oriented(uv, index, *reversed)?;
                let [u, v] = interpolate(t.p, corners, p)?;
                Some(sampler.sample_fraction(u, v, foot))
            }
        }
    }
}

fn oriented(uv: &[TriangleUv], index: usize, reversed: bool) -> Option<TriangleUv> {
    let mut corners = *uv.get(index)?;
    if reversed {
        corners.swap(1, 2);
    }
    Some(corners)
}

fn face_axes(axes: [P3; 3], [a, b, c]: [P3; 3]) -> (P3, bool) {
    let normal = cross(sub(b, a), sub(c, a));
    let [nx, ny, nz] = axes.map(|axis| dot(normal, axis));
    ([nx, ny, nz], nz.abs() >= nx.abs().max(ny.abs()))
}

impl Surface {
    fn placed(map: &Mapping, count: usize, place: impl Fn(P3) -> P3) -> Option<Self> {
        match map {
            Mapping::Axes { projection, axes, align } => {
                let [mut origin, x, y, z] = axes.map(place);
                let axes = [x, y, z].map(|p| unit(sub(p, origin)));
                // A skew frame is valid. Project positions on its reciprocal basis, not on its primal axes.
                let determinant = dot(cross(axes[0], axes[1]), axes[2]);
                if !determinant.is_finite() || determinant.abs() < 1e-10 {
                    return None;
                }
                let dual = [0usize, 1, 2].map(|i| cross(axes[(i + 1) % 3], axes[(i + 2) % 3]).map(|v| v / determinant));
                let shifts = align.iter().filter(|&&a| a).count();
                for (i, &enabled) in align.iter().enumerate() {
                    if shifts == 1 && enabled {
                        origin = sub(origin, axes[i].map(|v| v * dot(origin, axes[i])));
                    } else if shifts == 2 && !enabled {
                        let normal = unit(dual[i]);
                        origin = normal.map(|v| v * dot(origin, normal));
                    }
                }
                if shifts == 3 {
                    origin = [0.; 3];
                }
                Some(Self::Projected { mode: *projection, origin, axes, dual })
            }
            Mapping::Vertices { uv, reversed } if uv.len() == count => Some(Self::Custom { uv: Arc::clone(uv), reversed: *reversed }),
            Mapping::Vertices { .. } => None,
        }
    }
}

/// Map the point in object axes. Using the triangle normal to select the side of a box
/// keeps a shared surface continuous across its triangulation.
fn project(mode: Projection, axes: [P3; 3], dual: [P3; 3], offset: P3, tri: [P3; 3]) -> [f64; 2] {
    let [x, y, z] = dual.map(|axis| dot(offset, axis));
    if mode == Projection::Plane {
        return [x, y];
    }
    let ([nx, ny, nz], cap) = face_axes(axes, tri);
    match mode {
        Projection::Plane => [x, y],
        Projection::Box | Projection::PlanarBox if cap => [x, y * nz.signum()],
        Projection::Box | Projection::PlanarBox if nx.abs() > ny.abs() => [y * nx.signum(), z],
        Projection::Box | Projection::PlanarBox => [-x * ny.signum(), z],
        Projection::Capped if cap => [x, y * nz.signum()],
        Projection::Capped | Projection::Cylinder => [x.hypot(y) * y.atan2(x), z],
        Projection::Sphere => {
            let r = x.hypot(y);
            let radius = r.hypot(z);
            [radius * y.atan2(x), radius * z.atan2(r)]
        }
    }
}

/// Barycentric interpolation at the reconstructed 3D point is perspective correct.
pub(super) fn interpolate([a, b, c]: [P3; 3], [u, v, w]: TriangleUv, at: P3) -> Option<[f64; 2]> {
    let (b, c, p) = (sub(b, a), sub(c, a), sub(at, a));
    let normal = cross(b, c);
    let scale = dot(normal, normal);
    if scale <= 0. {
        return None;
    }
    let s = dot(cross(p, c), normal) / scale;
    let t = dot(cross(b, p), normal) / scale;
    Some(std::array::from_fn(|i| u[i] + s * (v[i] - u[i]) + t * (w[i] - u[i])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_uv_projection_follows_the_local_axes_and_the_orientation_of_the_face() {
        let axes = [[0., 1., 0.], [-1., 0., 0.], [0., 0., 1.]];
        let project = |mode, axes, p, face| super::project(mode, axes, axes, p, face);
        let top = [[0.; 3], axes[0], axes[1]];
        let side = [[0.; 3], axes[0], axes[2]];
        let p = [-3., 2., 4.];
        assert_eq!(project(Projection::Box, axes, p, top), [2., 3.]);
        assert_eq!(project(Projection::Box, axes, p, side), [2., 4.]);
        assert_eq!(project(Projection::Plane, axes, p, side), [2., 3.]);
        assert_eq!(project(Projection::Capped, axes, p, top), [2., 3.]);
        let [u, v] = project(Projection::Cylinder, axes, [-2., 0., 4.], side);
        assert!((u - std::f64::consts::PI).abs() < 1e-10);
        assert_eq!(v, 4.);
        let [u, v] = project(Projection::Sphere, axes, [0., 1., 1.], top);
        assert_eq!(u, 0.);
        assert!((v - 2_f64.sqrt() * std::f64::consts::FRAC_PI_4).abs() < 1e-10);
    }

    #[test]
    fn part_uv_alignment_projects_only_selected_axes_on_the_global_origin() {
        let map = Mapping::Axes {
            projection: Projection::Box,
            axes: [[1., 2., 3.], [2., 2., 3.], [1., 3., 3.], [1., 2., 4.]],
            align: [true, false, true],
        };
        let placed = Surface::placed(&map, 1, |[x, y, z]| [x + 10., y + 20., z + 30.]);
        assert!(matches!(placed, Some(Surface::Projected { origin: [0., 22., 0.], .. })));
    }

    #[test]
    fn part_uv_explicit_tile_coordinates_interpolate_in_world_space() {
        let vertices = [[10., 10., 5.], [110., 10., 5.], [10., 10., 25.]];
        let uv = [[0., 0.], [2., 0.], [0., 1.]];
        assert_eq!(interpolate(vertices, uv, [35., 10., 15.]), Some([0.5, 0.5]));
        assert_eq!(interpolate([vertices[0]; 3], uv, vertices[0]), None);
    }

    #[test]
    fn part_uv_seam_samples_both_sides_of_a_mirrored_shared_corner() {
        use crate::graphics::Look;
        use crate::model::Material;
        use crate::texture::{Kind, Texture};
        use crate::view3d::Scene;
        use crate::view3d::gpu::{MAPPED, Mesh};
        use serde_json::json;

        let mut m = Model::new("Tile");
        m.materials.insert("Tile".into(), Material { texture: Some(Texture::new(Kind::Brick)), ..Material::default() });
        let object = serde_json::from_value(json!({
            "types":{"T":{}},
            "forms":[{"material":"Tile","allow_surface":true,
                "transforms":[{"scale":{"axis":[1,0,0],"origin":[0,0,0],"by":-1}}],
                "polyhedron":{"points":[[0,0,0],[100,0,0],[100,100,0],[0,100,0]],"faces":[[[0,1,2]],[[0,2,3]]]},
                "texture_map":{"uv":[[0,0],[0.0625,0.0625]],"corner_indices":[0,1,0,0,1,0]}}]
        }))
        .unwrap();
        m.objects.insert("Sample".into(), object);
        let level = m.guid(m.levels()[0].0);
        let component = serde_json::from_value(json!({"object":"Sample","variant":"T","level":level,"at":[800,400]})).unwrap();
        let at = m.component_placement(&component).place([-100., 100., 0.]);
        let id = m.insert(Element::Component(component));
        let scene = Scene::new(&m);
        let span = scene.spans.iter().find(|s| s.id == id).unwrap();
        assert_eq!(span.at.len(), 2);
        let mesh = Mesh::new(&scene, &Look::of_3d(&m)).unwrap();
        let mut colors = Vec::new();
        // Row 7 is staggered. At u = 1/8 the point lands on another mortar joint.
        for (i, [u, v]) in span.at.clone().zip([[0., 0.], [0.0625, 0.0625]]) {
            let tri = scene.tris.get(i).unwrap();
            let sampler = scene.skins[tri.texture() as usize].as_ref().unwrap();
            let expected = sampler.sample_fraction(u, v, 1.);
            assert_eq!(scene.mappings.at(i, &tri, at, sampler, 1.), Some(expected));
            let j = mesh.tris.iter().position(|t| t.key as usize == i).unwrap();
            let corner = mesh.tris[j].p.iter().position(|&p| p == at).unwrap();
            let encoded = mesh.vertices[j * 3 + corner].tex;
            assert_ne!(encoded & MAPPED, 0);
            let start = (encoded & !MAPPED) as usize;
            let record = &mesh.instance_planes[start..start + 3];
            assert_eq!(record[0], tri.texture());
            assert_eq!([f32::from_bits(record[1]), f32::from_bits(record[2])], [u as f32, -v as f32]);
            colors.push(expected);
        }
        assert_ne!(colors[0], colors[1]);
    }

    #[test]
    fn part_uv_card_preserves_repeats_and_declines_curves_and_unrepresentable_spans() {
        use crate::texture::{Kind, Texture};
        let mut tile = Texture::new(Kind::Brick);
        tile.size = [100., 200.];
        tile.offset = [25., 50.];
        let sampler = Sampler::new(&tile, [100, 110, 120], &BTreeMap::new()).unwrap();
        let axes = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let tri = [[25., 50., 0.], [225., 50., 0.], [25., 150., 0.]];
        let uv = |mode, tri| {
            let map = Surface::Projected { mode, origin: [0.; 3], axes, dual: axes };
            Maps(BTreeMap::from([(0, (1, map))])).card_uv(0, tri, &sampler)
        };
        for mode in [Projection::Plane, Projection::PlanarBox, Projection::Box, Projection::Capped] {
            let [a, b, c] = uv(mode, tri).unwrap().unwrap();
            assert_eq!(b[0] - a[0], 2.);
            assert_eq!(c[1] - a[1], -0.5);
        }
        assert!(uv(Projection::Cylinder, tri).is_err());
        assert!(uv(Projection::Sphere, tri).is_err());
        assert!(uv(Projection::Capped, [[0.; 3], axes[0], axes[2]]).is_err());
        assert!(uv(Projection::Plane, [[0.; 3], [1e15, 0., 0.], axes[1]]).is_err());
    }

    #[test]
    fn part_uv_a_placed_object_samples_its_own_texture_without_changing_ordinary_surfaces() {
        use crate::model::Material;
        use crate::texture::{Kind, Texture};
        use crate::view3d::Scene;
        use serde_json::json;

        let mut m = Model::new("Tile");
        m.materials.insert("Tile".into(), Material { texture: Some(Texture::new(Kind::Brick)), ..Material::default() });
        let object = serde_json::from_value(json!({
            "types":{"T":{}},
            "forms":[
                {"material":"Tile","profile":[[0,0],[100,0],[100,100],[0,100]],"from":0,"to":10,
                    "texture_map":{"projection":"plane","points":[[12,5,0],[12,6,0],[11,5,0],[12,5,1]]}},
                {"material":"Tile","profile":[[200,0],[300,0],[300,100],[200,100]],"from":0,"to":10}
            ]
        }))
        .unwrap();
        m.objects.insert("Sample".into(), object);
        let level = m.guid(m.levels()[0].0);
        let component = serde_json::from_value(json!({"object":"Sample","variant":"T","level":level,"at":[800,400]})).unwrap();
        let origin = m.component_placement(&component).place([12., 5., 0.]);
        let id = m.insert(Element::Component(component));
        let scene = Scene::new(&m);
        let span = scene.spans.iter().find(|s| s.id == id).unwrap();
        let i = span.at.start;
        let tri = scene.tris.get(i).unwrap();
        let sampler = scene.skins[tri.texture() as usize].as_ref().unwrap();
        let point = [origin[0] - 25., origin[1] + 45., origin[2]];
        assert_eq!(scene.mappings.at(i, &tri, point, sampler, 1.), Some(sampler.sample(45., 25., 1.)));
        assert!(!scene.mappings.contains(span.at.end - 1));
    }
}
