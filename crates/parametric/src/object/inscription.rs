//! Model lettering. Triangulate each connected range of ink once. A glyph's
//! contours have non-zero winding, including counters. Different glyphs,
//! strokes and underlines are inked together even where they overlap.
use super::*;
use crate::{geom, triangulation};

type Edge = (P2, P2);

struct Ink {
    rings: Vec<Vec<P2>>,
    lo: P2,
    hi: P2,
}

impl Ink {
    fn new(rings: Vec<Vec<P2>>) -> Result<Self, String> {
        let mut lo = P2(f64::INFINITY, f64::INFINITY);
        let mut hi = P2(f64::NEG_INFINITY, f64::NEG_INFINITY);
        for &P2(x, y) in rings.iter().flatten() {
            if !x.is_finite() || !y.is_finite() {
                return Err("invalid letter outline".into());
            }
            lo = P2(lo.0.min(x), lo.1.min(y));
            hi = P2(hi.0.max(x), hi.1.max(y));
        }
        Ok(Self { rings, lo, hi })
    }
}

/// A stroke is a ribbon. Keep the two contours of a closed stroke separate
/// so the counter stays open. Bevel sharp turns instead of growing spikes.
fn ribbon(mut path: Vec<P2>, width: f64) -> Vec<Vec<P2>> {
    path.dedup();
    if path.len() < 2 || width <= 0. {
        return Vec::new();
    }
    let closed = path.len() > 2 && path.first() == path.last();
    if closed {
        path.pop();
    }
    let n = path.len();
    let side = |r: f64| {
        let mut edge = Vec::new();
        for (i, &p) in path.iter().enumerate() {
            let before = (p - path[(i + n - 1) % n]).unit().perp();
            let after = (path[(i + 1) % n] - p).unit().perp();
            let join = 1. + before.dot(after);
            if i == 0 && !closed {
                edge.push(p + after * r);
            } else if i + 1 == n && !closed {
                edge.push(p + before * r);
            } else if join > 0.25 {
                edge.push(p + (before + after) * (r / join));
            } else {
                edge.extend([p + before * r, p + after * r]);
            }
        }
        edge
    };
    let mut left = side(0.5 * width);
    let mut right = side(-0.5 * width);
    right.reverse();
    if closed {
        vec![left, right]
    } else {
        left.extend(right);
        vec![left]
    }
}

fn inside(p: P2, edges: &[Edge]) -> bool {
    let mut winding = 0;
    for &(a, b) in edges {
        if a.1 <= p.1 && p.1 < b.1 && (b - a).cross(p - a) > 0. {
            winding += 1;
        } else if b.1 <= p.1 && p.1 < a.1 && (b - a).cross(p - a) < 0. {
            winding -= 1;
        }
    }
    winding != 0
}

struct Relief {
    at: P2,
    angle: f64,
    low: f64,
    high: f64,
    tris: Vec<[P3; 3]>,
    work: usize,
}

impl Relief {
    fn push(&mut self, face: [P3; 3]) -> Result<(), String> {
        if self.tris.len() >= MAX_TRIANGLES {
            return Err(format!("lettering exceeds {MAX_TRIANGLES} triangles"));
        }
        self.tris.push(face);
        Ok(())
    }

    fn charge(&mut self, count: usize) -> Result<(), String> {
        self.work = self.work.checked_sub(count).ok_or("letter outlines too complex to triangulate")?;
        Ok(())
    }

    fn add(&mut self, group: &[Ink]) -> Result<(), String> {
        let (lo, hi) = group.iter().fold((group[0].lo, group[0].hi), |(a, b), ink| {
            (P2(a.0.min(ink.lo.0), a.1.min(ink.lo.1)), P2(b.0.max(ink.hi.0), b.1.max(ink.hi.1)))
        });
        let width = (hi.0 - lo.0).max(hi.1 - lo.1);
        if width <= 0. {
            return Ok(());
        }
        // The constrained triangulator works at building tolerances. Put the
        // glyphs in its working range regardless of their actual point size.
        let range = triangulation::MAX_ACROSS * 0.5;
        let scale = range / width;
        let bounds =
            [P2(-range * 0.2, -range * 0.2), P2(range * 1.2, -range * 0.2), P2(range * 1.2, range * 1.2), P2(-range * 0.2, range * 1.2)];
        let mut edges = Vec::new();
        let mut layers = Vec::new();
        for ink in group {
            let start = edges.len();
            for ring in &ink.rings {
                for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                    if a != b {
                        edges.push(((a - lo) * scale, (b - lo) * scale));
                    }
                }
            }
            layers.push(start..edges.len());
        }
        if edges.is_empty() {
            return Ok(());
        }
        let limit = triangulation::MAX_CORNERS;
        if bounds.len() + edges.len() * 2 > limit {
            return Err("too many letter outline edges".into());
        }
        self.charge(edges.len().saturating_mul(edges.len()))?;
        let mut cuts = Vec::new();
        for (i, &(a, b)) in edges.iter().enumerate() {
            for &(c, d) in &edges[..i] {
                if let Some(t) = geom::crossing(a, b, c, d) {
                    if bounds.len() + edges.len() * 2 + cuts.len() >= limit {
                        return Err("too many letter outline intersections".into());
                    }
                    cuts.push(a + (b - a) * t);
                }
            }
        }
        self.charge(cuts.len().saturating_mul(edges.len()))?;
        let mesh = triangulation::constrained(&bounds, &[], &cuts, &edges)?;
        self.charge(mesh.triangles.len().saturating_mul(edges.len()))?;
        let (s, c) = self.angle.to_radians().sin_cos();
        let points = mesh
            .points
            .iter()
            .map(|&p| {
                let P2(x, y) = lo + p * (1. / scale);
                self.at + P2(c * x - s * y, s * x + c * y)
            })
            .collect::<Vec<_>>();
        let point = |index: usize, z: f64| [points[index].0, points[index].1, z];
        let (low, high) = (self.low, self.high);
        let mut sides = BTreeSet::new();
        for [a, b, c] in mesh.triangles {
            let p = (mesh.points[a] + mesh.points[b] + mesh.points[c]) * (1. / 3.);
            if !layers.iter().any(|r| inside(p, &edges[r.clone()])) {
                continue;
            }
            self.push([point(a, high), point(b, high), point(c, high)])?;
            if low == high {
                continue;
            }
            self.push([point(c, low), point(b, low), point(a, low)])?;
            for (i, j) in [(a, b), (b, c), (c, a)] {
                if !sides.remove(&(j, i)) {
                    sides.insert((i, j));
                }
            }
        }
        // Only exposed cap edges have sides. The counter edges then wind
        // opposite to the outer perimeter without a separate nesting rule.
        for (a, b) in sides {
            self.push([point(a, low), point(b, low), point(b, high)])?;
            self.push([point(a, low), point(b, high), point(a, high)])?;
        }
        Ok(())
    }
}

pub(super) fn triangles(object: &ObjectDefinition, mark: &Mark, from: f64, to: f64) -> Result<Vec<[P3; 3]>, String> {
    let Mark::Label { at, layout, .. } = mark else { return Err("expected a text label".into()) };
    let (_, shaped, along, down) = label_layout::shaped_label(&object.text_types, mark).ok_or("missing text style")?;
    let mut budget = MAX_TRIANGLES;
    for glyph in shaped.lines.iter().flat_map(|l| &l.chars) {
        for ring in glyph.shape.fill.iter().chain(&glyph.shape.strokes) {
            budget = budget.checked_sub(ring.len()).ok_or("too many letter outline points")?;
        }
    }
    let drawn = shaped.drawn();
    let local = |(x, y): (f32, f32)| P2(f64::from(x) - along, down - f64::from(y));
    let mut inks = Vec::new();
    for glyph in drawn.fill {
        inks.push(Ink::new(glyph.into_iter().map(|r| r.into_iter().map(local).collect()).collect())?);
    }
    for (stroke, width) in drawn.strokes {
        let rings = ribbon(stroke.into_iter().map(local).collect(), f64::from(width));
        if !rings.is_empty() {
            inks.push(Ink::new(rings)?);
        }
    }
    for ((x, y), (x1, y1)) in drawn.underlines {
        let rings = ribbon(vec![P2(x - along, down - y), P2(x1 - along, down - y1)], f64::from(drawn.underline_width));
        if !rings.is_empty() {
            inks.push(Ink::new(rings)?);
        }
    }
    let mut solid = Relief {
        at: *at,
        angle: layout.angle.unwrap_or_default(),
        low: from.min(to),
        high: from.max(to),
        tris: Vec::new(),
        // Bound pairwise intersection and winding work separately from the result.
        work: MAX_BUILT * 64,
    };
    inks.sort_by(|a, b| a.lo.0.total_cmp(&b.lo.0));
    let mut left = inks.as_slice();
    while let Some(first) = left.first() {
        let (mut width, mut n) = (first.hi.0, 1);
        while n < left.len() && left[n].lo.0 <= width {
            width = width.max(left[n].hi.0);
            n += 1;
        }
        solid.add(&left[..n])?;
        left = &left[n..];
    }
    if solid.tris.iter().flatten().flatten().any(|x| !x.is_finite() || x.abs() > MAX_COORD) {
        return Err("letter outline outside the model".into());
    }
    Ok(solid.tris)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn signed_volume(faces: &[[P3; 3]]) -> f64 {
        faces.iter().map(|&[a, b, c]| dot(a, cross(b, c)) / 6.).sum()
    }

    fn closed(faces: &[[P3; 3]]) {
        let mut edges = BTreeMap::new();
        for &[a, b, c] in faces {
            for (p, q) in [(a, b), (b, c), (c, a)] {
                *edges.entry((p.map(f64::to_bits), q.map(f64::to_bits))).or_insert(0) += 1;
            }
        }
        for (&(a, b), &n) in &edges {
            assert_ne!(a, b);
            assert_eq!(n, 1);
            assert_eq!(edges.get(&(b, a)), Some(&1));
        }
    }

    #[test]
    fn part_solid_text_counters_and_overlapping_strokes_have_only_exposed_sides() {
        let outer = vec![P2(0., 0.), P2(10., 0.), P2(10., 10.), P2(0., 10.)];
        let hole = vec![P2(2., 2.), P2(2., 8.), P2(8., 8.), P2(8., 2.)];
        let ring = Ink::new(vec![outer, hole]).unwrap();
        let bar = Ink::new(ribbon(vec![P2(-1., 5.), P2(11., 5.)], 2.)).unwrap();
        let mut solid = Relief { at: P2(17., -32.), angle: 90., low: -4., high: -1., tris: vec![], work: MAX_BUILT };
        solid.add(&[ring, bar]).unwrap();
        closed(&solid.tris);
        // 100 minus the 6 x 6 counter, plus the 6 x 2 bridge and two exposed 1 x 2 ends.
        assert!((signed_volume(&solid.tris) - (100. - 36. + 12. + 4.) * 3.).abs() < 1e-8);
    }

    fn sign() -> ObjectDefinition {
        serde_json::from_value(json!({
            "parameters":[
                {"name":"Caption","kind":"text","value":"O","instance":true},
                {"name":"Depth","kind":"length","value":2,"instance":true},
                {"name":"Rise","kind":"length","value":50,"instance":true}
            ],
            "types":{"T":{}},
            "text_types":{"Title":{"font":crate::text::SANS,"size":3}},
            "forms":[{"inscription":{"at":[0,0],"height":"Rise","size_mode":"model","text_type":"Title",
                "value":"{Caption}","align":"center","valign":"middle","overrides":{"hide_empty":true}},
                "to":"Depth","allow_surface":true,"transforms":[{"scale":{"axis":[1,0,0],"origin":[0,0,0],"by":-1}}]}]
        }))
        .unwrap()
    }

    #[test]
    fn part_solid_text_survives_rename_reopening_reflection_and_dimension_edits() {
        let mut object = sign();
        object.rename_parameter("Caption", "TitleText");
        object.rename_parameter("Rise", "Capital");
        object.rename_parameter("Depth", "Relief");
        let object: ObjectDefinition = serde_json::from_slice(&serde_json::to_vec(&object).unwrap()).unwrap();
        object.check(&|_| true).unwrap();
        let inscribe = |text, cap, depth| {
            let inputs =
                BTreeMap::from([("TitleText".into(), json!(text)), ("Capital".into(), json!(cap)), ("Relief".into(), json!(depth))]);
            object.pieces(&object.values("T", &inputs).unwrap()).unwrap()
        };
        let single = inscribe("O", 50., 2.);
        let more = inscribe("OO", 100., 4.);
        assert_eq!((single.len(), more.len()), (1, 1));
        let v = signed_volume(&single[0].tris);
        assert!(v > 0.);
        closed(&single[0].tris);
        // Twice the letters, twice their size on both axes and twice the thickness.
        assert!((signed_volume(&more[0].tris) / v - 16.).abs() < 0.001);
        assert_eq!(more[0].top, 4.);
        assert!(inscribe("", 10., 1.).is_empty());
    }

    #[test]
    fn part_solid_text_flat_letters_are_surfaces_even_without_a_system_font() {
        let mut object = sign();
        object.text_types.get_mut("Title").unwrap().font = "Unavailable inscription test font".into();
        object.forms[0].to = Expr::Number(0.);
        let v = object.values("T", &BTreeMap::new()).unwrap();
        let flat = object.pieces(&v).unwrap();
        assert_eq!(flat.len(), 1);
        assert!(flat[0].surface);
        assert!(!flat[0].tris.is_empty());
        assert_eq!((flat[0].top, flat[0].bottom), (0., 0.));
        object.forms[0].allow_surface = false;
        assert!(object.pieces(&v).is_err());
    }

    #[test]
    fn part_solid_text_rejects_mixed_geometry_and_missing_types_even_when_hidden() {
        let mut object = sign();
        object.forms[0].visible = Some(Expr::Number(0.));
        object.forms[0].mesh = Arc::new(vec![[[0.; 3]; 3]]);
        assert!(object.check(&|_| true).is_err());
        object.forms[0].mesh = Arc::default();
        object.text_types.clear();
        assert!(object.check(&|_| true).is_err());
    }
}
