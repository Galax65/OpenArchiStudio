//! Morphs: a body of flat faces, kept as it is recorded, with its soft edges, its faces' surfaces and its own axes in plan.
use super::*;
use openarchistudio_core::geom::P2;
use openarchistudio_core::morphs::Morph;
use openarchistudio_core::polyhedron::Edge;
use openarchistudio_core::polyhedron::EdgeKind;
use openarchistudio_core::polyhedron::Face;
use openarchistudio_core::polyhedron::Polyhedron;
use openarchistudio_core::project_layers::PlanSymbol;
use openarchistudio_core::project_layers::Representation;
type Point = [f64; 3];

/// Of an edge's flags, the one a hard edge has: without it the faces beside it are shaded as one surface.
const HARD: usize = 0x40000;

/// What the end of a morph's record says, counted back from its last byte.
const MATERIAL: usize = 312;
const UNCUT_PEN: usize = 285;
const SURFACE: usize = 193;

/// The longest set of flags between a body's faces and their surfaces.
const FLAGS: usize = 1 << 16;

struct Solid {
    vertices: Vec<Point>,
    faces: Vec<Vec<Vec<u32>>>,
    /// The surface of each face, where all of them are said.
    surfaces: Vec<usize>,
    soft: Vec<[u32; 2]>,
    /// How far its own axes are turned in plan, degrees: zero for a body that leans or lies.
    angle: f64,
    low: Point,
    high: Point,
}

impl Solid {
    fn decode(body: Data<'_>, transform: Data<'_>) -> Result<Self> {
        let start = 115 + 2 * transform.int(106)?;
        let mut matrix = [[0.; 4]; 3];
        for (i, row) in matrix.iter_mut().enumerate() {
            for (j, x) in row.iter_mut().enumerate() {
                *x = transform.number(start + 32 * i + 8 * j)?;
            }
        }
        let det: f64 = (0..3)
            .map(|i| {
                let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                matrix[0][i] * (matrix[1][j] * matrix[2][k] - matrix[1][k] * matrix[2][j])
            })
            .sum();
        require(det.abs() > 1e-10, "singular morph transform")?;
        let upright = det > 0. && [matrix[2][0], matrix[2][1], matrix[0][2], matrix[1][2]].iter().all(|v| v.abs() < 1e-9);
        let angle = if upright { round(matrix[1][0].atan2(matrix[0][0]).to_degrees()) } else { 0. };
        let n = body.int(195)?;
        require((3..=openarchistudio_core::polyhedron::MAX_CORNERS).contains(&n), "morph vertices")?;
        body.bytes(199, n * 24)?;
        let mut vertices = Vec::with_capacity(n);
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for j in 0..n {
            let at = 199 + 24 * j;
            let xyz = [body.number(at)?, body.number(at + 8)?, body.number(at + 16)?];
            let mut p = [0.; 3];
            for i in 0..3 {
                let row = matrix[i];
                p[i] = round(1000. * (row[3] + (0..3).map(|a| row[a] * xyz[a]).sum::<f64>()));
                require(p[i].abs() < 1e8, "morph bounds")?;
                low[i] = low[i].min(p[i]);
                high[i] = high[i].max(p[i]);
            }
            vertices.push(p);
        }
        let start = 199 + 24 * n;
        let edge_count = body.int(start + 4)?;
        require((3..=openarchistudio_core::polyhedron::MAX_CORNERS).contains(&edge_count), "edge count")?;
        let base = start + 8 + 24 * edge_count;
        let count = body.int(base)?;
        require(count <= edge_count * 2 + openarchistudio_core::polyhedron::MAX_FACES, "morph edge uses")?;
        body.bytes(base + 4, count * 4)?;
        let normals = base + 4 + 4 * count;
        let normal_count = body.int(normals)?;
        require(normal_count <= count, "morph normals")?;
        let table = normals + 4 + normal_count * 24;
        let face_count = body.int(table)?;
        require((1..=openarchistudio_core::polyhedron::MAX_FACES).contains(&face_count), "morph face table")?;
        // A face is a run of the edge uses: signed references, counted from one, that go round its rings one after another. A
        // zero parts two rings.
        let mut faces = Vec::with_capacity(face_count);
        let mut used = 0;
        for f in 0..face_count {
            let row = table + 4 + 40 * f;
            let (first, last) = (body.int(row + 24)?, body.int(row + 28)?);
            require(first == used && last >= first && last < count, "morph face table")?;
            used = last + 1;
            let mut rings = Vec::new();
            let mut ring: Vec<u32> = Vec::new();
            let mut end = 0;
            for i in first..=last {
                let signed = body.int(base + 4 + 4 * i)? as i32;
                let e = signed.unsigned_abs() as usize;
                if e == 0 && ring.is_empty() {
                    continue;
                }
                require(e > 0 && e <= edge_count, "morph edge index")?;
                let at = start + 16 + 24 * (e - 1);
                let mut pair = [body.int(at)?, body.int(at + 4)?];
                if signed < 0 {
                    pair.reverse();
                }
                let [a, b] = pair;
                require(a < n && b < n && a != b && (ring.is_empty() || end == a), "broken face loop")?;
                ring.push(a as u32);
                end = b;
                if end == ring[0] as usize {
                    require(ring.len() >= 3, "morph face")?;
                    if det < 0. {
                        ring.reverse();
                    }
                    rings.push(std::mem::take(&mut ring));
                }
            }
            require(ring.is_empty() && !rings.is_empty(), "broken face loop")?;
            faces.push(rings);
        }
        require(used == count, "morph face table")?;
        let mut soft = Vec::new();
        for e in 0..edge_count {
            let at = start + 8 + 24 * e;
            let (a, b) = (body.int(at + 8)? as u32, body.int(at + 12)? as u32);
            if body.int(at)? & HARD == 0 && a != b {
                soft.push([a.min(b), a.max(b)]);
            }
        }
        let surfaces = surfaces(body, table + 4 + 40 * face_count, face_count);
        Ok(Self { vertices, faces, surfaces, soft, angle, low, high })
    }

    /// The body in axes turned with its own about the vertical, from the middle of its plan at its foot, which is returned too.
    /// `finish` names a face's surface, where it isn't the whole morph's.
    fn body(self, finish: impl Fn(usize) -> Option<String>) -> Result<(P2, f64, Polyhedron)> {
        let middle = |i: usize| round((self.low[i] + self.high[i]) / 2.);
        let (at, foot) = (P2(middle(0), middle(1)), self.low[2]);
        let along = openarchistudio_core::model::heading(self.angle);
        let local = |p: &Point| {
            let d = P2(p[0], p[1]) - at;
            [round(d.dot(along)), round(d.dot(along.perp())), round(p[2] - foot)]
        };
        let faces = self.faces.into_iter().enumerate().map(|(i, mut rings)| {
            let ring = rings.remove(0);
            Face { ring, holes: rings, finish: self.surfaces.get(i).and_then(|s| finish(*s)) }
        });
        let mut edges: Vec<Edge> = self.soft.into_iter().map(|ends| Edge { ends, kind: EdgeKind::Soft }).collect();
        edges.sort_by_key(|e| e.ends);
        edges.dedup_by_key(|e| e.ends);
        let body = Polyhedron { points: self.vertices.iter().map(local).collect(), faces: faces.collect(), edges };
        body.check()?;
        Ok((at, foot, body))
    }
}

/// The surface of each of `count` faces, which the record has after a set of flags of its own length from `from` on; none where
/// it isn't found.
fn surfaces(body: Data<'_>, from: usize, count: usize) -> Vec<usize> {
    let row = |at: usize, i: usize| {
        let at = at + 4 + 9 * i;
        (body.bytes(at, 5).ok()? == [3, 0, 1, 1, 0]).then(|| body.int(at + 5).ok()).flatten()
    };
    let starts = |at: &usize| body.int(*at) == Ok(count) && row(*at, 0).is_some() && row(*at, count - 1).is_some();
    let Some(at) = (from..body.0.len().min(from + FLAGS)).find(starts) else { return Vec::new() };
    (0..count).map(|i| row(at, i)).collect::<Option<_>>().unwrap_or_default()
}

impl Project<'_> {
    pub(super) fn solid(&mut self, id: Id, v: Data<'_>, floor: i32) -> Result<()> {
        let from_end = |back: usize| v.0.len().checked_sub(back).ok_or("morph settings");
        let base = self.base(v, from_end(MATERIAL)?)?;
        let own = v.int(from_end(SURFACE)?)?;
        let surface = self.finish(own)?.to_owned();
        let material = match self.building_names.get(&base) {
            Some(name) => name.clone(),
            None => self.finish(self.materials[&base])?.to_owned(),
        };
        let solid = Solid::decode(self.db.one(v, "body")?, v)?;
        if solid.surfaces.is_empty() {
            self.report.partial(id, "the surfaces of a morph's faces");
        }
        let angle = solid.angle;
        let (at, offset, body) = solid.body(|s| (s != own).then(|| self.surfaces.get(&s).cloned()).flatten())?;
        let level = native_guid(self.levels[&floor].source);
        let made = Morph { level, offset, at, angle, body: body.into(), material, surface: Some(surface), ..Morph::default() };
        let reply = json!({"id": self.session.model_mut().insert(openarchistudio_core::model::Element::Morph(made))});
        identify(&mut self.session, &reply, id)?;
        // Every one observed is shown by its outline alone, in its uncut pen.
        let pen = v.short(from_end(UNCUT_PEN)?).ok().and_then(|p| u8::try_from(p).ok()).filter(|p| *p > 0);
        let symbol = PlanSymbol { display: Representation::Outlines, pen, ..Default::default() };
        self.session.model_mut().project_layers.symbols.insert(native_guid(id), symbol);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(bytes: &mut Vec<u8>, v: usize) {
        bytes.extend((v as u32).to_le_bytes());
    }

    /// The end of a morph's record, its body's placement in it: turned by `angle` degrees, its own origin at 5, 3, 1 m.
    fn stands(angle: f64) -> Vec<u8> {
        let mut r = vec![0; 115];
        let (s, c) = angle.to_radians().sin_cos();
        for v in [[c, -s, 0., 5.], [s, c, 0., 3.], [0., 0., 1., 1.]].as_flattened() {
            r.extend(v.to_le_bytes());
        }
        r
    }

    /// A block 2 by 1 m, 1 m high, with a hole through its top and bottom, in metres; its first upright edge is soft, and its
    /// top has surface 7 where the rest has 5.
    fn block() -> Vec<u8> {
        let ring = |[a, b, c, d]: [f64; 4], z: f64| [[a, b, z], [c, b, z], [c, d, z], [a, d, z]];
        let (outer, inner) = ([0., 0., 2., 1.], [0.5, 0.25, 1.5, 0.75]);
        let points: Vec<[f64; 3]> = [ring(outer, 0.), ring(outer, 1.), ring(inner, 0.), ring(inner, 1.)].concat();
        let mut edges: Vec<[usize; 2]> = Vec::new();
        let mut uses: Vec<i32> = Vec::new();
        let mut faces = Vec::new();
        let mut face = |rings: &[&[usize]]| {
            let first = uses.len();
            for (k, ring) in rings.iter().enumerate() {
                if k > 0 {
                    uses.push(0);
                }
                for (i, &a) in ring.iter().enumerate() {
                    let b = ring[(i + 1) % ring.len()];
                    let known = edges.iter().position(|e| *e == [a, b] || *e == [b, a]);
                    let at = known.unwrap_or_else(|| {
                        edges.push([a, b]);
                        edges.len() - 1
                    });
                    uses.push(if edges[at] == [a, b] { at as i32 + 1 } else { -(at as i32) - 1 });
                }
            }
            faces.push([first, uses.len() - 1]);
        };
        face(&[&[3, 2, 1, 0], &[8, 9, 10, 11]]);
        face(&[&[4, 5, 6, 7], &[15, 14, 13, 12]]);
        for i in 0..4 {
            let j = (i + 1) % 4;
            face(&[&[i, j, j + 4, i + 4]]);
            face(&[&[8 + j, 8 + i, 12 + i, 12 + j]]);
        }
        let mut r = vec![0; 195];
        put(&mut r, points.len());
        points.as_flattened().iter().for_each(|v| r.extend(v.to_le_bytes()));
        put(&mut r, 0);
        put(&mut r, edges.len());
        for e in &edges {
            let soft = *e == [1, 5] || *e == [5, 1];
            [if soft { 2 } else { HARD | 0x1000 }, 65536, e[0], e[1], 0, 0].iter().for_each(|v| put(&mut r, *v));
        }
        put(&mut r, uses.len());
        uses.iter().for_each(|v| r.extend(v.to_le_bytes()));
        put(&mut r, 0);
        put(&mut r, faces.len());
        for (i, [first, last]) in faces.iter().enumerate() {
            [2, 0, 0, 1, 0, i + 1, *first, *last, 0, 0].iter().for_each(|v| put(&mut r, *v));
        }
        r.extend([0x26, 0, 0, 0, 0xf3, 1, 0]);
        put(&mut r, faces.len());
        for i in 0..faces.len() {
            r.extend([3, 0, 1, 1, 0]);
            put(&mut r, if i == 1 { 7 } else { 5 });
        }
        r
    }

    #[test]
    fn a_body_keeps_its_holes_soft_edges_surfaces_and_axes() {
        let solid = Solid::decode(Data(&block()), Data(&stands(90.))).unwrap();
        assert_eq!((solid.angle, solid.low, solid.high), (90., [4000., 3000., 1000.], [5000., 5000., 2000.]));
        let (at, foot, body) = solid.body(|s| (s == 7).then(|| "Red".to_owned())).unwrap();
        assert_eq!((at, foot, body.closed()), (P2(4500., 4000.), 1000., true));
        assert!((body.volume() - 1.5e9).abs() < 1., "{}", body.volume());
        assert_eq!(body.bounds(), Some([[-1000., -500., 0.], [1000., 500., 1000.]]), "in its own axes it is as it was made");
        let red: Vec<_> = body.faces.iter().filter(|f| f.finish.is_some()).map(|f| (f.holes.len(), f.finish.clone())).collect();
        assert_eq!(red, [(1, Some("Red".to_owned()))]);
        assert_eq!(body.edges, [Edge { ends: [1, 5], kind: EdgeKind::Soft }]);
    }

    #[test]
    fn a_cut_short_or_senseless_record_is_refused() {
        let whole = block();
        let stands = stands(0.);
        for n in (0..whole.len()).step_by(7) {
            if let Ok(s) = Solid::decode(Data(&whole[..n]), Data(&stands)) {
                assert!(s.surfaces.is_empty() && s.body(|_| None).is_ok(), "{n}");
            }
        }
        for at in (195..whole.len()).step_by(4) {
            let mut bad = whole.clone();
            bad[at..(at + 4).min(whole.len())].fill(0xff);
            let _ = Solid::decode(Data(&bad), Data(&stands)).and_then(|s| s.body(|_| None));
        }
    }
}
