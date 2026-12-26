//! Bodies given face by face: VERT, EDGE, PGON and BODY, and the lone faces of PLANE_ and POLY_.
use super::*;
use reckon::{Body, P3, known};

/// What has been described since the last body. Indices start again after each one.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Faces {
    points: Vec<(Frame, [String; 3])>,
    edges: Vec<[usize; 2]>,
    /// Each face's outline, then its holes, by point.
    rings: Vec<Vec<Vec<usize>>>,
}

fn index(raw: &str) -> Result<i32> {
    raw.parse().map_err(|_| "dynamic face index".into())
}

/// The point or edge an index counted from one names.
fn place(raw: i32, len: usize) -> Result<usize> {
    usize::try_from(raw).ok().and_then(|n| n.checked_sub(1)).filter(|n| *n < len).ok_or_else(|| "missing point or edge of a face".into())
}

fn coordinate(shared: &Shared, test: &str, a: &str, c: &str) -> Result<String> {
    if a == c {
        return Ok(a.to_owned());
    }
    let a = shared.keep(a.to_owned())?;
    let c = shared.keep(c.to_owned())?;
    shared.keep(format!("if({test},{a},{c})"))
}

/// Keep the common placement of the body. An extra step in just one
/// branch has no effect in the other, including at a pivot that would
/// be undefined there. The native form still checks every active step.
fn placement(b: &mut Builder, test: &str, mut yes: Vec<Value>, no: Vec<Value>) -> Result<Vec<Value>> {
    let shared = yes.iter().zip(&no).take_while(|(a, c)| a == c).count();
    if yes.len() + no.len() - shared > 32 {
        return Err("transform limit".into());
    }
    let left = yes.split_off(shared);
    for (on, mut step) in left.into_iter().map(|s| (true, s)).chain(no.into_iter().skip(shared).map(|s| (false, s))) {
        b.step()?;
        let (kind, amount, idle) = if step.get("turn").is_some() {
            ("turn", "degrees", "0")
        } else if step.get("scale").is_some() {
            ("scale", "by", "1")
        } else {
            return Err("conditional face transform".into());
        };
        let gate = |value: &mut Value, idle: &str| -> Result<()> {
            let active = value.as_str().ok_or("conditional face transform")?;
            let (a, c) = if on { (active, idle) } else { (idle, active) };
            *value = json!(coordinate(&b.shared, test, a, c)?);
            Ok(())
        };
        gate(&mut step[kind][amount], idle)?;
        for at in step[kind]["origin"].as_array_mut().ok_or("conditional face transform")? {
            gate(at, "0")?;
        }
        yes.push(step);
    }
    Ok(yes)
}

impl Faces {
    pub(super) fn is_empty(&self) -> bool {
        self.points.is_empty() && self.edges.is_empty() && self.rings.is_empty()
    }

    pub(super) fn point(&mut self, frame: &Frame, at: &[String]) -> Result<()> {
        let [x, y, z, ..] = at else { return Err("invalid vertex".into()) };
        if self.points.len() >= Body::CORNERS {
            return Err("body limit".into());
        }
        self.points.push((frame.clone(), [mm(x), mm(y), mm(z)]));
        Ok(())
    }

    /// Only the new vertex depends on the active axes. Keep the preceding
    /// body out of the copies made for the alternative paths.
    pub(super) fn append_vertex(&mut self, mut vertex: Self) -> Result<()> {
        if vertex.points.len() != 1 || !vertex.edges.is_empty() || !vertex.rings.is_empty() {
            return Err("conditional face".into());
        }
        if self.points.len() >= Body::CORNERS {
            return Err("body limit".into());
        }
        self.points.append(&mut vertex.points);
        Ok(())
    }

    /// One set of indexed faces, with the position of each vertex selected
    /// by the original condition. Never infer correspondence by proximity.
    pub(super) fn join(mut self, b: &mut Builder, test: &str, other: Self, mismatch: &str) -> Result<Self> {
        if self.points.len() != other.points.len() || self.edges != other.edges || self.rings != other.rings {
            return Err(mismatch.to_owned());
        }
        if self == other {
            return Ok(self);
        }
        if let Some(shape) = &b.shape {
            shape.record(b, test);
            return Err(mismatch.to_owned());
        }
        let test = b.shared.keep(test.to_owned())?;
        for ((frame, point), (mut alternate, mut q)) in self.points.iter_mut().zip(other.points) {
            if *frame == alternate && *point == q {
                continue;
            }
            b.step()?;
            let steps = placement(b, &test, std::mem::take(&mut frame.transforms), std::mem::take(&mut alternate.transforms))?;
            if let Some(mut moved) = frame.or_moved(&test, &alternate) {
                moved.share(&b.shared)?;
                *frame = moved;
            } else {
                // Different fixed bases: express both points in the same axes
                // before the outer rotations and stretches are applied.
                *point = frame.point(&point[0], &point[1], &point[2]);
                q = alternate.point(&q[0], &q[1], &q[2]);
                *frame = Frame::default();
            }
            frame.transforms = steps;
            for (p, other) in point.iter_mut().zip(q) {
                *p = coordinate(&b.shared, &test, p, &other)?;
            }
        }
        Ok(self)
    }

    pub(super) fn edge(&mut self, args: &[String]) -> Result<()> {
        let [from, to, ..] = args else { return Err("invalid edge".into()) };
        if self.edges.len() >= 2 * Body::CORNERS {
            return Err("body limit".into());
        }
        let count = self.points.len();
        self.edges.push([place(index(from)?, count)?, place(index(to)?, count)?]);
        Ok(())
    }

    /// A face by its edges. One taken backwards is negative, and a zero starts a hole.
    pub(super) fn face(&mut self, edges: &[String]) -> Result<()> {
        if self.rings.len() >= Body::CORNERS {
            return Err("body limit".into());
        }
        let edges = edges.iter().map(|e| index(e)).collect::<Result<Vec<_>>>()?;
        let mut rings = Vec::new();
        for ring in edges.split(|e| *e == 0).filter(|ring| !ring.is_empty()) {
            let sides = ring
                .iter()
                .map(|e| {
                    let [a, b] = self.edges[place(e.checked_abs().ok_or("invalid edge index")?, self.edges.len())?];
                    Ok(if *e < 0 { [b, a] } else { [a, b] })
                })
                .collect::<Result<Vec<_>>>()?;
            if (0..sides.len()).any(|i| sides[i][1] != sides[(i + 1) % sides.len()][0]) {
                return Err("open outline of a face".into());
            }
            rings.push(sides.iter().map(|side| side[0]).collect());
        }
        if rings.is_empty() {
            return Ok(());
        }
        self.rings.push(rings);
        Ok(())
    }

    /// Draw what has been described, in the axes its points share.
    pub(super) fn finish(&mut self, b: &mut Builder) -> Result<()> {
        let Self { points, rings, .. } = std::mem::take(self);
        let Some((frame, _)) = points.first().filter(|_| !rings.is_empty()) else { return Ok(()) };
        let mut frame = frame.clone();
        let together = points.iter().all(|(other, _)| *other == frame);
        let mut body = Body::default();
        let mut at = Vec::with_capacity(points.len());
        for (own, p) in &points {
            let p = if together {
                p.clone()
            } else if own.transforms == frame.transforms {
                own.point(&p[0], &p[1], &p[2])
            } else {
                return Err("points of a body in turning axes".into());
            };
            let [x, y, z] = p.map(|x| b.shared.keep(known(b, &x)));
            at.push(body.corner(&[x?, y?, z?])?);
        }
        if !together {
            let transforms = std::mem::take(&mut frame.transforms);
            frame = Frame::default();
            frame.transforms = transforms;
        }
        for face in &rings {
            b.step()?;
            body.face(face.iter().map(|ring| ring.iter().map(|i| at[*i]).collect::<Vec<_>>()));
        }
        body.draw(b, &frame)
    }
}

impl Context<'_> {
    /// One face through points in space, or in the axes' own plane.
    pub(super) fn plane(&mut self, b: &mut Builder, frame: &Frame, op: &str, args: &[String]) -> Result<()> {
        let (width, status) = match op {
            "plane" => (3, false),
            "plane_" => (3, true),
            _ => return Err("unsupported face".into()),
        };
        let [count, points @ ..] = args else { return Err("invalid face".into()) };
        let count = b.fixed::<usize>(count, "dynamic vertex count")?;
        let stride = width + usize::from(status);
        if !(3..=1024).contains(&count) || points.len() != count * stride {
            return Err("invalid face".into());
        }
        let mut body = Body::default();
        let mut rings: Vec<Vec<u32>> = vec![Vec::new()];
        for row in points.chunks_exact(stride) {
            let [x, y, z] = [0, 1, 2].map(|i| b.shared.keep(mm(&known(b, &row[i]))));
            let p: P3 = [x?, y?, z?];
            let corner = body.corner(&p)?;
            let ring = rings.last_mut().ok_or("invalid face")?;
            if !(status && row[width] == "-1" && ring.first() == Some(&corner)) {
                ring.push(corner);
            }
            if status && row[width] == "-1" {
                rings.push(Vec::new());
            }
        }
        body.face(rings.into_iter().filter(|ring| !ring.is_empty()));
        body.draw(b, frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternative_face_axes_refuse_different_vertex_counts_edges_or_rings() {
        let mut b = Builder::new();
        let mut original = Faces::default();
        for p in [["0", "0", "0"], ["1", "0", "0"], ["0", "1", "0"]] {
            original.point(&Frame::default(), &p.map(str::to_owned)).unwrap();
        }
        original.edges = vec![[0, 1], [1, 2], [2, 0]];
        original.rings = vec![vec![vec![0, 1, 2]]];
        let mut fewer = original.clone();
        fewer.points.pop();
        let mut reversed = original.clone();
        reversed.edges[1].reverse();
        let mut winding = original.clone();
        winding.rings[0][0].reverse();
        for other in [fewer, reversed, winding] {
            let result = original.clone().join(&mut b, "Flag", other, "conditional face");
            assert_eq!(result.err().as_deref(), Some("conditional face"));
        }
    }

    #[test]
    fn alternative_face_axes_do_not_drop_a_scale_pivot_or_exceed_the_limits() {
        let mut b = Builder::new();
        let scale = json!({"scale":{"axis":[1,0,0],"origin":["Width","0","0"],"by":"Factor"}});
        let steps = placement(&mut b, "Flag", vec![scale.clone()], vec![]).unwrap();
        assert_eq!(steps[0]["scale"]["by"], "if(Flag,Factor,1)");
        assert_eq!(steps[0]["scale"]["origin"][0], "if(Flag,Width,0)");
        let turn = json!({"turn":{"axis":[0,0,1],"origin":["0","0","0"],"degrees":"Angle"}});
        let long = placement(&mut b, "Flag", vec![scale; 17], vec![turn.clone(); 16]);
        assert_eq!(long.unwrap_err(), "transform limit");
        b.limit = b.steps;
        assert_eq!(placement(&mut b, "Flag", vec![turn], vec![]).unwrap_err(), "operation limit");
    }
}
