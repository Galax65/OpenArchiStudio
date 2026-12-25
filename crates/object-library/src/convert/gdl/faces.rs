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
            } else if own.transforms.is_empty() {
                own.point(&p[0], &p[1], &p[2])
            } else {
                return Err("points of a body in turning axes".into());
            };
            let [x, y, z] = p.map(|x| b.shared.keep(known(b, &x)));
            at.push(body.corner(&[x?, y?, z?])?);
        }
        if !together {
            frame = Frame::default();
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
