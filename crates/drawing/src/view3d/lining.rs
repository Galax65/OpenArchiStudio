//! A wall with a filled opening can form the lining of a larger, empty
//! opening in another wall. Only the coincident finish of the lining goes
//! behind the surround. Cutting either solid would lose the reveal when
//! isolated and change the material quantities.

use super::*;
use crate::model::Wall;
use crate::walls::Hole;

// Like REVEAL_FACE, this labels an already numbered, planar wall surface.
pub(super) const FACE: u32 = u32::MAX - 1;
const FLUSH: f64 = 0.001; // mm, much smaller than the modelling tolerance

fn boundary(m: &Model, id: Id, index: &walls::Index) -> Vec<P2> {
    let mut ring = walls::outline_filtered(m, id, Some(index), &|_| false);
    if geom::area(&ring) < 0. {
        ring.reverse();
    }
    ring
}

fn openings(m: &Model, id: Id, wall: &Wall) -> Vec<(Id, Hole)> {
    let host = m.guid(id);
    m.lookup()
        .referrers(&host)
        .filter_map(|insert| {
            let e @ (Element::Window(o) | Element::Door(o)) = m.elements.get(insert)? else { return None };
            if o.host != host {
                return None;
            }
            Some((insert, walls::hole(m, wall, e, o)?))
        })
        .collect()
}

/// A cut must actually reach the shared plane. A recess from the far
/// side, a disabled void or an object whose evaluation failed cannot win.
fn empty_cut(m: &Model, id: Id, a: P2, normal: P2) -> bool {
    let Some(e) = m.elements.get(id) else { return false };
    if m.solid_target(id) || !m.opening_local(e).is_some_and(|(body, _)| body.is_empty()) {
        return false;
    }
    m.opening_voids(e).iter().any(|cut| {
        let mut depth = cut.iter().flatten().map(|[x, y, _]| (P2(*x, *y) - a).dot(normal));
        depth.clone().any(|d| d < -FLUSH) && depth.any(|d| d >= -FLUSH)
    })
}

/// Only one and the same footprint edge must cover both ends. In a
/// counterclockwise ring that also tests that both walls face the same way.
fn contains(ring: &[P2], a: P2, b: P2) -> bool {
    geom::ring_edges(ring).any(|(c, d)| {
        let way = (d - c).unit();
        (a - c).dot(way) > TOL
            && (b - a).dot(way) > TOL
            && (d - b).dot(way) > TOL
            && (a - c).dot(way.perp()).abs() <= FLUSH
            && (b - c).dot(way.perp()).abs() <= FLUSH
    })
}

pub(super) fn mark(m: &Model, id: Id, w: &Wall, inside: &[(Id, Hole)], tris: &mut [Tri], faces: &[&str]) {
    if inside.is_empty() || w.arc != 0. || w.slant != 0. || w.panel_of.is_some() {
        return;
    }
    let axis = w.axis();
    let index = m.wall_index();
    let ring = boundary(m, id, &index);
    let (lo, hi) = (m.own_base(w), m.own_top(w));
    for other in m.lookup().walls_near_at(&[(geom::ring_box(&ring, 0.), lo, hi)], m.thickness(w)) {
        let Some(outer) = m.wall(other) else { continue };
        if other == id
            || outer.arc != 0.
            || outer.slant != 0.
            || outer.panel_of.is_some()
            || m.own_base(outer) > lo + FLUSH
            || m.own_top(outer) < hi - FLUSH
        {
            continue;
        }
        let out_axis = outer.axis();
        if axis.tangent(0.).dot(out_axis.tangent(0.)).abs() < 1. - 1e-8 {
            continue;
        }
        let [p, q] = [outer.start, outer.end].map(|point| axis.project(point).0);
        if p.min(q) > FLUSH || p.max(q) < axis.length() - FLUSH {
            continue;
        }
        let surround = boundary(m, other, &index);
        let outside = std::cell::OnceCell::new();
        for (a, b) in geom::ring_edges(&ring) {
            let along = (b - a).unit();
            if along.dot(axis.tangent(0.)).abs() < 1. - 1e-8 || !contains(&surround, a, b) {
                continue;
            }
            let normal = along.perp() * -1.;
            let backed = inside.iter().any(|&(insert, h)| {
                let [x, y] = [h.s0, h.s1].map(|s| axis.at(s, 0.));
                let [s, t] = [x, y].map(|p| out_axis.project(p).0);
                let [u, v] = [x, y].map(|p| (p - a).dot(along));
                u.min(v) >= -FLUSH
                    && u.max(v) <= a.dist(b) + FLUSH
                    && outside.get_or_init(|| openings(m, other, outer)).iter().any(|&(cut, hole)| {
                        hole.s0 < s.min(t) - FLUSH
                            && hole.s1 > s.max(t) + FLUSH
                            && hole.bottom <= h.bottom + FLUSH
                            && hole.top >= h.top - FLUSH
                            && empty_cut(m, cut, a, normal)
                    })
                    && m.elements.get(insert).is_some_and(|e| m.opening_local(e).is_some_and(|(body, _)| !body.is_empty()))
            });
            if backed {
                for (t, face) in tris.iter_mut().zip(faces) {
                    if t.owner == id
                        && matches!(*face, "exterior" | "interior")
                        && t.p.iter().all(|[x, y, _]| geom::dist_to_segment(P2(*x, *y), a, b) <= FLUSH)
                    {
                        t.face = Some(FACE);
                    }
                }
            }
        }
    }
}

/// Keep the original depth for clipping. Break the tie only in the
/// displayed depth buffer, including where both values round to one f32.
pub(super) fn display_depth(z: f64, lining: bool) -> f32 {
    if lining { ((z - FLUSH) as f32).next_down() } else { z as f32 }
}

impl Scene {
    /// Rank hits as in the picture, keeping the true depth for work planes.
    pub(super) fn hit_depth(&self, i: usize, z: f64) -> f64 {
        if self.tris.get(i).is_some_and(|t| t.face == Some(FACE)) { z - FLUSH } else { z }
    }
}

#[cfg(test)]
#[test]
fn flush_wall_openings_keep_the_surround_and_expose_the_reveal() {
    use serde_json::{from_value, json};

    let make =
        |gap: f64| {
            let mut m = Model::new("Courtyard");
            let level = m.guid(m.levels()[0].0);
            let mut wall = |start, end| {
                m.insert(Element::Wall(
                    from_value(json!({
                        "type":"Generic - 200mm", "level":level, "start":start, "end":end, "height":3200, "join":false
                    }))
                    .unwrap(),
                ))
            };
            // The lining comes first in the scene and runs in the opposite direction.
            let lining = wall([1900., -gap], [-1900., -gap]);
            let surround = wall([-3800., 0.], [3800., 0.]);
            let mut opening =
                |name: &str, host, width: f64, height: f64, sill: f64, offset: f64, filled| {
                    let profile = [[-width / 2., 0.], [width / 2., 0.], [width / 2., height], [-width / 2., height]];
                    let mut forms = vec![json!({"plane":"xz","profile":profile,"void":true,"cuts":"host","from":-180,"to":180})];
                    if filled {
                        forms.push(json!({"plane":"xz","profile":profile,"from":-20,"to":20}));
                    }
                    m.objects.insert(name.into(), from_value(json!({
                "category":"window","types":{"Base":{}},
                "parameters":[{"name":"Width","value":width},{"name":"Height","value":height},{"name":"Sill Height","value":sill}],
                "forms":forms
            })).unwrap());
                    m.insert(Element::Window(
                        from_value(json!({
                            "object":name, "variant":"Base", "host":m.guid(host), "offset":offset, "sill":sill
                        }))
                        .unwrap(),
                    ))
                };
            let panel = opening("Panel", lining, 1600., 1400., 800., 1900., true);
            opening("Passage", surround, 2300., 2000., 600., 3800., false);
            (Scene::new(&m), lining, surround, panel)
        };
    let (scene, inner, outer, panel) = make(0.00005);
    for lens in [None, Some(40.)] {
        let cam = Camera { width: 350, height: 320, azimuth: -90., elevation: 0., target: [0., 0., 1600.], scale: 0.08, lens };
        for (look, wall) in [(Look::default(), outer), (Look::default().without(&BTreeSet::from([outer])), inner)] {
            let image = scene.render_in(&cam, &[], &look);
            let mesh = gpu::Mesh::new(&scene, &look).unwrap();
            assert!(mesh.vertices.iter().any(|v| v.color & (1 << 27) != 0));
            for (height, expected) in [(300., wall), (700., inner), (1500., panel), (2850., wall)] {
                let (x, y, _) = cam.project([0., -100., height]);
                assert_eq!(image.pick(x, y), Some(expected));
                assert_eq!(scene.hit(&cam, (x, y), &look).map(|(_, i)| scene.tris.get(i).unwrap().owner), Some(expected));
                assert_eq!(mesh.pick(&cam, &[], x, y).map(|p| p.id), Some(expected));
            }
        }
    }
    // A real step, even one below the modelling tolerance, stays visible.
    let (stepped, _, _, _) = make(0.2);
    assert!(!stepped.tris.iter().any(|t| t.face == Some(FACE)));
}
