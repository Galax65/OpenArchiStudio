//! A solid or a surface given by its faces, whose corners follow the parameters. For what no profile sweeps: a pyramid, a tube
//! with mitred corners, a patch between four lines.
use super::*;

/// The most corners one polyhedron places.
pub const MAX_CORNERS: usize = 32_768;
/// The most corners its faces name together.
const MAX_NAMED: usize = 300_000;
/// The most corners of one face.
const MAX_RING: usize = 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Polyhedron {
    /// Its corners in the object's own axes, in millimetres.
    pub points: Vec<[Expr; 3]>,
    /// Each face's outline, then its holes, by corner: counter-clockwise seen from outside, the holes clockwise.
    pub faces: Vec<Vec<Vec<u32>>>,
}

type Flat = [f64; 2];

impl Polyhedron {
    /// Whether its faces are ones that can be drawn, and unless it is a `surface`, whether they leave no edge open.
    pub(super) fn check(&self, surface: bool) -> Result<(), String> {
        if self.points.len() > MAX_CORNERS {
            return Err(format!("its polyhedron has {} corners, more than {MAX_CORNERS}", self.points.len()));
        }
        if self.faces.is_empty() {
            return Err("its polyhedron has no faces".into());
        }
        if self.faces.iter().flatten().map(Vec::len).sum::<usize>() > MAX_NAMED {
            return Err(format!("its polyhedron's faces name more than {MAX_NAMED} corners"));
        }
        let mut open: HashMap<(u32, u32), i32> = HashMap::new();
        for (i, face) in self.faces.iter().enumerate() {
            if face.is_empty() || face.iter().any(|ring| ring.len() < 3) {
                return Err(format!("face {} of its polyhedron needs an outline of three corners or more", i + 1));
            }
            if face.iter().map(Vec::len).sum::<usize>() > MAX_RING {
                return Err(format!("face {} of its polyhedron has more than {MAX_RING} corners", i + 1));
            }
            for ring in face {
                for (k, &a) in ring.iter().enumerate() {
                    let b = ring[(k + 1) % ring.len()];
                    if a as usize >= self.points.len() {
                        return Err(format!("face {} of its polyhedron names corner {a}, and there are {}", i + 1, self.points.len()));
                    }
                    if a == b {
                        return Err(format!("face {} of its polyhedron has corner {a} twice in a row", i + 1));
                    }
                    *open.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
                }
            }
        }
        if !surface && let Some((a, b)) = open.iter().filter(|(_, n)| **n != 0).map(|(edge, _)| *edge).min() {
            return Err(format!("its polyhedron is open between corners {a} and {b}: close it, or say `allow_surface`"));
        }
        Ok(())
    }

    /// Where its corners stand.
    pub(super) fn corners<'a>(&'a self, mut num: impl FnMut(&'a Expr) -> Result<f64, String>) -> Result<Vec<P3>, String> {
        let mut place = |[x, y, z]: &'a [Expr; 3]| -> Result<P3, String> { Ok([num(x)?, num(y)?, num(z)?]) };
        let corners = self.points.iter().map(&mut place).collect::<Result<Vec<_>, _>>()?;
        if corners.iter().flatten().any(|x| !x.is_finite() || x.abs() > MAX_COORD) {
            return Err("a corner of it isn't a usable number".into());
        }
        Ok(corners)
    }

    /// Its faces as triangles, a solid's turned out. None where the parameters leave it no area.
    pub(super) fn triangles(&self, at: &[P3], surface: bool) -> Vec<[P3; 3]> {
        let mut tris = Vec::new();
        for face in &self.faces {
            for ids in face_triangles(face, at) {
                let [a, b, c] = ids.map(|i| at.get(i as usize).copied().unwrap_or_default());
                // Corners that come together leave a face without area.
                if a != b && b != c && a != c {
                    tris.push([a, b, c]);
                }
            }
        }
        if let Some(from) = tris.first().map(|t| t[0]).filter(|_| !surface) {
            let volume: f64 = tris.iter().map(|t| t.map(|p| add(p, mul(from, -1.)))).map(|[a, b, c]| dot(a, cross(b, c))).sum();
            if volume < 0. {
                tris.iter_mut().for_each(|t| t.swap(1, 2));
            }
        }
        tris
    }
}

fn side(a: Flat, b: Flat, p: Flat) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

/// Whether two segments cross at a point inside both.
fn crosses(a: Flat, b: Flat, c: Flat, d: Flat) -> bool {
    if [c, d].iter().any(|p| *p == a || *p == b) {
        return false;
    }
    side(a, b, c) * side(a, b, d) <= 0. && side(c, d, a) * side(c, d, b) <= 0.
}

/// A face with its holes as triangles, each edge of it on one of them, so that faces that share their edges stay closed.
pub(crate) fn face_triangles(rings: &[Vec<u32>], at: &[P3]) -> Vec<[u32; 3]> {
    let Some((outer, holes)) = rings.split_first() else { return Vec::new() };
    if let ([a, b, c], []) = (outer.as_slice(), holes) {
        return vec![[*a, *b, *c]];
    }
    let place = |i: u32| at.get(i as usize).copied().unwrap_or_default();
    let from = place(outer[0]);
    let mut normal = [0.; 3];
    for (k, &i) in outer.iter().enumerate() {
        let next = outer[(k + 1) % outer.len()];
        normal = add(normal, cross(add(place(i), mul(from, -1.)), add(place(next), mul(from, -1.))));
    }
    // Look along the axis the face turns most towards.
    let axis = (0..3).fold(0, |best, i| if normal[i].abs() > normal[best].abs() { i } else { best });
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let (u, v) = if normal[axis] < 0. { (v, u) } else { (u, v) };
    let flat = |i: u32| {
        let p = place(i);
        [p[u], p[v]]
    };
    let mut ring = outer.clone();
    let right = |hole: &[u32]| hole.iter().map(|i| flat(*i)[0]).fold(f64::NEG_INFINITY, f64::max);
    let mut holes: Vec<&Vec<u32>> = holes.iter().collect();
    holes.sort_by(|a, b| right(b).total_cmp(&right(a)));
    // Join each hole to the outline by the shortest line that crosses nothing, or by the shortest there is.
    for hole in holes {
        let clear = |p: Flat, q: Flat| {
            [ring.as_slice(), hole.as_slice()]
                .iter()
                .all(|r| (0..r.len()).all(|k| !crosses(p, q, flat(r[k]), flat(r[(k + 1) % r.len()]))))
        };
        let mut ways: Vec<(f64, usize, usize)> = Vec::with_capacity(ring.len() * hole.len());
        for (i, p) in ring.iter().enumerate() {
            for (j, q) in hole.iter().enumerate() {
                let (a, b) = (flat(*p), flat(*q));
                ways.push(((a[0] - b[0]).hypot(a[1] - b[1]), i, j));
            }
        }
        ways.sort_by(|a, b| a.0.total_cmp(&b.0));
        let best = ways.iter().take(256).find(|(_, i, j)| clear(flat(ring[*i]), flat(hole[*j]))).or(ways.first());
        let Some(&(_, i, j)) = best else { continue };
        let way: Vec<u32> = hole[j..].iter().chain(&hole[..=j]).chain([&ring[i]]).copied().collect();
        ring.splice(i + 1..i + 1, way);
    }
    let mut tris = Vec::with_capacity(ring.len());
    while ring.len() > 3 {
        let n = ring.len();
        let ear = (0..n).find(|&i| {
            let [a, b, c] = [ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]].map(flat);
            side(a, b, c) > 1e-9
                && ring
                    .iter()
                    .map(|p| flat(*p))
                    .filter(|p| *p != a && *p != b && *p != c)
                    .all(|p| side(a, b, p) < 1e-9 || side(b, c, p) < 1e-9 || side(c, a, p) < -1e-9)
        });
        let Some(i) = ear else { break };
        tris.push([ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]]);
        ring.remove(i);
    }
    // What is left is a triangle, or an outline the parameters cross over itself: a fan keeps every edge.
    tris.extend((1..ring.len().saturating_sub(1)).map(|k| [ring[0], ring[k], ring[k + 1]]));
    tris
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn object(form: serde_json::Value) -> ObjectDefinition {
        serde_json::from_value(json!({
            "parameters": [{"name":"Width","value":600.0},{"name":"Height","value":900.0},{"name":"Finish","kind":"material","value":""}],
            "types": {"Standard": {}},
            "forms": [form]
        }))
        .unwrap()
    }

    fn values(f: &ObjectDefinition, sizes: [f64; 2]) -> BTreeMap<String, Val> {
        let mut values = f.values("Standard", &BTreeMap::new()).unwrap();
        values.insert("Width".into(), Val::Number(sizes[0]));
        values.insert("Height".into(), Val::Number(sizes[1]));
        values
    }

    fn volume(tris: &[[P3; 3]]) -> f64 {
        tris.iter().map(|[a, b, c]| dot(*a, cross(*b, *c)) / 6.).sum()
    }

    /// A pyramid on a square as wide as `Width`, up to `Height`.
    fn pyramid() -> serde_json::Value {
        json!({
            "polyhedron": {
                "points": [["-Width/2","-Width/2",0],["Width/2","-Width/2",0],["Width/2","Width/2",0],["-Width/2","Width/2",0],[0,0,"Height"]],
                "faces": [[[3,2,1,0]],[[0,1,4]],[[1,2,4]],[[2,3,4]],[[3,0,4]]]
            }
        })
    }

    #[test]
    fn its_corners_follow_the_parameters_and_its_faces_stay_turned_out() {
        let f = object(pyramid());
        f.check(&|_| true).unwrap();
        for sizes in [[600., 900.], [1200., 300.], [600., -900.]] {
            let pieces = f.pieces(&values(&f, sizes)).unwrap();
            let [piece] = pieces.as_slice() else { panic!("one solid") };
            assert_eq!(piece.tris.len(), 6);
            let wanted = sizes[0] * sizes[0] * sizes[1].abs() / 3.;
            assert!((volume(&piece.tris) - wanted).abs() < 1., "{} of {wanted}", volume(&piece.tris));
            assert_eq!((piece.bottom, piece.top), (sizes[1].min(0.), sizes[1].max(0.)));
        }
        // With no height it draws nothing that holds a volume, and is no error.
        let flat: f64 = f.pieces(&values(&f, [600., 0.])).unwrap().iter().map(|p| volume(&p.tris)).sum();
        assert_eq!(flat, 0.);
    }

    #[test]
    fn a_face_keeps_its_holes() {
        // A square tube given by its faces: its ends have holes.
        let ring = |x: &str, z: serde_json::Value| -> Vec<serde_json::Value> {
            [("-", "-"), ("", "-"), ("", ""), ("-", "")].iter().map(|(a, b)| json!([format!("{a}{x}"), format!("{b}{x}"), z])).collect()
        };
        let points = [ring("Width/2", json!(0)), ring("Width/4", json!(0)), ring("Width/2", json!("Height")), ring("Width/4", json!("Height"))];
        let mut faces = vec![json!([[3, 2, 1, 0], [4, 5, 6, 7]]), json!([[8, 9, 10, 11], [15, 14, 13, 12]])];
        for k in 0..4 {
            let n = (k + 1) % 4;
            faces.push(json!([[k, n, 8 + n, 8 + k]]));
            faces.push(json!([[4 + n, 4 + k, 12 + k, 12 + n]]));
        }
        let f = object(json!({"polyhedron": {"points": points.concat(), "faces": faces}}));
        f.check(&|_| true).unwrap();
        for sizes in [[600., 900.], [100., 40.]] {
            let pieces = f.pieces(&values(&f, sizes)).unwrap();
            let wanted = sizes[0] * sizes[0] * 0.75 * sizes[1];
            assert!((volume(&pieces[0].tris) - wanted).abs() < 1., "{} of {wanted}", volume(&pieces[0].tris));
        }
    }

    #[test]
    fn a_void_cuts_it_and_it_stands_where_its_box_says() {
        let mut f = object(pyramid());
        let cutter = json!({"profile":[["-Width","-Width"],["Width","-Width"],["Width","Width"],["-Width","Width"]],
            "from":"Height/2","to":"Height*2","void":true,"cuts":"forms"});
        f.forms.push(serde_json::from_value(cutter).unwrap());
        f.check(&|_| true).unwrap();
        let sizes = values(&f, [600., 900.]);
        let pieces = f.pieces(&sizes).unwrap();
        // Half its height holds seven eighths of it.
        let wanted = 600. * 600. * 900. / 3. * 7. / 8.;
        assert!((volume(&pieces[0].tris) - wanted).abs() < 10., "{}", volume(&pieces[0].tris));
        let whole = object(pyramid());
        let bounds = whole.conservative_bounds(&sizes).unwrap();
        assert!(bounds[0][0] <= -300. && bounds[1][2] >= 900. && bounds[1][2] < 902., "{bounds:?}");
    }

    #[test]
    fn one_that_is_open_or_names_no_corner_is_refused() {
        let refused = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut form = pyramid();
            change(&mut form);
            object(form).check(&|_| true).unwrap_err()
        };
        let open = |form: &mut serde_json::Value| drop(form["polyhedron"]["faces"].as_array_mut().unwrap().pop());
        assert!(refused(&open).contains("open between corners 0 and 3"), "{}", refused(&open));
        assert!(refused(&|form| form["polyhedron"]["faces"][0] = json!([[3, 2, 9, 0]])).contains("names corner 9"));
        assert!(refused(&|form| form["polyhedron"]["faces"][0] = json!([[3, 2]])).contains("three corners"));
        assert!(refused(&|form| form["polyhedron"]["faces"] = json!([])).contains("no faces"));
        assert!(refused(&|form| form["mesh"] = json!([[[0, 0, 0], [1, 0, 0], [0, 1, 0]]])).contains("one of them"));
        assert!(refused(&|form| form["to"] = json!("x".repeat(MAX_FORMULA + 1))).contains("longer"));
        let mut sheet = pyramid();
        open(&mut sheet);
        sheet["allow_surface"] = json!(true);
        let f = object(sheet);
        f.check(&|_| true).unwrap();
        assert!(f.pieces(&values(&f, [600., 900.])).unwrap()[0].surface);
    }

    #[test]
    fn a_parameter_it_reads_keeps_its_new_name() {
        let mut f = object(pyramid());
        f.rename_parameter("Width", "Breadth");
        let text = serde_json::to_string(&f.forms).unwrap();
        assert!(text.contains("-Breadth/2") && !text.contains("Width"), "{text}");
    }

    #[test]
    fn an_outline_that_crosses_itself_still_uses_every_edge() {
        let at = [[0., 0., 0.], [10., 10., 0.], [10., 0., 0.], [0., 10., 0.]];
        assert_eq!(face_triangles(&[vec![0, 1, 2, 3]], &at).len(), 2);
    }
}
