//! Recover resizeable profiles only when both caps and all side faces agree.
use super::*;
use object_definitions::Shape;
type Point = [f64; 3];

struct Solid {
    vertices: Vec<Point>,
    faces: Vec<Vec<usize>>,
    shells: Vec<usize>,
    open: Vec<bool>,
    low: Point,
    high: Point,
}
// Components follow source edge identities. Distinct shells can touch
// at a vertex or along coincident edges with different identities.
fn root(parents: &mut [usize], mut i: usize) -> usize {
    while parents[i] != i {
        parents[i] = parents[parents[i]];
        i = parents[i];
    }
    i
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
        let n = body.int(195)?;
        require((3..=openarchistudio_core::object::MAX_TRIANGLES * 3).contains(&n), "morph vertices")?;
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
        require((3..=openarchistudio_core::object::MAX_TRIANGLES * 3).contains(&edge_count), "edge count")?;
        let base = start + 8 + 24 * edge_count;
        let count = body.int(base)?;
        require(count <= edge_count * 2, "morph edge uses")?;
        // Each nonzero signed edge is a one-based reference. Traversing in
        // source order works for open skins and concave faces as well as solids.
        // A solid traverses each edge once in each direction. Count the
        // source references before triangulation introduces internal edges.
        let mut sides = vec![(usize::MAX, 0u8); edge_count];
        let mut shells = Vec::new();
        let mut faces = Vec::new();
        let mut face = Vec::new();
        let mut end = 0;
        for i in 0..count {
            let signed = body.int(base + 4 + 4 * i)? as i32;
            let e = signed.unsigned_abs() as usize;
            require(e > 0 && e <= edge_count, "morph edge index")?;
            let side = if signed < 0 { 1 } else { 2 };
            let (owner, used) = &mut sides[e - 1];
            let index = faces.len();
            if face.is_empty() {
                shells.push(index);
            }
            if *owner == usize::MAX {
                *owner = index;
            } else {
                let (a, b) = (root(&mut shells, index), root(&mut shells, *owner));
                shells[a.max(b)] = a.min(b);
            }
            if *used & side != 0 {
                *used |= 4;
            }
            *used |= side;
            let at = start + 16 + 24 * (e - 1);
            let mut pair = [body.int(at)?, body.int(at + 4)?];
            if signed < 0 {
                pair.reverse();
            }
            let [a, b] = pair;
            require(a < n && b < n && a != b && (face.is_empty() || end == a), "broken face loop")?;
            require(face.len() < 512, "morph face complexity")?;
            face.push(a);
            end = b;
            if end == face[0] {
                require(face.len() >= 3, "morph face")?;
                if det < 0. {
                    face.reverse();
                }
                faces.push(std::mem::take(&mut face));
            }
        }
        let normals = base + 4 + 4 * count;
        let normal_count = body.int(normals)?;
        require(
            normal_count <= count && face.is_empty() && !faces.is_empty() && body.int(normals + 4 + normal_count * 24)? == faces.len(),
            "morph face table",
        )?;
        let mut components = BTreeMap::new();
        for i in 0..shells.len() {
            let group = root(&mut shells, i);
            shells[i] = group;
            let next = components.len();
            components.entry(group).or_insert(next);
        }
        require(components.len() <= openarchistudio_core::object::MAX_FORMS, "morph shell count")?;
        for index in &mut shells {
            *index = components[index];
        }
        let mut open = vec![false; components.len()];
        for (face, used) in sides {
            if used != 0 && used != 3 {
                open[shells[face]] = true;
            }
        }
        Ok(Self { vertices, faces, shells, open, low, high })
    }
    fn profile(&self, [u, v, w]: [usize; 3]) -> Option<Vec<[f64; 2]>> {
        if self.open != [false] {
            return None;
        }
        let cap = |z: f64| self.faces.iter().find(|f| f.iter().all(|&i| self.vertices[i][w] == z));
        let bottom = cap(self.low[w])?;
        let top = cap(self.high[w])?;
        if bottom.len() != top.len() || bottom.len() * 2 != self.vertices.len() || self.faces.len() != bottom.len() + 2 {
            return None;
        }
        let uv = |i: usize| [self.vertices[i][u], self.vertices[i][v]];
        let above = |i: usize| top.iter().copied().find(|&j| uv(i) == uv(j));
        let mut area = 0.;
        for (&i, &j) in bottom.iter().zip(bottom.iter().cycle().skip(1)) {
            let side = [i, j, above(i)?, above(j)?];
            if !self.faces.iter().any(|f| f.len() == 4 && side.iter().all(|k| f.contains(k))) {
                return None;
            }
            let ([x, y], [a, b]) = (uv(i), uv(j));
            area += x * b - y * a;
        }
        let mut points: Vec<_> = bottom.iter().copied().map(uv).collect();
        if area < 0. {
            points.reverse();
        }
        let first = points.iter().enumerate().min_by(|(_, a), (_, b)| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])))?.0;
        points.rotate_left(first);
        Some(points)
    }

    fn shape(&self, finish: &str, origin: Point) -> Result<(String, Shape)> {
        let dims = ["Width", "Depth", "Height"];
        let mut s = Shape { dims: json!({"Finish":finish}), ..Shape::default() };
        for (i, key) in dims.iter().enumerate() {
            s.dims[*key] = json!(round(self.high[i] - self.low[i]));
        }
        for (plane, axes) in [("xy", [0, 1, 2]), ("xz", [0, 2, 1]), ("yz", [1, 2, 0])] {
            let Some(points) = self.profile(axes) else { continue };
            let [u, v, w] = axes;
            let mut controls = HashMap::new();
            for a in [u, v] {
                let mut coords: Vec<_> = self.vertices.iter().map(|p| p[a]).collect();
                coords.sort_by(f64::total_cmp);
                coords.dedup();
                for (i, &x) in coords.iter().enumerate().skip(1).take(coords.len().saturating_sub(2)) {
                    let key = format!("Ratio{}{i}", dims[a]);
                    s.dims[&key] = json!((x - self.low[a]) / (self.high[a] - self.low[a]));
                    controls.insert((a, x.to_bits()), key);
                }
            }
            let coord = |a: usize, x: f64| {
                let d = dims[a];
                if x == self.low[a] {
                    if a == 2 { json!(0) } else { json!(format!("-{d} / 2")) }
                } else if x == self.high[a] {
                    if a == 2 { json!(d) } else { json!(format!("{d} / 2")) }
                } else {
                    let start = if a == 2 { String::new() } else { format!("-{d} / 2 + ") };
                    json!(format!("{start}{d} * {}", controls[&(a, x.to_bits())]))
                }
            };
            let profile: Vec<_> = points.iter().map(|&[x, y]| [coord(u, x), coord(v, y)]).collect();
            s.forms
                .push(json!({"plane":plane,"profile":profile,"from":coord(w,self.low[w]),"to":coord(w,self.high[w]),"material":"Finish"}));
            return Ok((format!("Профиль {} · {}", plane.to_uppercase(), points.len()), s));
        }
        // Project each face onto its largest signed area. A fan from
        // the first corner would cover the voids in reentrant faces.
        let local = |i: usize| [0, 1, 2].map(|j| self.vertices[i][j] - origin[j]);
        let mut groups = vec![Vec::new(); self.open.len()];
        let mut total = 0;
        for (f, &shell) in self.faces.iter().zip(&self.shells) {
            let (area, ring) = [(0, 1), (1, 2), (2, 0)]
                .into_iter()
                .map(|(x, y)| {
                    let ring: Vec<_> = f.iter().map(|&i| openarchistudio_core::geom::P2(local(i)[x], local(i)[y])).collect();
                    (openarchistudio_core::geom::area(&ring), ring)
                })
                .max_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
                .ok_or("missing morph face")?;
            let triangles = openarchistudio_core::geom::triangulate(&ring);
            let covered: f64 = triangles.iter().map(|&[a, b, c]| (ring[b] - ring[a]).cross(ring[c] - ring[a]) * 0.5).sum();
            require((covered - area.abs()).abs() <= 1e-5 * area.abs().max(1.), "incomplete morph face")?;
            for mut triangle in triangles {
                if area < 0. {
                    triangle.swap(1, 2);
                }
                groups[shell].push(triangle.map(|i| local(f[i])));
                total += 1;
            }
            require(total <= openarchistudio_core::object::MAX_TRIANGLES, "morph mesh complexity")?;
        }
        // Scale about the placement (centred in plan, based at the bottom).
        // A flat axis has no source span to resize.
        let scale = dims.map(|key| {
            let span = s.dims[key].as_f64().unwrap_or_default();
            if span > 0. { json!(format!("{key} / {span}")) } else { json!(1) }
        });
        for (tris, &open) in groups.into_iter().zip(&self.open) {
            require(!tris.is_empty(), "empty morph shell")?;
            s.forms.push(json!({
                "mesh": tris, "mesh_transform": [scale,[0,0,0]], "material": "Finish", "allow_surface": open
            }));
        }
        Ok(("Морф".into(), s))
    }
}
impl Project<'_> {
    pub(super) fn solid(&mut self, id: Id, v: Data<'_>, floor: i32) -> Result<()> {
        let solid = Solid::decode(self.db.one(v, "body")?, v)?;
        let centre = |i: usize| (solid.low[i] + solid.high[i]) / 2.;
        let [x, y, z] = [centre(0), centre(1), solid.low[2]];
        let surface = v.int(v.0.len().checked_sub(193).ok_or("morph surface")?)?;
        let (label, shape) = solid.shape(self.finish(surface)?, [x, y, z])?;
        self.objects.register(
            "generic",
            &label,
            shape,
            Some((id, json!({"level":native_guid(self.levels[&floor].source),"at":[x,y],"offset":z}))),
        );
        Ok(())
    }
}
