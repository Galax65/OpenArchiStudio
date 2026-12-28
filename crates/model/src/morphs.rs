//! Morphs: bodies of any shape, made of flat faces ([`Polyhedron`]) and edited face by face, edge by edge and corner by corner.
//! A morph that closes is a solid of its building material; one that doesn't is a skin, with an area and no volume.

use crate::component_geometry::Built;
use crate::component_geometry::Key;
use crate::cut_bodies::Printer;
use crate::geom;
use crate::geom::P2;
use crate::hosting::Placement;
use crate::model::Areas;
use crate::model::Guid;
use crate::model::Id;
use crate::model::MAX_COORD;
use crate::model::Model;
use crate::model::Quantities;
use crate::object::Piece;
use crate::object::visibility::Shadow;
pub use crate::polyhedron::EdgeKind;
pub use crate::polyhedron::Polyhedron;
use crate::polyhedron::Surface;
use crate::shared::Shared;
use crate::shells::placed::silhouette;
use crate::shells::turned;
use crate::view3d::P3;
use crate::view3d::cross;
use crate::view3d::dot;
use crate::view3d::shell_measures;
use crate::view3d::sub;
use crate::view3d::unit;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Arc;

pub mod plan;

/// A morph, Archicad's: see the module.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Morph {
    pub level: Guid,
    /// How far its origin is over its level, mm.
    #[serde(default)]
    pub offset: f64,
    /// Its origin in plan, and how far its own axes are turned about the vertical, degrees.
    pub at: P2,
    #[serde(default, skip_serializing_if = "zero")]
    pub angle: f64,
    /// Its shape, in its own axes.
    pub body: Shared<Polyhedron>,
    /// The building material it is made of: what a cut through it shows, and its look where nothing overrides it.
    pub material: String,
    /// The surface all its faces take in place of its material's; a face with a finish of its own keeps that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    #[serde(default, skip_serializing_if = "plain_shadow")]
    pub shadow: Shadow,
    /// The elements whose bodies are cut out of it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub solid_cuts: Vec<Guid>,
    /// Its values of the project's parameters, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
}

fn zero(v: &f64) -> bool {
    *v == 0.
}

fn plain_shadow(s: &Shadow) -> bool {
    *s == Shadow::default()
}

/// What a level plane cuts of a morph: the regions of its solids, and the lines of its skins.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cut {
    pub rings: Vec<Vec<P2>>,
    pub lines: Vec<(P2, P2)>,
}

impl Morph {
    /// Whether its fields say one that can be built.
    pub fn check(&self, who: &str) -> Result<(), String> {
        if [self.at.0, self.at.1, self.offset].iter().any(|v| !v.is_finite() || v.abs() > MAX_COORD) {
            return Err(format!("{who}: its origin isn't within {MAX_COORD} mm"));
        }
        if !self.angle.is_finite() || self.angle.abs() > 360. {
            return Err(format!("{who}: its angle is {}°; it is within a whole turn either way", self.angle));
        }
        self.body.check().map_err(|why| format!("{who}: {why}"))
    }

    /// What a face shows: its own finish, else the morph's surface, else its building material's.
    pub fn finish<'a>(&'a self, m: &'a Model, own: Option<&'a str>) -> &'a str {
        let of_material = || {
            let building = m.materials.get(&self.material).and_then(|v| v.building.as_ref());
            building.map(|b| b.finish.as_str()).filter(|f| !f.is_empty()).unwrap_or(&self.material)
        };
        own.or(self.surface.as_deref()).filter(|f| !f.is_empty()).unwrap_or_else(of_material)
    }

    /// Its bodies where they stand, its cuts made, in the finish it has where no face has its own: what a section cuts of it.
    pub fn bodies(&self, m: &Model) -> Vec<Piece> {
        let placed = self.placement(m);
        self.body_in(m).iter().filter(|p| !p.tris.is_empty()).map(|p| placed.piece(p)).collect()
    }

    /// What it shows where it stands: its bodies, or, where its faces differ in finish or some of them curve, its skin in
    /// parts, each of one finish: its flat faces, and each curved surface by itself.
    pub fn solids(&self, m: &Model) -> Vec<Piece> {
        let parts = self.skins(m);
        if parts.len() < 2 && parts.keys().all(|(_, surface)| matches!(surface, Surface::Flat(_))) {
            let finish = parts.into_keys().next().map(|(f, _)| f);
            let named = |p: Piece| Piece { material: finish.clone().unwrap_or(p.material), ..p };
            return self.bodies(m).into_iter().map(named).collect();
        }
        let placed = self.placement(m);
        let Some(like) = self.body_in(m).first().cloned() else { return Vec::new() };
        let part = |((material, surface), tris): ((String, Surface), Vec<[P3; 3]>)| {
            let round = matches!(surface, Surface::Curved(_));
            let caps = if round { 0 } else { tris.len() };
            placed.piece(&Piece { material, tris, caps, round, surface: true, ..like.clone() })
        };
        parts.into_iter().map(part).collect()
    }

    /// What it is in its own axes, its cuts made: its bodies, or, where its faces differ in finish, its skin parted by finish.
    pub fn local_pieces(&self, m: &Model) -> Vec<Piece> {
        let mut by: BTreeMap<String, Vec<[P3; 3]>> = BTreeMap::new();
        for ((finish, _), tris) in self.skins(m) {
            by.entry(finish).or_default().extend(tris);
        }
        let body = self.body_in(m);
        if by.len() < 2 {
            let finish = by.into_keys().next();
            return body.iter().map(|p| Piece { material: finish.clone().unwrap_or(p.material.clone()), ..p.clone() }).collect();
        }
        let Some(like) = body.first() else { return Vec::new() };
        by.into_iter().map(|(material, tris)| Piece { material, caps: tris.len(), tris, surface: true, ..like.clone() }).collect()
    }

    /// Its triangles in its own axes, its cuts made, by what they show and the surface they are of.
    fn skins(&self, m: &Model) -> BTreeMap<(String, Surface), Vec<[P3; 3]>> {
        /// Past this many triangles against faces, what a cut left isn't told by the face it was of.
        const WORK: usize = 20_000_000;
        let surfaces = self.body.surfaces();
        let finishes: Vec<&str> = self.body.faces.iter().map(|f| self.finish(m, f.finish.as_deref())).collect();
        let mut by: BTreeMap<(String, Surface), Vec<[P3; 3]>> = BTreeMap::new();
        let mut put = |t: [P3; 3], face: Option<usize>| {
            let shown = face.and_then(|i| Some((finishes.get(i)?.to_string(), *surfaces.get(i)?)));
            by.entry(shown.unwrap_or_else(|| (self.finish(m, None).to_string(), Surface::Flat(0)))).or_default().push(t);
        };
        if self.solid_cuts.is_empty() {
            self.body.triangles().into_iter().for_each(|(t, face)| put(t, Some(face)));
            return by;
        }
        // A cut keeps no faces: each triangle is of the face in whose plane it lies, or a cut's own.
        let planes: Vec<(P3, f64)> = (0..self.body.faces.len())
            .map(|i| {
                let n = self.body.normal(i);
                (n, self.body.faces.get(i).and_then(|f| f.ring.first()).map_or(0., |p| dot(n, self.body.point(*p))))
            })
            .collect();
        let body = self.body_in(m);
        let tell = body.iter().map(|p| p.tris.len()).sum::<usize>().saturating_mul(planes.len()) <= WORK;
        for t in body.iter().flat_map(|p| &p.tris) {
            let n = unit(cross(sub(t[1], t[0]), sub(t[2], t[0])));
            let middle: P3 = std::array::from_fn(|k| (t[0][k] + t[1][k] + t[2][k]) / 3.);
            put(*t, planes.iter().position(|(way, w)| tell && dot(*way, n) > 0.9999 && (dot(*way, middle) - w).abs() < 0.1));
        }
        by
    }

    /// Its body in its own axes, its cuts made; uncut where that fails.
    pub fn body_in(&self, m: &Model) -> Arc<Vec<Piece>> {
        Built::body(self, m, &self.shape_key(m)).unwrap_or_else(|_| Arc::new(self.uncut(m)))
    }

    /// Its body before anything is cut from it, where it is kept.
    fn whole(&self, m: &Model) -> Arc<Vec<Piece>> {
        let key = self.uncut_key(m);
        m.derived.shape(m, &key, || Ok(Arc::new(self.uncut(m)))).unwrap_or_default()
    }

    /// The area of all its faces, mm².
    pub fn surface_area(&self, m: &Model) -> f64 {
        self.body_in(m).iter().map(|p| shell_measures(&p.tris, None).0).sum()
    }

    /// What it holds, mm³; nothing for a skin.
    pub fn volume(&self, m: &Model) -> f64 {
        self.body_in(m).iter().filter(|p| p.fills()).map(|p| shell_measures(&p.tris, None).1).sum()
    }

    pub(crate) fn quantities(&self, m: &Model) -> Option<Quantities> {
        let covers = |p: &Piece| geom::area(&p.outline).abs() - p.holes.iter().map(|h| geom::area(h).abs()).sum::<f64>();
        let plan = self.whole(m).iter().map(covers).sum();
        Some(Quantities { areas: Areas { net: self.surface_area(m), openings: 0. }, plan: Some(plan), volume: self.volume(m) })
    }

    /// Its outline from above and the holes in it, where it stands.
    pub fn outlines(&self, m: &Model) -> Vec<Vec<P2>> {
        let placed = self.placement(m);
        self.whole(m)
            .iter()
            .map(|p| placed.piece(p))
            .flat_map(|p| std::iter::once(p.outline).chain(p.holes))
            .filter(|r| r.len() > 1)
            .collect()
    }

    /// Its lowest and its highest, mm.
    pub fn span(&self, m: &Model) -> Option<(f64, f64)> {
        let base = m.elevation(self.level) + self.offset;
        let [lo, hi] = self.body.bounds()?;
        Some((base + lo[2], base + hi[2]))
    }

    /// Where a tag points at it: the middle of its outline from above.
    pub fn middle(&self, m: &Model) -> Option<P2> {
        let outlines = self.outlines(m);
        let outline = outlines.iter().max_by(|a, b| geom::area(a).abs().total_cmp(&geom::area(b).abs()))?;
        if outline.len() >= 3 && geom::area(outline).abs() > 1. {
            return Some(geom::centroid(outline));
        }
        Some(outline.iter().fold(P2(0., 0.), |s, p| s + *p) * (1. / outline.len() as f64))
    }

    /// The lines a plan draws of it between heights `low` and `high` of the model: its hard edges seen from above.
    pub fn seen(&self, m: &Model, low: f64, high: f64) -> Vec<(P2, P2)> {
        let placed = self.placement(m);
        let base = placed.origin[2];
        let out = |p: P2| {
            let [x, y, _] = placed.place([p.0, p.1, 0.]);
            P2(x, y)
        };
        let uncut = self.solid_cuts.is_empty();
        let own;
        let body: &Polyhedron = if uncut {
            &self.body
        } else {
            own = self.cut_body(m);
            &own
        };
        body.seen(low - base, high - base).into_iter().map(|(a, b)| (out(a), out(b))).collect()
    }

    /// Its body as one, its cuts made; as it is where they can't be.
    pub fn cut_body(&self, m: &Model) -> Polyhedron {
        if self.solid_cuts.is_empty() {
            return Polyhedron::clone(&self.body);
        }
        let tris: Vec<[P3; 3]> = self.body_in(m).iter().flat_map(|p| p.tris.iter().copied()).collect();
        Polyhedron::of_triangles(&tris, &[], &[]).unwrap_or_else(|_| Polyhedron::clone(&self.body))
    }

    /// What a level plane at `z` cuts of it, in plan.
    pub fn cut_at(&self, m: &Model, z: f64) -> Cut {
        let placed = self.placement(m);
        let mut out = Cut::default();
        for p in self.body_in(m).iter().map(|p| placed.piece(p)).filter(|p| p.bottom <= z && z < p.top) {
            if p.surface {
                let skin = p.tris.iter().filter_map(|t| {
                    let ends: Vec<P2> = [(0, 1), (1, 2), (2, 0)]
                        .into_iter()
                        .filter_map(|(i, j)| {
                            let (a, b) = (t[i], t[j]);
                            let s = (z - a[2]) / (b[2] - a[2]);
                            ((a[2] < z) != (b[2] < z)).then(|| P2(a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s))
                        })
                        .collect();
                    if let [a, b] = ends[..] { Some((a, b)) } else { None }
                });
                out.lines.extend(skin.filter(|(a, b)| a.dist(*b) > 1e-3));
            } else {
                out.rings.extend(crate::view3d::level_slice(&p.tris, z));
            }
        }
        out
    }

    /// Stands at `at` with its x along `angle`; mirrored, `angle` is where its x went, and it is its own mirror image.
    pub fn stand(&mut self, at: P2, angle: f64, mirrored: bool) {
        self.at = at;
        self.angle = crate::model::normalize_angle(angle);
        if mirrored {
            self.body = self.body.moved(|[x, y, z]| [x, -y, z], true).into();
        }
    }

    /// `by` times as wide in plan about its origin, its heights as they were: what Scale does.
    pub fn widen(&mut self, by: f64) {
        self.body = self.body.moved(|[x, y, z]| [x * by, y * by, z], false).into();
    }

    /// Where its own axes stand in the model.
    pub fn frame(&self, m: &Model) -> Placement {
        self.placement(m)
    }

    /// Where a place of the model lies in its own axes.
    pub fn local(&self, m: &Model, p: P3) -> P3 {
        let placed = self.placement(m);
        placed.axes.map(|a| dot(sub(p, placed.origin), a))
    }
}

/// A body before it is cut, in upright axes: one piece for each part of it that stands apart.
fn pieces(body: &Polyhedron, shadow: Shadow, material: &str) -> Vec<Piece> {
    let piece = |(part, closed): (Polyhedron, bool)| {
        let tris: Vec<[P3; 3]> = part.triangles().into_iter().map(|(t, _)| t).collect();
        let [lo, hi] = part.bounds()?;
        // A skin is seen from above whichever way its faces look.
        let back: Vec<[P3; 3]> = if closed { Vec::new() } else { tris.iter().map(|&[a, b, c]| [a, c, b]).collect() };
        let mut rings = silhouette(tris.iter().chain(&back)).into_iter();
        Some(Piece {
            caps: tris.len(),
            surface: !closed,
            no_volume: false,
            shadow,
            tint: None,
            texture_map: None,
            outline: rings.next().unwrap_or_default(),
            holes: rings.collect(),
            bottom: lo[2],
            top: hi[2],
            material: material.to_string(),
            round: false,
            vis: None,
            layer: None,
            tris,
        })
    };
    body.bodies().into_iter().filter_map(piece).collect()
}

impl Built for Morph {
    fn uncut_key(&self, m: &Model) -> Key {
        let mut print = Printer::new();
        print.points(self.body.points.iter());
        print.add(&self.body.points.len());
        for f in &self.body.faces {
            print.add(&(&f.ring, &f.holes));
        }
        ("\0morph".to_string(), self.finish(m, None).to_string(), false, format!("{:?}|{:?}", print.print(), self.shadow))
    }

    fn uncut(&self, m: &Model) -> Vec<Piece> {
        pieces(&self.body, self.shadow, self.finish(m, None))
    }

    fn placement(&self, m: &Model) -> Placement {
        let at = [self.at.0, self.at.1, m.elevation(self.level) + self.offset];
        Placement { origin: at, axes: turned(self.angle, 0., 0.), upright: true, insertion: at }
    }

    fn operators(&self) -> &[Guid] {
        &self.solid_cuts
    }
}

impl Model {
    /// Morph `id`.
    pub fn morph(&self, id: Id) -> Option<&Morph> {
        match self.elements.get(id)? {
            crate::model::Element::Morph(s) => Some(s),
            _ => None,
        }
    }
}
