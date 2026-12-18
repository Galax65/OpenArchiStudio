//! Recover resizeable profiles only when both caps and all side faces agree.
use super::*;
use object_definitions::Shape;
type Point = [f64; 3];

struct Solid {
    vertices: Vec<Point>,
    faces: Vec<Vec<usize>>,
    low: Point,
    high: Point,
}

impl Solid {
    fn decode(body: Data<'_>, transform: Data<'_>) -> Result<Self> {
        let mut delta = [0.; 3];
        for (i, t) in delta.iter_mut().enumerate() {
            for j in 0..3 {
                require(transform.number(129 + 32 * i + 8 * j)? == if i == j { 1. } else { 0. }, "morph rotation")?;
            }
            *t = transform.number(153 + 32 * i)? * 1000.;
        }
        let n = body.int(195)?;
        require(matches!(n, 8 | 14), "unexpected solid")?;
        let mut vertices = Vec::new();
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        let mut centre = [0.; 3];
        for j in 0..n {
            let mut p = body.point::<3>(199 + 24 * j)?;
            for k in 0..3 {
                p[k] = round(p[k] + delta[k]);
                low[k] = low[k].min(p[k]);
                high[k] = high[k].max(p[k]);
                centre[k] += p[k] / n as f64;
            }
            vertices.push(p);
        }
        let start = 199 + 24 * n;
        let m = body.int(start + 4)?;
        require(matches!(m, 12 | 21), "edge count")?;
        let mut sides = BTreeMap::new();
        for j in 0..m {
            let i = start + 16 + 24 * j;
            let (p, q, r, s) = (body.int(i)?, body.int(i + 4)?, body.int(i + 8)?, body.int(i + 12)?);
            require(p < n && q < n && p != q && r != s, "invalid edge")?;
            for key in [r, s] {
                sides.entry(key).or_insert_with(Vec::new).push([p, q]);
            }
        }
        require(n + sides.len() == m + 2, "solid topology")?;
        let mut faces = Vec::new();
        for mut edges in sides.into_values() {
            let [u, mut next] = edges.pop().ok_or("missing edge")?;
            let mut face = vec![u];
            while !edges.is_empty() {
                face.push(next);
                let idx = edges.iter().position(|e| e.contains(&next)).ok_or("open edge loop")?;
                let [a, b] = edges.remove(idx);
                next = a + b - next;
            }
            require(next == u && face.len() >= 3, "open face")?;
            let [a, b, c] = [0, 1, 2].map(|i| vertices[face[i]]);
            let volume: f64 = (0..3)
                .map(|k| {
                    let (i, j) = ((k + 1) % 3, (k + 2) % 3);
                    (a[k] - centre[k]) * ((b[i] - a[i]) * (c[j] - a[j]) - (c[i] - a[i]) * (b[j] - a[j]))
                })
                .sum();
            require(volume.abs() > 0.01, "flat face")?;
            if volume < 0. {
                face.reverse();
            }
            faces.push(face);
        }
        Ok(Self { vertices, faces, low, high })
    }
    fn profile(&self, [u, v, w]: [usize; 3]) -> Option<Vec<[f64; 2]>> {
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

    fn shape(&self, finish: &str, origin: Point) -> (String, Shape) {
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
            return (format!("Профиль {} · {}", plane.to_uppercase(), points.len()), s);
        }
        // Keep a triangulated form in the object without a temporary OBJ link.
        let local = |i: usize| [0, 1, 2].map(|j| self.vertices[i][j] - origin[j]);
        let mut tris = Vec::new();
        for f in &self.faces {
            for edge in f[1..].windows(2) {
                tris.push([local(f[0]), local(edge[0]), local(edge[1])]);
            }
        }
        s.forms.push(json!({"mesh":tris,"material":"Finish"}));
        ("Морф".into(), s)
    }
}
impl Project<'_> {
    pub(super) fn solid(&mut self, id: Id, v: Data<'_>, floor: i32) -> Result<()> {
        let solid = Solid::decode(self.db.one(v, "body")?, v)?;
        let centre = |i: usize| (solid.low[i] + solid.high[i]) / 2.;
        let [x, y, z] = [centre(0), centre(1), solid.low[2]];
        let surface = v.int(v.0.len().checked_sub(193).ok_or("morph surface")?)?;
        let (label, shape) = solid.shape(self.finish(surface)?, [x, y, z]);
        self.objects.register("generic", &label, shape, Some((id, json!({"level":self.levels[&floor].name,"at":[x,y],"offset":z}))));
        Ok(())
    }
}
