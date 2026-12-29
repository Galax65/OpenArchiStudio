//! A single-plane roof is clipped to its polygon. Its pivot line fixes
//! the plane even when the polygon has no edge along that line.
//! A multi-plane roof has a bearing line and pitch for each edge.
use super::{Data, Id, Result, Session, identify_checked, require, round};
use openarchistudio_core::{
    geom::{self, P2},
    model::{Element, MAX_ROOF_POINTS, MAX_SLOPE, Shape, ShapePoint},
};
use serde_json::{Value, json};

pub(super) struct Plane {
    pub(super) material_at: usize,
    pub(super) thickness: f64,
    pub(super) shape: Option<Shape>,
}

fn point(v: Data<'_>, at: usize) -> Result<P2> {
    let [x, y] = v.point(at)?;
    Ok(P2(x, y))
}

/// Coordinates include the repeated start of every ring. The end table
/// counts them cumulatively, including each closing point.
fn contours(block: Data<'_>) -> Result<Vec<Vec<P2>>> {
    require(block.short(1)? == 31, "roof polygon version")?;
    let (n, arcs, count) = (block.int(35)?, block.int(39)?, block.int(43)?);
    require((1..=MAX_ROOF_POINTS / 3).contains(&count) && (4 * count..=MAX_ROOF_POINTS + count).contains(&n), "roof contours")?;
    require(arcs == 0, "curved roof contour")?;
    let ends = 63 + 16 * n;
    require(block.int(ends)? == 0 && block.int(ends + 4 * count)? == n, "roof contour limits")?;
    let mut rings = Vec::with_capacity(count);
    let mut start = 0;
    for i in 1..=count {
        let end = block.int(ends + 4 * i)?;
        require((start + 4..=n).contains(&end), "roof contour end")?;
        let mut ring = (start..end).map(|k| point(block, 63 + 16 * k)).collect::<Result<Vec<_>>>()?;
        require(ring.pop() == ring.first().copied(), "open roof contour")?;
        // The native command coalesces points within a millimetre. Do not
        // let that renumber a gable or detach a height from its vertex.
        require(geom::ring_edges(&ring).all(|(a, b)| a.dist(b) > 1.), "short roof edge")?;
        rings.push(ring);
        start = end;
    }
    Ok(rings)
}

/// A convex footprint with an edge normal to the rise can retain the
/// native pitch control. A notch can interrupt that edge's sweep.
fn eave(boundary: &[P2], rise: P2) -> Option<usize> {
    let side = geom::area(boundary).signum();
    let mut edge = None;
    for (i, (a, b)) in geom::ring_edges(boundary).enumerate() {
        let inward = (b - a).unit().perp() * side;
        if boundary.iter().any(|&q| (q - a).dot(inward) < -0.001) {
            return None;
        }
        if inward.dist(rise) < 1e-8 && edge.replace(i).is_some() {
            return None;
        }
    }
    edge
}

fn start(v: Data<'_>) -> Result<usize> {
    let len = v.int(122)?;
    require(len <= 65536, "roof id length")?;
    Ok(126 + 2 * len)
}

// A disabled override retains its last surface index. Leave that face
// unpainted so subsequent edits to the construction still reach it.
fn surfaces(v: Data<'_>, at: usize) -> Result<Vec<(&'static str, usize)>> {
    let mut finishes = Vec::new();
    for (face, field) in [("top", at + 14), ("bottom", at + 23)] {
        if v.byte(field - 3)? == 1 {
            finishes.push((face, v.int(field)?));
        }
    }
    Ok(finishes)
}

pub(super) fn read_multi(
    v: Data<'_>,
    p: &mut Value,
    finishes: &mut Vec<(&'static str, usize)>,
    mut partial: impl FnMut(&str),
) -> Result<Plane> {
    let at = start(v)?;
    require(v.int(at + 250)? == 5 && v.int(at + 258)? == 1, "multi-roof contour")?;
    let pts = (0..5).map(|i| v.point::<2>(at + 278 + i * 16)).collect::<Result<Vec<_>>>()?;
    require(pts[0] == pts[4], "open roof contour")?;
    let common = surfaces(v, at)?;
    let mut distinct = false;
    let mut gables = Vec::new();
    let mut slopes = [0.; 4];
    let mut offsets = [0.; 4];
    let mut pitch = None;
    for (i, slope) in slopes.iter_mut().enumerate() {
        let edge = at + 486 + 712 * i;
        require(v.short(edge - 2)? == 5, "multi-roof edge block")?;
        let angle = v.number(edge)?;
        offsets[i] = v.mm(edge + 33)?;
        if (angle - 90.).abs() < 1e-6 {
            gables.push(i);
        } else {
            require(angle > 0. && angle < 90., "unsupported roof pitch")?;
            *slope = angle;
            pitch = Some(angle);
            distinct |= surfaces(v, edge)? != common;
        }
    }
    p["boundary"] = json!(pts[..4]);
    p["offset"] = json!(v.mm(at + 200)?);
    p["slope"] = json!(pitch.ok_or("missing pitched roof edge")?);
    p["slopes"] = json!(slopes);
    p["gables"] = json!(gables);
    match super::eave_loop(v, at + 511 + 712 * slopes.len(), &pts[..4], &offsets) {
        Ok(rim) => {
            p["boundary"] = json!(rim);
            p["pivot_offsets"] = json!(offsets);
        }
        Err(reason) => partial(&reason),
    }
    if distinct {
        partial("individual slope surfaces differ from the roof's top or bottom finish");
    }
    finishes.extend(common);
    Ok(Plane { material_at: at + 49, thickness: v.mm(at + 1)?, shape: None })
}

pub(super) fn read(v: Data<'_>, p: &mut Value, finishes: &mut Vec<(&'static str, usize)>) -> Result<Plane> {
    let at = start(v)?;
    let thickness = v.mm(at + 1)?;
    let offset = v.mm(at + 200)?;
    let pitch = v.number(at + 209)?;
    require(thickness > 0. && (0.0..=MAX_SLOPE).contains(&pitch), "roof thickness or pitch")?;
    let origin = point(v, at + 217)?;
    let axis = point(v, at + 233)? - origin;
    require(axis.length() > 0.001, "roof axis length")?;
    let side = match v.short(at + 249)? {
        1 => 1.,
        0xffff => -1.,
        _ => return Err("PLN: roof axis side".into()),
    };
    let rise = axis.unit().perp() * side;
    let run = |q: P2| (q - origin).dot(rise);
    let rings = contours(Data(v.bytes(at + 259, v.int(at + 255)?)?))?;
    let boundary = &rings[0];
    p["boundary"] = json!(boundary);
    p["offset"] = json!(offset);
    p["slope"] = json!(pitch);
    finishes.extend(surfaces(v, at)?);
    let mut plane = Plane { material_at: at + 49, thickness, shape: None };
    if pitch == 0. {
        p["courtyards"] = json!(rings[1..]);
    } else if let Some(i) = eave(boundary, rise) {
        p["gables"] = json!((0..boundary.len()).filter(|&j| j != i).collect::<Vec<_>>());
        p["openings"] = json!(rings[1..]);
        let d = run(boundary[i]);
        if d < -0.001 && boundary.iter().any(|&q| run(q) > 1.) {
            let mut offsets = vec![0.; boundary.len()];
            offsets[i] = -d;
            p["pivot_offsets"] = json!(offsets);
        } else {
            // A pivot outside the footprint still determines the eave height.
            p["offset"] = json!(round(offset + d * pitch.to_radians().tan()));
        }
    } else {
        // A clipped plane can end at a single low corner. Imposing a
        // slope on its opposite edge would reverse it. Give every corner
        // (including the holes) its exact height in the same plane.
        let angle = pitch.to_radians();
        let points = rings.iter().flatten().map(|&at| ShapePoint { at, z: run(at) * angle.tan(), ..Default::default() }).collect();
        plane.shape = Some(Shape { points, ..Default::default() });
        // A shaped roof measures thickness vertically, a pitched one
        // perpendicular to its plane.
        plane.thickness = round(thickness / angle.cos());
        p["slope"] = json!(0.);
        p["courtyards"] = json!(rings[1..]);
    }
    Ok(plane)
}

pub(super) fn identify_shaped(session: &mut Session, reply: &Value, id: Id, shape: Shape) -> Result<()> {
    identify_checked(session, reply, id, |m, key| {
        let Some(Element::Roof(r)) = m.elements.get_mut(key) else { return Err("PLN: missing roof".into()) };
        r.shape = shape;
        m.check_import_element(key)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{construct, identify, native_guid};

    fn word(bytes: &mut [u8], at: usize, n: usize) {
        bytes[at..at + 4].copy_from_slice(&(n as u32).to_le_bytes());
    }

    fn real(bytes: &mut [u8], at: usize, value: f64) {
        bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }

    // Two UTF-16 characters in the user id and a horizontal pivot at y = 1.5 m.
    const START: usize = 130;
    const POLYGON: usize = START + 259;

    fn record(rings: &[&[[f64; 2]]], side: i16) -> Vec<u8> {
        let n = rings.iter().map(|ring| ring.len() + 1).sum::<usize>();
        let len = 119 + 24 * n + 8 * rings.len();
        let mut b = vec![0; POLYGON + len];
        word(&mut b, 122, 2);
        b[126..130].copy_from_slice(b"R\0A\0");
        real(&mut b, START + 1, 0.2);
        real(&mut b, START + 200, 0.4);
        real(&mut b, START + 209, 45.);
        real(&mut b, START + 225, 1.5);
        real(&mut b, START + 233, 3.);
        real(&mut b, START + 241, 1.5);
        b[START + 249..START + 251].copy_from_slice(&side.to_le_bytes());
        word(&mut b, START + 255, len);
        b[POLYGON + 1] = 31;
        word(&mut b, POLYGON + 35, n);
        word(&mut b, POLYGON + 43, rings.len());
        let mut k = 0;
        for (i, ring) in rings.iter().enumerate() {
            for &[x, y] in ring.iter().chain(ring.first()) {
                real(&mut b, POLYGON + 63 + 16 * k, x);
                real(&mut b, POLYGON + 71 + 16 * k, y);
                k += 1;
            }
            word(&mut b, POLYGON + 63 + 16 * n + 4 * (i + 1), k);
        }
        b
    }

    #[test]
    fn multi_roof_reads_independent_face_overrides_after_the_variable_id() {
        let rim = START + 511 + 4 * 712;
        let mut b = vec![0; rim + 28 + 5 * 16];
        word(&mut b, 122, 2);
        b[126..START].copy_from_slice(b"Q\0Z\0");
        real(&mut b, START + 1, 0.18);
        word(&mut b, START + 49, 89);
        for at in [START + 250, rim] {
            word(&mut b, at, 5);
            word(&mut b, at + 8, 1);
            for (i, [x, y]) in [[0., 0.], [8., 0.], [8., 5.], [0., 5.], [0., 0.]].into_iter().enumerate() {
                real(&mut b, at + 28 + 16 * i, x);
                real(&mut b, at + 36 + 16 * i, y);
            }
        }
        for (i, angle) in [24., 90., 38., 90.].into_iter().enumerate() {
            let edge = START + 486 + 712 * i;
            b[edge - 2] = 5;
            real(&mut b, edge, angle);
        }
        for (top, bottom, expected) in
            [(0, 1, vec![("bottom", 409)]), (1, 0, vec![("top", 311)]), (1, 1, vec![("top", 311), ("bottom", 409)]), (0, 0, vec![])]
        {
            for at in [START, START + 486, START + 486 + 2 * 712] {
                b[at + 11] = top;
                b[at + 20] = bottom;
                word(&mut b, at + 14, 311);
                word(&mut b, at + 23, 409);
            }
            let mut finishes = Vec::new();
            let mut p = json!({});
            let roof = read_multi(Data(&b), &mut p, &mut finishes, |reason| panic!("{reason}")).unwrap();
            assert_eq!(finishes, expected);
            assert_eq!(roof.thickness, 180.);
            assert_eq!(Data(&b).int(roof.material_at).unwrap(), 89);
            assert_eq!(p["pivot_offsets"], json!([0., 0., 0., 0.]));
            assert_eq!(p["slopes"], json!([24., 0., 38., 0.]));
        }
        b[START + 486 + 11] = 1;
        let mut partial = Vec::new();
        let mut finishes = Vec::new();
        read_multi(Data(&b), &mut json!({}), &mut finishes, |reason| partial.push(reason.to_owned())).unwrap();
        assert!(finishes.is_empty());
        assert_eq!(partial.len(), 1);
    }

    #[test]
    fn single_plane_roof_keeps_the_signed_pivot_and_clipped_vertices_in_3d() {
        let rectangle = [[0., -1.], [0., 2.], [4., 2.], [4., -1.]];
        let triangle = [[2., 3.], [0., -1.], [4., -1.]];
        let hole = [[1.5, 0.], [2., 1.], [2.5, 0.]];
        for (bytes, sign) in [(record(&[&rectangle], 1), 1.), (record(&[&triangle, &hole], -1), -1.)] {
            let mut session = Session::new();
            let mut p = json!({});
            let plane = read(Data(&bytes), &mut p, &mut Vec::new()).unwrap();
            let reply = construct(&mut session, "roof", &p).unwrap();
            let source = 0xb0511d2e05ea4967a58fe83d1a31b0ed;
            if let Some(shape) = plane.shape {
                assert_eq!(shape.points.len(), 6);
                assert!((plane.thickness - 200. * 2f64.sqrt()).abs() < 0.001);
                identify_shaped(&mut session, &reply, source, shape).unwrap();
            } else {
                assert_eq!(plane.thickness, 200.);
                identify(&mut session, &reply, source).unwrap();
            }
            session.model_mut().resolve();
            crate::sync_attributes(session.model_mut());
            let m = &session.model;
            m.check().unwrap();
            let Some(Element::Roof(r)) = m.elements.get(native_guid(source)) else { panic!("missing roof") };
            if sign > 0. {
                assert_eq!(r.pivot_offsets, [0., 0., 0., 2500.]);
                assert_eq!(r.slope, 45.);
            } else {
                assert_eq!(r.courtyards.len(), 1);
                assert_eq!(r.shape.points.len(), 6);
            }
            let faces = m.roof_faces(r).unwrap();
            assert!(!faces.is_empty());
            for (_, plane) in faces {
                assert!((plane.at(P2(500., 1500.)) - m.elevation(r.level) - 400.).abs() < 0.001);
                assert!(plane.g.dist(P2(0., sign)) < 1e-8);
            }
        }
    }

    #[test]
    fn single_plane_roof_refuses_ambiguous_axes_and_broken_contours() {
        let valid = record(&[&[[0., 0.], [1., 0.], [0., 1.]]], 1);
        let bad = |b: &[u8]| read(Data(b), &mut json!({}), &mut Vec::new()).is_err();
        assert!(bad(&valid[..valid.len() - 1]));
        for field in [START + 249, POLYGON + 35, POLYGON + 63 + 4 * 16 + 4] {
            let mut b = valid.clone();
            word(&mut b, field, 0);
            assert!(bad(&b));
        }
        let mut b = valid;
        real(&mut b, POLYGON + 63 + 3 * 16, 0.5);
        assert!(bad(&b));
    }
}
