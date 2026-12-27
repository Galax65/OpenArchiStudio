//! Points and directions made of formulas. Numbers are worked out at once, so what no input moves stays a number.
use super::*;

pub(super) type P2 = [String; 2];
pub(super) type P3 = [String; 3];

/// Works formulas out, and names the results that have grown long.
#[derive(Clone, Copy)]
pub(super) struct Reckon<'a>(pub(super) &'a Shared);

pub(super) fn known(b: &Builder, raw: &str) -> String {
    if number(raw).is_ok() {
        return raw.to_owned();
    }
    settled(&b.shared, &b.guard, raw).map_or_else(|| raw.to_owned(), |x| x.to_string())
}

impl Reckon<'_> {
    /// A result that many others read.
    pub(super) fn name(self, formula: String) -> Result<String> {
        if number(&formula).is_ok() { Ok(formula) } else { self.0.named(formula, 24) }
    }

    pub(super) fn sum(self, a: &str, b: &str) -> Result<String> {
        match (number(a), number(b)) {
            (Ok(x), Ok(y)) => Ok((x + y).to_string()),
            (Ok(0.), _) => Ok(b.to_owned()),
            (_, Ok(0.)) => Ok(a.to_owned()),
            _ => self.0.keep(add(a, b)),
        }
    }

    pub(super) fn less(self, a: &str, b: &str) -> Result<String> {
        self.sum(a, &frame::scale(b, -1.))
    }

    pub(super) fn times(self, a: &str, b: &str) -> Result<String> {
        self.0.keep(frame::product(a, b))
    }

    /// `a` over `b`, which is held to `least` where only the inputs say how small it is.
    fn over(self, a: &str, b: &str, least: f64) -> Result<String> {
        match (number(a), number(b)) {
            (_, Ok(y)) if y.abs() < 1e-12 => Err("undefined direction".into()),
            (Ok(x), Ok(y)) => Ok((x / y).to_string()),
            (_, Ok(y)) => self.times(a, &(1. / y).to_string()),
            _ => self.0.keep(format!("({a})/max({b},{least})")),
        }
    }

    fn angled(self, name: &str, f: fn(f64) -> f64, degrees: &str) -> Result<String> {
        match number(degrees) {
            // A quarter turn is one to the last digit.
            Ok(x) => Ok(Some(f(x.to_radians())).filter(|x| x.abs() > 1e-15).unwrap_or(0.).to_string()),
            Err(_) => self.name(format!("{name}({degrees})")),
        }
    }

    /// The sine and the cosine of an angle in degrees.
    pub(super) fn turn(self, degrees: &str) -> Result<[String; 2]> {
        Ok([self.angled("sin", f64::sin, degrees)?, self.angled("cos", f64::cos, degrees)?])
    }

    /// `yes` where `a` is less than `level`, and `no` elsewhere.
    fn below(self, a: &str, level: f64, yes: &P3, no: &P3) -> Result<P3> {
        if let Ok(x) = number(a) {
            return Ok(if x < level { yes.clone() } else { no.clone() });
        }
        self.each(|i| if yes[i] == no[i] { Ok(yes[i].clone()) } else { self.name(format!("if(({a})<{level},{},{})", yes[i], no[i])) })
    }

    fn each(self, f: impl Fn(usize) -> Result<String>) -> Result<P3> {
        Ok([f(0)?, f(1)?, f(2)?])
    }

    /// `a`, and `k` times `b` from there.
    pub(super) fn shift(self, a: &P3, k: &str, b: &P3) -> Result<P3> {
        self.each(|i| self.sum(&a[i], &self.times(k, &b[i])?))
    }

    pub(super) fn dot(self, a: &P3, b: &P3) -> Result<String> {
        let part = |i: usize| self.times(&a[i], &b[i]);
        self.sum(&self.sum(&part(0)?, &part(1)?)?, &part(2)?)
    }

    pub(super) fn cross(self, a: &P3, b: &P3) -> Result<P3> {
        self.each(|i| {
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            self.less(&self.times(&a[j], &b[k])?, &self.times(&a[k], &b[j])?)
        })
    }

    /// `v` made one long, and `other` where the inputs leave it no length.
    pub(super) fn unit(self, v: &P3, other: &P3) -> Result<P3> {
        let square = self.dot(v, v)?;
        if let Ok(square) = number(&square) {
            let size = square.sqrt();
            return if size < 1e-9 { Ok(other.clone()) } else { self.each(|i| self.over(&v[i], &size.to_string(), 0.)) };
        }
        let size = match v.each_ref().map(|x| number(x) == Ok(0.)) {
            [false, true, true] => format!("abs({})", v[0]),
            [true, false, true] => format!("abs({})", v[1]),
            [true, true, false] => format!("abs({})", v[2]),
            _ => format!("sqrt({square})"),
        };
        let size = self.name(size)?;
        let way = self.each(|i| self.name(self.over(&v[i], &size, 1e-6)?))?;
        self.below(&size, 1e-6, other, &way)
    }

    /// `axes` turned the shortest way so that the last looks along `way`.
    pub(super) fn facing(self, axes: &[P3; 3], way: P3) -> Result<[P3; 3]> {
        let (axle, cosine) = (self.cross(&axes[2], &way)?, self.name(self.dot(&axes[2], &way)?)?);
        let back = number(&cosine).is_ok_and(|x| x < -1. + 1e-9);
        let turned = |v: &P3, about: &P3| -> Result<P3> {
            // Straight back is half a turn about the first axis.
            if back {
                return Ok(about.clone());
            }
            let share = self.over("1", &self.sum("1", &cosine)?, 1e-9)?;
            let side = self.cross(&axle, v)?;
            let on = self.shift(&self.shift(v, "1", &side)?, &share, &self.cross(&axle, &side)?)?;
            self.below(&cosine, -1. + 1e-9, about, &on)
        };
        let half = axes[1].each_ref().map(|x| frame::scale(x, -1.));
        Ok([turned(&axes[0], &axes[0])?, turned(&axes[1], &half)?, way])
    }

    /// The part of `v` square to `way`, made one long, and `other` where there is none.
    pub(super) fn square_to(self, v: &P3, way: &P3, other: &P3) -> Result<P3> {
        self.unit(&self.shift(v, &frame::scale(&self.dot(v, way)?, -1.), way)?, other)
    }

    /// The two directions a section is measured in, turned towards each other and made `by` times as long.
    pub(super) fn turned(self, [u, v]: [&P3; 2], degrees: &str, by: &str) -> Result<[P3; 2]> {
        let [s, c] = self.turn(degrees)?;
        let (s, c) = (self.times(&s, by)?, self.times(&c, by)?);
        let none = numbers([0.; 3]);
        let sides = [(c.clone(), s.clone()), (frame::scale(&s, -1.), c)];
        let [first, second] = sides.map(|(a, b)| self.shift(&self.shift(&none, &a, u)?, &b, v));
        let (first, second) = (first?, second?);
        Ok([self.each(|i| self.name(first[i].clone()))?, self.each(|i| self.name(second[i].clone()))?])
    }

    /// `flat` carried along `way` onto the plane square to `mitre`, which `way` meets by `along`.
    pub(super) fn onto(self, flat: &P3, mitre: &P3, way: &P3, along: &str) -> Result<P3> {
        let far = self.over(&frame::scale(&self.dot(mitre, flat)?, -1.), along, 1e-3)?;
        self.shift(flat, &far, way)
    }
}

pub(super) fn numbers<const N: usize>(p: [f64; N]) -> [String; N] {
    p.map(|x| x.to_string())
}

/// Corners, and the faces between them.
#[derive(Default)]
pub struct Body {
    points: Vec<P3>,
    known: BTreeMap<P3, u32>,
    faces: Vec<Vec<Vec<u32>>>,
}

impl Body {
    pub(super) const CORNERS: usize = 32_768;

    /// A corner in millimetres. Numbers a rounding apart are the same one.
    pub(super) fn corner(&mut self, p: &P3) -> Result<u32> {
        let key = p.each_ref().map(|x| number(x).map_or_else(|_| x.clone(), |x| ((x * 1e6).round() + 0.).to_string()));
        if let Some(i) = self.known.get(&key) {
            return Ok(*i);
        }
        if self.points.len() >= Self::CORNERS {
            return Err("body limit".into());
        }
        let i = u32::try_from(self.points.len()).map_err(|_| "body limit")?;
        self.points.push(p.clone());
        self.known.insert(key, i);
        Ok(i)
    }

    pub(super) fn corners(&mut self, ring: &[P3]) -> Result<Vec<u32>> {
        ring.iter().map(|p| self.corner(p)).collect()
    }

    /// A face by its outline and its holes. One without area draws nothing.
    pub(super) fn face(&mut self, rings: impl IntoIterator<Item = Vec<u32>>) {
        if let Some(face) = Self::face_rings(rings, |i| *i) {
            self.faces.push(face);
        }
    }

    /// Keep a face's source corner numbers in step with its geometry after
    /// duplicate points, closing vertices and collapsed rings are removed.
    pub(super) fn face_rings<T>(rings: impl IntoIterator<Item = Vec<T>>, point: impl Fn(&T) -> u32) -> Option<Vec<Vec<T>>> {
        let mut face = Vec::new();
        for (k, mut ring) in rings.into_iter().enumerate() {
            ring.dedup_by_key(|i| point(i));
            while ring.len() > 1 && point(&ring[0]) == point(&ring[ring.len() - 1]) {
                ring.pop();
            }
            if ring.len() > 2 {
                face.push(ring);
            } else if k == 0 {
                return None;
            }
        }
        (!face.is_empty()).then_some(face)
    }

    /// The two triangles between an edge and the same one further on.
    pub(super) fn strip(&mut self, [a, b]: [u32; 2], [c, d]: [u32; 2]) {
        self.face([vec![a, b, d]]);
        self.face([vec![a, d, c]]);
    }

    pub(super) fn len(&self) -> usize {
        self.points.len()
    }

    /// Faces that close a body make it a solid, and others a surface.
    pub(super) fn draw(self, b: &mut Builder, frame: &Frame) -> Result<()> {
        if self.faces.is_empty() {
            return Ok(());
        }
        let mut open: BTreeMap<(u32, u32), i32> = BTreeMap::new();
        for ring in self.faces.iter().flatten() {
            for (i, a) in ring.iter().enumerate() {
                let c = ring[(i + 1) % ring.len()];
                *open.entry((*a.min(&c), *a.max(&c))).or_default() += if *a < c { 1 } else { -1 };
            }
        }
        let place = |x: &String| number(x).map_or_else(|_| json!(x), |x| json!(x));
        let points: Vec<[Value; 3]> = self.points.iter().map(|p| p.each_ref().map(place)).collect();
        let mut form = json!({"polyhedron":{"points":points,"faces":self.faces},"material":b.surface});
        if open.values().any(|n| *n != 0) {
            form["allow_surface"] = json!(true);
        }
        frame.hold(&mut form)?;
        b.body(form)
    }
}
