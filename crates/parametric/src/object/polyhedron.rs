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
    pub(super) fn triangles(
        &self,
        at: &[P3],
        surface: bool,
        mut samples: Option<&mut texture::Samples<'_>>,
    ) -> Result<Vec<[P3; 3]>, String> {
        let mut tris = Vec::new();
        let indexed = samples.as_ref().is_some_and(|s| s.indexed());
        let (mut rings, mut points, mut start) = (Vec::<Vec<u32>>::new(), Vec::new(), 0);
        for face in &self.faces {
            // Only a seam needs occurrence IDs. Reuse this face's buffers
            // and keep the original point indices for ordinary polyhedra.
            let (rings, positions) = if indexed {
                points.clear();
                rings.resize_with(face.len(), Vec::new);
                for (staged, ring) in rings.iter_mut().zip(face) {
                    staged.clear();
                    for &i in ring {
                        staged.push(u32::try_from(points.len()).map_err(|_| "face corner limit")?);
                        points.push(*at.get(i as usize).ok_or("invalid face corner")?);
                    }
                }
                (rings.as_slice(), points.as_slice())
            } else {
                (face.as_slice(), at)
            };
            for ids in face_triangles(rings, positions) {
                let [a, b, c] = ids.map(|i| positions.get(i as usize).copied().unwrap_or_default());
                // Corners that come together leave a face without area.
                if a != b && b != c && a != c {
                    if let Some(samples) = samples.as_deref_mut() {
                        samples.emit(start, ids)?;
                    }
                    tris.push([a, b, c]);
                }
            }
            if indexed {
                start += positions.len();
            }
        }
        if let Some(from) = tris.first().map(|t| t[0]).filter(|_| !surface) {
            let volume: f64 = tris.iter().map(|t| t.map(|p| add(p, mul(from, -1.)))).map(|[a, b, c]| dot(a, cross(b, c))).sum();
            if volume < 0. {
                tris.iter_mut().for_each(|t| t.swap(1, 2));
                if let Some(samples) = samples {
                    samples.turn_out();
                }
            }
        }
        Ok(tris)
    }
}

fn side(a: Flat, b: Flat, p: Flat) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

/// Where a hole's rightmost corner `m` joins the ring round it: the corner of it nearest in direction to the line that runs
/// right from `m`, which sees `m` with nothing between them (D. Eberly, "Triangulation by Ear Clipping"). The holes are
/// joined from the right, so none that is still to come reaches past `m`. The nearest corner where the ring isn't round it.
/// Three corners with less than `least` between them are in line.
fn joint(ring: &[Flat], m: Flat, least: f64) -> Option<usize> {
    let n = ring.len();
    let around = |k: usize| (ring[(k + n - 1) % n], ring[k], ring[(k + 1) % n]);
    // The nearest edge to the right with the face on this side of it.
    let hit = (0..n)
        .map(|k| (ring[k], ring[(k + 1) % n]))
        .filter(|(p, q)| p[1] <= m[1] && m[1] <= q[1] && p[1] < q[1])
        .map(|(p, q)| (p[0] + (q[0] - p[0]) * ((m[1] - p[1]) / (q[1] - p[1])), if p[0] > q[0] { p } else { q }))
        .filter(|(x, _)| *x >= m[0])
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let Some((x, far)) = hit else {
        let from = |p: Flat| (p[0] - m[0]).hypot(p[1] - m[1]);
        return (0..n).min_by(|a, b| from(ring[*a]).total_cmp(&from(ring[*b])));
    };
    // What stands between is a corner in the triangle of `m`, that point and the edge's far end.
    let (up, down) = if far[1] > m[1] { (far, [x, m[1]]) } else { ([x, m[1]], far) };
    let between = |p: Flat| p[0] <= far[0] && [(m, down), (down, up), (up, m)].iter().all(|(a, b)| side(*a, *b, p) >= -least);
    // Where the ring touches itself, the corner with `m` on the face's side of it.
    let sees = |k: usize| {
        let (a, b, c) = around(k);
        let over = |least: f64| {
            let (into, out) = (side(a, b, m) > least, side(b, c, m) > least);
            if side(a, b, c) > 0. { into && out } else { into || out }
        };
        u8::from(over(-least)) + u8::from(over(least))
    };
    let off = |k: usize| (ring[k][0] - m[0], (ring[k][1] - m[1]).abs());
    (0..n).filter(|k| (ring[*k] == far || between(ring[*k])) && sees(*k) > 0).reduce(|best, k| {
        let ((x, y), (u, v)) = (off(best), off(k));
        let turn = v * x - y * u;
        let nearer = if turn.abs() > least { turn < 0. } else { u < x || u == x && sees(k) > sees(best) };
        if nearer { k } else { best }
    })
}

/// The corner to cut off a ring next, from `from` on: one that turns in with no other corner in its triangle or on the line
/// that closes it; failing that one with none inside; failing that one the ring runs straight or back on itself through.
fn ear(ring: &[Flat], from: usize, least: f64) -> Option<usize> {
    let n = ring.len();
    let around = |k: usize| (ring[(k + n - 1) % n], ring[k], ring[(k + 1) % n]);
    let clear = |k: usize, on: f64| {
        let (a, b, c) = around(k);
        side(a, b, c) > least
            && ring
                .iter()
                .filter(|p| **p != a && **p != b && **p != c)
                .all(|p| side(a, b, *p) <= least || side(b, c, *p) <= least || side(c, a, *p) <= on)
    };
    let order = || (from..n).chain(0..from.min(n));
    let flat = |k: &usize| {
        let (a, b, c) = around(*k);
        side(a, b, c).abs() <= least
    };
    order().find(|k| clear(*k, -least)).or_else(|| order().find(|k| clear(*k, least))).or_else(|| order().find(flat))
}

/// A face with its holes as triangles, each edge of it on one of them, so that faces that share their edges stay closed.
pub fn face_triangles(rings: &[Vec<u32>], at: &[P3]) -> Vec<[u32; 3]> {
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
    let mut plan: Vec<Flat> = ring.iter().map(|i| flat(*i)).collect();
    let reach = plan.iter().flat_map(|p| [(p[0] - plan[0][0]).abs(), (p[1] - plan[0][1]).abs()]).fold(0., f64::max);
    // Less than this is no area: a line's own rounding.
    let least = reach * reach * 1e-12;
    // Each hole with its rightmost corner, the rightmost hole first.
    let mut holes: Vec<(Flat, usize, &Vec<u32>)> = holes
        .iter()
        .filter_map(|hole| {
            let at = |k: &usize| flat(hole[*k]);
            let first = (0..hole.len()).max_by(|a, b| at(a)[0].total_cmp(&at(b)[0]).then(at(b)[1].total_cmp(&at(a)[1])))?;
            Some((at(&first), first, hole))
        })
        .collect();
    holes.sort_by(|(a, ..), (b, ..)| b[0].total_cmp(&a[0]).then(a[1].total_cmp(&b[1])));
    for (m, j, hole) in holes {
        let Some(i) = joint(&plan, m, least) else { continue };
        let way: Vec<u32> = hole[j..].iter().chain(&hole[..=j]).chain([&ring[i]]).copied().collect();
        plan.splice(i + 1..i + 1, way.iter().map(|k| flat(*k)).collect::<Vec<_>>());
        ring.splice(i + 1..i + 1, way);
    }
    let mut tris = Vec::with_capacity(ring.len());
    let mut next = 0;
    while ring.len() > 3 {
        let n = ring.len();
        let Some(i) = ear(&plan, next, least) else { break };
        tris.push([ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]]);
        ring.remove(i);
        plan.remove(i);
        next = i;
    }
    // What is left is a triangle, or an outline the parameters cross over itself: a fan keeps every edge.
    tris.extend((1..ring.len().saturating_sub(1)).map(|k| [ring[0], ring[k], ring[k + 1]]));
    tris
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom;
    use serde_json::json;
    use std::f64::consts::PI;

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
        let points =
            [ring("Width/2", json!(0)), ring("Width/4", json!(0)), ring("Width/2", json!("Height")), ring("Width/4", json!("Height"))];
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

    /// The area of a face's triangles, each taken for itself: more than the face has where two of them overlap.
    fn covered(rings: &[Vec<P2>]) -> (f64, usize) {
        let at: Vec<P3> = rings.iter().flatten().map(|p| [p.0, p.1, 0.]).collect();
        let mut from = 0;
        let ids: Vec<Vec<u32>> = rings
            .iter()
            .map(|r| {
                from += r.len() as u32;
                (from - r.len() as u32..from).collect()
            })
            .collect();
        let tris = face_triangles(&ids, &at);
        let edges: BTreeSet<(u32, u32)> = tris.iter().flat_map(|&[a, b, c]| [(a, b), (b, c), (c, a)]).collect();
        for ring in &ids {
            for (k, a) in ring.iter().enumerate() {
                assert!(edges.contains(&(*a, ring[(k + 1) % ring.len()])), "an edge of it is on no triangle");
            }
        }
        let twice =
            |[a, b, c]: [u32; 3]| cross(add(at[b as usize], mul(at[a as usize], -1.)), add(at[c as usize], mul(at[a as usize], -1.)))[2];
        (tris.iter().map(|t| twice(*t).abs() / 2.).sum(), tris.len())
    }

    #[test]
    fn the_triangles_of_a_lattice_never_overlap() {
        let hole = |x: f64, y: f64, w: f64, h: f64| vec![P2(x, y), P2(x, y + h), P2(x + w, y + h), P2(x + w, y)];
        // Panes in line, narrow bars between them, and a tall one beside every row.
        // In line but for the rounding of where they stand.
        for (columns, rows, off) in [(1, 9, 0.), (5, 4, 0.), (11, 2, 0.), (2, 11, 0.), (5, 4, 3e-13), (5, 4, -3e-13), (7, 5, 1e-11)] {
            let (wide, high) = (columns as f64 * 600. + 40., rows as f64 * 450. + 40.);
            let mut rings = vec![vec![P2(0., 0.), P2(wide + 300., 0.), P2(wide + 300., high), P2(0., high)]];
            for i in 0..columns {
                for j in 0..rows {
                    let slip = off * ((i * 7 + j * 3) % 5) as f64;
                    rings.push(hole(40. + 600. * i as f64 + slip, 40. + 450. * j as f64 - slip, 560., 410. + slip));
                }
            }
            rings.push(hole(wide + 20., 20., 240., high - 40.));
            let whole: f64 = rings.iter().map(|r| geom::area(r)).sum();
            let (area, count) = covered(&rings);
            assert!((area - whole).abs() < 1e-3, "{columns} by {rows}, {off} off: {area} of {whole}");
            assert_eq!(count, rings.iter().map(Vec::len).sum::<usize>() + 2 * (rings.len() - 1) - 2);
        }
        // Round holes one beside another, turned a little so nothing is in line.
        let turned = |p: P2| P2(p.0 * 0.96 - p.1 * 0.28, p.0 * 0.28 + p.1 * 0.96);
        let mut rings = vec![[P2(0., 0.), P2(4000., 0.), P2(4000., 3000.), P2(0., 3000.)].map(turned).to_vec()];
        for k in 0..12 {
            let middle = P2(500. + 1000. * f64::from(k % 4), 500. + 1000. * f64::from(k / 4));
            rings.push((0..24).map(|i| -f64::from(i) * PI / 12.).map(|a| turned(middle + P2(a.cos(), a.sin()) * 490.)).collect());
        }
        let whole: f64 = rings.iter().map(|r| geom::area(r)).sum();
        let (area, _) = covered(&rings);
        assert!((area - whole).abs() < 1e-3, "{area} of {whole}");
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
