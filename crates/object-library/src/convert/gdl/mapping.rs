//! Object-space texture axes belong to a whole body. Negative indices name auxiliary vertices.
use super::*;

pub(super) fn count(b: &Builder) -> usize {
    b.data["forms"].as_array().map_or(0, Vec::len)
}

/// The projection may follow the compound that it decorates. Never let a macro reach a form of its caller.
pub(super) fn attach(b: &mut Builder, first: usize, mapping: &Value) -> Result<()> {
    let forms = b.data["forms"].as_array_mut().ok_or("missing body")?;
    let forms = forms.get_mut(first..).ok_or("missing body")?;
    let size = mapping.to_string().len() + 16;
    let added = size.saturating_mul(forms.len());
    if b.size.saturating_add(added) > MAX_DEFINITION {
        return Err("texture definition limit".into());
    }
    if let Some(guard) = b.guard.as_deref()
        && forms.iter().any(|f| f["visible"].as_str() != Some(guard))
    {
        return Err("a conditional mapping of a preceding body".into());
    }
    for form in forms {
        if form["void"] != true {
            form["texture_map"] = mapping.clone();
        }
    }
    b.size += added;
    Ok(())
}

pub(super) fn projection(
    b: &Builder,
    frame: &Frame,
    op: &str,
    args: &[String],
    vertex: impl Fn(&str) -> Result<(Frame, [String; 3])>,
) -> Result<Option<Value>> {
    let [method, rest @ ..] = args else { return Err("missing wrapping method".into()) };
    // An unsupported mapping must never make a geometry parameter structural.
    let fixed = |v: &str| {
        number(v)
            .ok()
            .or_else(|| settled(&b.shared, &b.guard, v))
            .filter(|n| n.fract() == 0. && (0.0..=f64::from(u32::MAX)).contains(n))
            .map(|n| n as u32)
    };
    let method = fixed(method).ok_or("dynamic wrapping method")?;
    let (method, flags, rest) = if op == "coor" {
        if method & !(0xff | 256 | 1024 | 2048 | 4096) != 0 {
            return Err("unknown wrapping flags".into());
        }
        // The 256 bit concerns the fill's origin. The texture's axes are given by the four vertices.
        (method & 0xff, (method >> 8) & 28, rest)
    } else {
        let [flags, rest @ ..] = rest else { return Err("missing wrapping flags".into()) };
        (method, fixed(flags).ok_or("dynamic wrapping flags")?, rest)
    };
    if flags & !252 != 0 {
        return Err("unknown wrapping flags".into());
    }
    let mode = match method {
        // Explicit coordinates are attached when all the vertices of the body are known.
        0 => return Ok(None),
        1 => "planar_box",
        2 => "box",
        3 => "cylinder",
        4 => "sphere",
        5 => "capped",
        6 => "plane",
        _ => return Err(format!("unsupported wrapping method {method}")),
    };
    let axes = if op == "coor{3}" && rest.len() == 12 {
        rest.as_chunks::<3>().0.iter().map(|[x, y, z]| (frame.clone(), [mm(x), mm(y), mm(z)])).collect::<Vec<_>>()
    } else if op != "coor{3}" && rest.len() == 4 {
        rest.iter().map(|s| vertex(s)).collect::<Result<Vec<_>>>()?
    } else {
        return Err("expected four texture points".into());
    };
    let together = axes.iter().all(|(f, _)| *f == axes[0].0);
    let mut points = Vec::with_capacity(4);
    for (f, p) in &axes {
        let p = if together {
            p.clone()
        } else if f.transforms.is_empty() {
            f.point(&p[0], &p[1], &p[2])
        } else {
            return Err("texture vertices in different moving frames".into());
        };
        let [x, y, z] = p.map(|x| b.shared.keep(x));
        points.push([x?, y?, z?]);
    }
    if points[1..].contains(&points[0]) {
        return Err("zero length texture axis".into());
    }
    let mut map = json!({"projection":mode,"points":points});
    if flags & 224 != 0 {
        map["align"] = json!([32_u32, 64, 128].map(|bit| flags & bit != 0));
    }
    if together {
        axes[0].0.hold(&mut map)?;
    }
    Ok(Some(map))
}

fn pair(p: &[String; 2]) -> [Value; 2] {
    p.each_ref().map(|s| number(s).map_or_else(|_| json!(s), |v| json!(v)))
}

/// Keep one geometric corner at a seam, with separate texture coordinates
/// for its occurrences in the face rings. Do not retain helper vertices.
pub(super) fn by_corner<'a>(
    at: &[u32],
    rings: &[Vec<Vec<usize>>],
    sample: impl Fn(usize, usize, usize) -> Option<&'a [String; 2]>,
) -> Option<Value> {
    let mut keys = BTreeMap::new();
    let mut pairs = Vec::new();
    let mut indices = Vec::new();
    for (n, face) in rings.iter().enumerate() {
        let mut i = 0;
        let mut corners = Vec::with_capacity(face.len());
        for ring in face {
            let mut row = Vec::with_capacity(ring.len());
            for &v in ring {
                row.push((at[v], sample(n, i, v)?));
                i += 1;
            }
            // A collapsed edge cannot carry a change of UV within a single corner.
            for (a, b) in row.iter().zip(row.iter().cycle().skip(1)) {
                if a.0 == b.0 && a.1 != b.1 {
                    return None;
                }
            }
            corners.push(row);
        }
        let Some(face) = reckon::Body::face_rings(corners, |v| v.0) else { continue };
        for (_, uv) in face.into_iter().flatten() {
            let key = keys.entry(uv).or_insert_with(|| {
                pairs.push(pair(uv));
                pairs.len() - 1
            });
            if pairs.len() > reckon::Body::CORNERS {
                return None;
            }
            indices.push(*key);
        }
    }
    (!indices.is_empty()).then(|| json!({"uv":pairs, "corner_indices":indices}))
}

/// Most meshes need only a single UV pair for each geometric vertex.
pub(super) fn vertices(uv: &[[String; 2]], at: &[u32], count: usize, rings: &[Vec<Vec<usize>>]) -> Option<Value> {
    if uv.is_empty() || uv.len() != at.len() {
        return None;
    }
    let mut corners: Vec<Option<&[String; 2]>> = vec![None; count];
    for &vertex in rings.iter().flatten().flatten() {
        let slot = corners.get_mut(at[vertex] as usize)?;
        if slot.is_some_and(|previous| previous != &uv[vertex]) {
            return by_corner(at, rings, |_, _, i| uv.get(i));
        }
        *slot = Some(&uv[vertex]);
    }
    // Auxiliary axes may coincide with real corners. A helper's coordinates never override a face.
    for (&i, pair) in at.iter().zip(uv) {
        corners.get_mut(i as usize)?.get_or_insert(pair);
    }
    let pairs = corners.into_iter().flatten().map(pair).collect::<Vec<_>>();
    (pairs.len() == count).then(|| json!({"uv":pairs}))
}
