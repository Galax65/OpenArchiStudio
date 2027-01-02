//! A form's sketch (F5): the lines and arcs a form's profile is drawn with, on its host plane, in that plane's own axes, as
//! Revit's Create Extrusion and Create Revolve sketch them. Each line is a part of its object, with an id and a GUID of its
//! own, so a dimension or a lock (F7) can name it. Its numbers are numbers or formulas over the object's parameters, as a
//! form's other numbers are: what a sketch is drawn with on screen is numbers, and a profile from before sketches (its
//! corners) keeps its formulas as lines.
//!
//! A form is built from its sketch's lines as the project's sketches are ([`crate::sketch::solve`]): joined end to end into
//! loops, an outline with its holes, an island in a hole an outline again; every loop is swept (or turned), so several loops
//! make one form of several solids. An arc is cut into chords as it is built, [`SEGMENTS`] to a whole turn. A revolve's axis is
//! a line of its sketch too, marked `axis`: one at most.
//!
//! In a file and a command a line is one flat object: `{id?, guid?, start: [a, b], end: [a, b], turn?}` (an arc turning
//! `turn` degrees counter-clockwise from its start to its end), `{id?, guid?, centre: [a, b], radius}` (a whole circle), or
//! a straight one with `axis: true`. A form's `profile`, `circle` and `axis`, the shorthands from before sketches, are read
//! as such lines ([`profile_lines`]).

use super::Circle;
use super::Expr;
use super::Form;
use crate::geom::P2;
use crate::geom::Region;
use crate::ids::Guid;
use crate::ids::Id;
use crate::model::TOL;
use crate::sketch::Problem;
use crate::sketch::SketchLine;
use crate::walls::Axis;
use serde::Deserialize;
use serde::Serialize;

/// Chords a whole turn of an arc is built with: a circle's, as before sketches.
pub const SEGMENTS: usize = super::SEGMENTS;

/// Lines one form's sketch may have.
pub const MAX_SKETCH: usize = 1000;

/// Limit a single parameterized circular extrusion independently of drawn lines.
pub const MAX_CIRCLE_SEGMENTS: usize = 256;

/// A line of a form's sketch: its id and GUID, what it is, and whether it is a revolve's axis.
#[derive(Clone, Debug, PartialEq)]
pub struct FormLine {
    pub id: Id,
    pub guid: Guid,
    pub curve: FormCurve,
    /// A revolve's axis: the line its profile turns about, not a line of the profile.
    pub axis: bool,
}

/// What a sketch line is: from one end to the other, straight or turning; or a whole circle.
#[derive(Clone, Debug, PartialEq)]
pub enum FormCurve {
    /// From `start` to `end`; with a `turn`, an arc turning so many degrees counter-clockwise (clockwise when negative).
    Line {
        start: [Expr; 2],
        end: [Expr; 2],
        turn: Option<Expr>,
    },
    Circle {
        centre: [Expr; 2],
        radius: Expr,
    },
}

/// A sketch line as a file and a command give it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFormLine {
    #[serde(default, skip_serializing_if = "crate::ids::unset")]
    id: Id,
    #[serde(default, skip_serializing_if = "Guid::is_nil")]
    guid: Guid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start: Option<[Expr; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    end: Option<[Expr; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    turn: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    centre: Option<[Expr; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    radius: Option<Expr>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    axis: bool,
}

impl TryFrom<RawFormLine> for FormLine {
    type Error = String;
    fn try_from(r: RawFormLine) -> Result<FormLine, String> {
        let curve = match (r.start, r.end, r.centre, r.radius) {
            (Some(start), Some(end), None, None) => FormCurve::Line { start, end, turn: r.turn },
            (None, None, Some(centre), Some(radius)) if r.turn.is_none() => FormCurve::Circle { centre, radius },
            _ => return Err("a sketch line takes `start` and `end` (and a `turn` for an arc), or a circle's `centre` and `radius`".into()),
        };
        if r.axis && !matches!(curve, FormCurve::Line { turn: None, .. }) {
            return Err("a revolve's `axis` is a straight line: `start` and `end`".into());
        }
        Ok(FormLine { id: r.id, guid: r.guid, curve, axis: r.axis })
    }
}

impl From<FormLine> for RawFormLine {
    fn from(l: FormLine) -> RawFormLine {
        let mut r = RawFormLine { id: l.id, guid: l.guid, axis: l.axis, ..RawFormLine::default() };
        match l.curve {
            FormCurve::Line { start, end, turn } => (r.start, r.end, r.turn) = (Some(start), Some(end), turn),
            FormCurve::Circle { centre, radius } => (r.centre, r.radius) = (Some(centre), Some(radius)),
        }
        r
    }
}

impl Serialize for FormLine {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        RawFormLine::from(self.clone()).serialize(s)
    }
}

impl<'de> Deserialize<'de> for FormLine {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<FormLine, D::Error> {
        FormLine::try_from(RawFormLine::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

impl crate::library::HasPart for FormLine {
    fn ident(&mut self) -> (&mut Id, &mut Guid) {
        (&mut self.id, &mut self.guid)
    }
}

impl FormLine {
    /// A straight line, with no id yet.
    pub fn line(start: [Expr; 2], end: [Expr; 2]) -> FormLine {
        FormLine { id: 0, guid: Guid::default(), curve: FormCurve::Line { start, end, turn: None }, axis: false }
    }

    /// Its numbers, each once.
    pub fn exprs(&self) -> Vec<&Expr> {
        match &self.curve {
            FormCurve::Line { start, end, turn } => start.iter().chain(end).chain(turn).collect(),
            FormCurve::Circle { centre, radius } => centre.iter().chain([radius]).collect(),
        }
    }

    /// Its numbers, each once, to change.
    pub fn exprs_mut(&mut self) -> Vec<&mut Expr> {
        match &mut self.curve {
            FormCurve::Line { start, end, turn } => start.iter_mut().chain(end.iter_mut()).chain(turn.iter_mut()).collect(),
            FormCurve::Circle { centre, radius } => centre.iter_mut().chain([radius]).collect(),
        }
    }

    /// Its points (its ends, a circle's centre) mapped by `f`; a mirroring `f` (`flip`) turns an arc the other way.
    pub fn map_points(&mut self, f: impl Fn(&[Expr; 2]) -> [Expr; 2], flip: bool) {
        match &mut self.curve {
            FormCurve::Line { start, end, turn } => {
                (*start, *end) = (f(start), f(end));
                if flip && let Some(t) = turn {
                    *t = t.negated();
                }
            }
            FormCurve::Circle { centre, .. } => *centre = f(centre),
        }
    }

    /// It as the project's sketches draw it, its numbers read by `num`: a line, an arc, or a circle. Refused where a number
    /// can't be read, or what it comes to is no line.
    pub fn curve<'a>(&'a self, num: &mut dyn FnMut(&'a Expr) -> Result<f64, String>) -> Result<SketchLine, String> {
        let pt = |p: &'a [Expr; 2], num: &mut dyn FnMut(&'a Expr) -> Result<f64, String>| -> Result<P2, String> {
            Ok(P2(num(&p[0])?, num(&p[1])?))
        };
        let curve = match &self.curve {
            FormCurve::Line { start, end, turn } => {
                let (a, b) = (pt(start, num)?, pt(end, num)?);
                let turn = match turn {
                    Some(t) => num(t)?,
                    None => 0.0,
                };
                if !(turn.is_finite() && turn.abs() < 360.0) {
                    return Err(format!("an arc turns less than a whole turn either way, not {turn} degrees"));
                }
                let arcs = if turn == 0.0 { Vec::new() } else { vec![turn] };
                crate::curves::Curve::Poly { points: vec![a, b], arcs, closed: false }
            }
            FormCurve::Circle { centre, radius } => {
                let c = pt(centre, num)?;
                let r = num(radius)?;
                if !(r.is_finite() && r > 0.0) {
                    return Err(format!("a circle's radius is {r}; it needs one above zero"));
                }
                crate::curves::Curve::Circle { centre: c, radius: r }
            }
        };
        Ok(SketchLine { id: self.id, guid: self.guid, ..SketchLine::from(curve) })
    }
}

/// The ends and turn of a straight line or an arc, or a circle's centre and radius: what [`FormLine::curve`] gives, read
/// back as sketch lines are drawn. None for what a form's sketch doesn't hold (an ellipse, a spline, a polyline of more
/// than one piece).
pub fn line_of(l: &SketchLine) -> Option<FormLine> {
    use crate::curves::Curve;
    let n = |x: f64| Expr::Number(x);
    let pt = |p: P2| [n(p.0), n(p.1)];
    let curve = match &l.curve {
        Curve::Poly { points, arcs, closed: false } if points.len() == 2 => {
            let turn = arcs.first().copied().filter(|t| *t != 0.0);
            FormCurve::Line { start: pt(points[0]), end: pt(points[1]), turn: turn.map(n) }
        }
        Curve::Circle { centre, radius } => FormCurve::Circle { centre: pt(*centre), radius: n(*radius) },
        _ => return None,
    };
    Some(FormLine { id: l.id, guid: l.guid, curve, axis: false })
}

/// Sketch lines as a form's sketch holds them: each polyline cut into its pieces (the first keeping the line's id and GUID),
/// an ellipse or a spline left out (a form's sketch has none).
pub fn lines_of(lines: &[SketchLine]) -> Vec<FormLine> {
    let mut out = Vec::new();
    for l in lines {
        match line_of(l) {
            Some(f) => out.push(f),
            None => {
                for (k, piece) in crate::curves::explode(&l.curve).into_iter().enumerate() {
                    let sl = SketchLine::from(piece);
                    if let Some(mut f) = line_of(&sl) {
                        if k == 0 {
                            (f.id, f.guid) = (l.id, l.guid);
                        }
                        out.push(f);
                    }
                }
            }
        }
    }
    out
}

/// A profile's corners, in turn, as a closed loop of straight lines, the last back to the first.
pub fn profile_lines(corners: &[[Expr; 2]]) -> Vec<FormLine> {
    let n = corners.len();
    (0..n).map(|i| FormLine::line(corners[i].clone(), corners[(i + 1) % n].clone())).collect()
}

/// A circle as a sketch line.
pub fn circle_line(c: &Circle) -> FormLine {
    FormLine { id: 0, guid: Guid::default(), curve: FormCurve::Circle { centre: c.centre.clone(), radius: c.radius.clone() }, axis: false }
}

/// A revolve's axis as a sketch line.
pub fn axis_line(axis: &[[Expr; 2]; 2]) -> FormLine {
    FormLine { axis: true, ..FormLine::line(axis[0].clone(), axis[1].clone()) }
}

/// `new` (lines drawn on screen, by sketch mode) with what `old` held where they are the same: a line that keeps the GUID
/// it had and comes, read by `num`, to where it was shown (`shown`: `old` as the type flexes it, F7b; within [`TOL`]) keeps
/// what `old` holds, its formulas; a line moved or new holds numbers.
pub fn kept(old: &[FormLine], shown: &[FormLine], new: Vec<FormLine>, num: &mut dyn FnMut(&Expr) -> Result<f64, String>) -> Vec<FormLine> {
    let mut same = |a: &FormLine, b: &FormLine| -> bool {
        let (Ok(x), Ok(y)) = (a.curve(num), b.curve(num)) else { return false };
        let (px, py) = (x.curve.handles(), y.curve.handles());
        matches!(&x.curve, crate::curves::Curve::Circle { .. }) == matches!(&y.curve, crate::curves::Curve::Circle { .. })
            && px.len() == py.len()
            && px.iter().zip(&py).all(|(p, q)| p.dist(*q) <= TOL)
            && (x.curve.length() - y.curve.length()).abs() <= TOL
    };
    new.into_iter()
        .map(|l| {
            let was = old.iter().find(|o| !o.guid.is_nil() && o.guid == l.guid && o.axis == l.axis);
            let seen = shown.iter().find(|o| !o.guid.is_nil() && o.guid == l.guid && o.axis == l.axis).or(was);
            match (was, seen) {
                (Some(o), Some(s)) if same(s, &l) => o.clone(),
                _ => l,
            }
        })
        .collect()
}

impl Form {
    /// The lines of its profile: all of its sketch but its axis.
    pub fn boundary(&self) -> impl Iterator<Item = &FormLine> {
        self.sketch.iter().filter(|l| !l.axis)
    }

    /// Its axis' line, when it is a revolve.
    pub fn axis_line(&self) -> Option<&FormLine> {
        self.sketch.iter().find(|l| l.axis)
    }

    /// The ends of its axis, when it is a revolve.
    pub fn axis(&self) -> Option<[[Expr; 2]; 2]> {
        self.axis_ends().map(|[a, b]| [a.clone(), b.clone()])
    }

    /// The ends of its axis, as it holds them.
    pub fn axis_ends(&self) -> Option<[&[Expr; 2]; 2]> {
        match self.axis_line().map(|l| &l.curve) {
            Some(FormCurve::Line { start, end, .. }) => Some([start, end]),
            _ => None,
        }
    }

    /// Whether it is a revolve: its sketch has an axis.
    pub fn revolves(&self) -> bool {
        self.axis_line().is_some()
    }

    /// Its profile's corners in turn, when its profile is one closed loop of straight lines, each starting where the one
    /// before it ended, as a profile from before sketches is (and as the Forms tab's corners type one).
    pub fn corners(&self) -> Option<Vec<[Expr; 2]>> {
        Some(self.corner_refs()?.into_iter().cloned().collect())
    }

    /// Its corners as it holds them, as [`Form::corners`] finds them.
    pub(super) fn corner_refs(&self) -> Option<Vec<&[Expr; 2]>> {
        corners(&self.boundary().collect::<Vec<_>>())
    }

    /// Its profile's circle, when its profile is one circle.
    pub fn circle(&self) -> Option<Circle> {
        self.circle_ref().map(|(centre, radius)| Circle { centre: centre.clone(), radius: radius.clone() })
    }

    /// Its circle's centre and radius as it holds them.
    pub(crate) fn circle_ref(&self) -> Option<(&[Expr; 2], &Expr)> {
        one_circle(self.boundary())
    }

    /// Whether anything of it is round, and so may say how many sides a whole turn of it has.
    pub(super) fn round(&self) -> bool {
        let curved = |l: &FormLine| !matches!(&l.curve, FormCurve::Line { turn: None, .. });
        self.kind() == super::forms::FormKind::Revolve || self.plane_lines().any(curved)
    }

    /// Its profile made these corners, a closed loop of straight lines: the lines it had keep their ids and GUIDs by place.
    pub fn set_corners(&mut self, corners: &[[Expr; 2]]) {
        self.set_boundary(profile_lines(corners));
    }

    /// Its profile made this circle, its line keeping the id and GUID of its profile's first.
    pub fn set_circle(&mut self, c: &Circle) {
        self.set_boundary(vec![circle_line(c)]);
    }

    /// Its profile's lines made `lines`, each without an id taking the one at its place before; its axis stays.
    pub fn set_boundary(&mut self, mut lines: Vec<FormLine>) {
        let mut old: Vec<FormLine> = self.boundary().cloned().collect();
        crate::library::keep_parts(&mut old, &mut lines);
        let axis = self.axis_line().cloned();
        self.sketch = lines;
        self.sketch.extend(axis);
    }

    /// Its axis made `axis` (none, no longer a revolve), its line keeping the id and GUID it had.
    pub fn set_axis(&mut self, axis: Option<&[[Expr; 2]; 2]>) {
        let was = self.axis_line().cloned();
        self.sketch.retain(|l| !l.axis);
        if let Some(a) = axis {
            let mut line = axis_line(a);
            if let Some(w) = was {
                (line.id, line.guid) = (w.id, w.guid);
            }
            self.sketch.push(line);
        }
    }

    /// Its sketch's lines without an id of their own taking those of `old`'s by place, its profile's from its profile's and
    /// its axis' from its axis': a form given again keeps its lines.
    pub fn keep_lines(&mut self, old: &Form) {
        for axis in [false, true] {
            let mut was = old.sketch.iter().filter(|l| l.axis == axis);
            for l in self.sketch.iter_mut().filter(|l| l.axis == axis) {
                let Some(o) = was.next() else { break };
                if crate::ids::unset(&l.id) && l.guid.is_nil() {
                    (l.id, l.guid) = (o.id, o.guid);
                }
            }
        }
        // A Blend's top and a sweep's profiles (F6), each from its own.
        let keep = |new: &mut [FormLine], old: &[FormLine]| {
            for (l, o) in new.iter_mut().zip(old) {
                if crate::ids::unset(&l.id) && l.guid.is_nil() {
                    (l.id, l.guid) = (o.id, o.guid);
                }
            }
        };
        keep(&mut self.top, &old.top);
        if let (Some(s), Some(o)) = (self.sweep.as_mut(), old.sweep.as_ref()) {
            keep(&mut s.profile, &o.profile);
            keep(&mut s.end, &o.end);
        }
    }

    /// Its sketch's numbers, each once, and its top's and profiles' (F6).
    pub fn sketch_exprs(&self) -> impl Iterator<Item = &Expr> {
        self.all_lines()
            .flat_map(FormLine::exprs)
            .chain(self.lattice.iter().flatten())
            .chain(&self.circle_segments)
            .chain(&self.nearest_arc_segments)
            .chain(&self.end_radius)
            .chain(self.profile_bounds.as_deref().into_iter().flatten())
            .chain(self.bounds_array.as_deref().into_iter().flatten())
            .chain(self.mesh_transform.as_deref().into_iter().flatten().flatten())
            .chain(self.mesh_lift.as_deref().into_iter().flatten())
            .chain(self.polyhedron.iter().flat_map(|p| p.points.iter().flatten()))
            .chain(self.inscription.iter().flat_map(|text| text.exprs()))
            .chain(self.repeat.iter().flatten())
            .chain(self.profile_rows.iter().flat_map(super::array::ProfileRow::exprs))
            .chain(self.radial.iter().flat_map(|r| std::iter::once(&r.count).chain(r.step.exprs())))
            .chain(self.transforms.iter().flat_map(super::Transform::exprs))
    }

    /// The loops its profile makes, read by `num` for a type: each outline counter-clockwise with its holes clockwise, the
    /// first drawn first; an arc cut into chords. Refused, saying why: a number it can't read, more lines than it may have,
    /// and the problems [`crate::sketch::solve`] names (lines that don't close, cross or overlap), each line by its id.
    pub fn loops<'a>(&'a self, num: &mut dyn FnMut(&'a Expr) -> Result<f64, String>) -> Result<Vec<Region>, String> {
        self.profile_with_cap(num).map(|(regions, _)| regions)
    }

    pub fn profile_with_cap<'a>(
        &'a self,
        num: &mut dyn FnMut(&'a Expr) -> Result<f64, String>,
    ) -> Result<(Vec<Region>, Option<super::Capped>), String> {
        if !self.profile_rows.is_empty() {
            self.check_rows()?;
        }
        let outline = self.drawn_loops(num)?;
        let Some(pattern) = &self.lattice else { return Ok((outline, None)) };
        let (region, cap) = super::lattice::build(&outline, pattern, num)?;
        Ok((vec![region], Some(cap)))
    }

    fn drawn_loops<'a>(&'a self, num: &mut dyn FnMut(&'a Expr) -> Result<f64, String>) -> Result<Vec<Region>, String> {
        let lines: Vec<&'a FormLine> = self.boundary().collect();
        if self.sketch.len() > MAX_SKETCH {
            return Err(format!("its sketch has {} lines, more than {MAX_SKETCH}", self.sketch.len()));
        }
        if self.sketch.iter().filter(|l| l.axis).count() > 1 {
            return Err("its sketch has more than one axis: a revolve turns about one".into());
        }
        let sides = self.sides(num)?;
        let nearest = match self.nearest_arc_segments.as_ref().map(&mut *num).transpose()? {
            None | Some(0.) => false,
            Some(1.) => true,
            _ => return Err("nearest_arc_segments must give 0 or 1".into()),
        };
        // A circle or a single untrimmed polygon can be meshed directly.
        if let Some(circle) = self.circle_ref() {
            return Ok(vec![Region { outer: circle_ring(circle, sides, num)?, holes: Vec::new() }]);
        }
        if self.profile_bounds.is_none()
            && let Some(corners) = self.corner_refs()
        {
            let ring: Vec<P2> = corners.iter().map(|[a, b]| Ok(P2(num(a)?, num(b)?))).collect::<Result<_, String>>()?;
            let ring = self.expand_rows(ring, num)?;
            let flat = ring.len() < 3 || crate::geom::area(&ring).abs() < 1.0;
            let mut ring: Vec<P2> = if crate::geom::area(&ring) < 0.0 { ring.into_iter().rev().collect() } else { ring };
            if !flat && super::cap(&ring).is_ok() {
                return Ok(vec![Region { outer: ring, holes: Vec::new() }]);
            }
            // Without the sides the numbers leave no length.
            ring.dedup_by(|a, b| a.dist(*b) <= TOL);
            while ring.len() > 1 && ring[0].dist(ring[ring.len() - 1]) <= TOL {
                ring.pop();
            }
            if !flat && ring.len() < corners.len() && super::cap(&ring).is_ok() {
                return Ok(vec![Region { outer: ring, holes: Vec::new() }]);
            }
            if !self.profile_rows.is_empty() {
                // Never let the original seed replace an invalid expanded contour.
                return Err("invalid repeated profile, check spacing and number of vertices".into());
            }
            // A loop that crosses itself is named where, as any sketch's lines are; one that only folds flat has no area.
            let crossing = match crate::sketch::solve(&lines.iter().map(|l| l.curve(num)).collect::<Result<Vec<_>, _>>()?) {
                Ok(_) => false,
                Err(problems) => problems.iter().any(|p| matches!(p, Problem::Cross { .. })),
            };
            if flat && !crossing {
                return Err("its profile has no area: it needs three corners or more, or a circle".into());
            }
            if !crossing {
                return Err("its profile crosses itself".into());
            }
        }
        if lines.is_empty() {
            return Err("its sketch has no lines: draw its profile".into());
        }
        let mut drawn = Vec::with_capacity(lines.len());
        for l in &lines {
            let line = l.curve(num)?;
            // A side the numbers leave no length is no side: what is on either side of it meets.
            if !nothing(&line) {
                drawn.push(line);
            }
        }
        let solution = if self.tangent_arcs || self.tangent_segments.is_some() {
            let panels = self.extrusion_panels(&drawn)?;
            crate::sketch::solve_contours(&panels)
        } else {
            solve_profile_with(&drawn, sides, nearest)
        };
        let solved = solution.map_err(|problems| {
            let named: Vec<SketchLine> =
                lines.iter().map(|l| SketchLine { id: l.id, ..SketchLine::new(P2(0.0, 0.0), P2(1.0, 0.0)) }).collect();
            crate::sketch::say(&problems, &crate::sketch::namer(&named))
        })?;
        let regions: Vec<_> = solved
            .regions
            .into_iter()
            .map(|r| {
                let ccw = |ring: Vec<P2>, want: bool| {
                    if (crate::geom::area(&ring) > 0.0) == want { ring } else { ring.into_iter().rev().collect() }
                };
                Region { outer: ccw(r.outer, true), holes: r.holes.into_iter().map(|h| ccw(h, false)).collect() }
            })
            .collect();
        let Some([l, b, r, t]) = self.profile_bounds.as_deref() else { return Ok(regions) };
        let rect = [num(l)?, num(b)?, num(r)?, num(t)?];
        let Some([copies, step_x, step_y]) = self.bounds_array.as_deref() else { return trim_regions(regions, rect) };
        let (count, dx, dy) = (num(copies)?, num(step_x)?, num(step_y)?);
        if count.fract() != 0. || !(1. ..=super::lattice::MAX_BARS as f64).contains(&count) {
            return Err("invalid number of profile bounds".into());
        }
        let [l, b, r, t] = rect;
        if count > 1. && dx.abs() < r - l && dy.abs() < t - b {
            return Err("profile bounds in the array overlap".into());
        }
        let mut pieces = Vec::new();
        for index in 0..count as usize {
            let (x, y) = (dx * index as f64, dy * index as f64);
            pieces.extend(trim_regions(regions.clone(), [l + x, b + y, r + x, t + y])?);
        }
        Ok(pieces)
    }

    /// Also used to identify a reference surface on the cut solid.
    pub(crate) fn extrusion_panels(&self, drawn: &[SketchLine]) -> Result<Vec<SketchLine>, String> {
        if self.tangent_arcs {
            crate::sketch::tangent_lines(drawn, contour_pitch, 0.2).ok_or_else(|| "too many tangent panels".into())
        } else if let Some(count) = self.tangent_segments {
            Ok(drawn.iter().map(|line| panelled(line, count)).collect())
        } else {
            Ok(drawn.iter().map(|line| chorded(line, SEGMENTS)).collect())
        }
    }

    /// How many sides a whole turn of its circles and arcs, and its own turn about an axis, is built with.
    pub(crate) fn sides<'a>(&'a self, num: &mut dyn FnMut(&'a Expr) -> Result<f64, String>) -> Result<usize, String> {
        let Some(count) = &self.circle_segments else { return Ok(SEGMENTS) };
        let n = num(count)?;
        if n.fract() != 0. || !(3.0..=MAX_CIRCLE_SEGMENTS as f64).contains(&n) {
            return Err(format!("a circle needs 3 to {MAX_CIRCLE_SEGMENTS} segments"));
        }
        Ok(n as usize)
    }
}

/// Whether a straight line or an arc of a sketch ends where it starts.
fn nothing(line: &SketchLine) -> bool {
    matches!(&line.curve, crate::curves::Curve::Poly { points, closed: false, .. } if matches!(points.as_slice(), [a, b] if a.dist(*b) <= TOL))
}

/// Observed on both outer and inner contours. The angle giving a 5 mm
/// sagitta spans two panels. Division counts within a tenth of the next
/// integer round up. An arc starts at its own first tangent.
pub fn contour_pitch(radius: f64) -> f64 {
    let angle = (1. - (5. / radius).min(1.)).acos();
    let count = (std::f64::consts::TAU / angle + 0.1).floor().max(36.);
    std::f64::consts::TAU / count
}

/// Intersect the actual profile with its sheet. An opening meeting an edge
/// can become a notch or split the solid, so clip the regions with their holes.
fn trim_regions(regions: Vec<Region>, [l, b, r, t]: [f64; 4]) -> Result<Vec<Region>, String> {
    use crate::curtain::Region as Polygon;
    if [l, b, r, t].iter().any(|v| !v.is_finite() || v.abs() > crate::model::MAX_COORD) || r <= l || t <= b {
        return Err("invalid extrusion profile bounds".into());
    }
    let sheet = Polygon { outline: vec![P2(l, b), P2(r, b), P2(r, t), P2(l, t)], holes: Vec::new() };
    let mut result = Vec::new();
    for region in regions {
        if region.outer.iter().all(|p| p.0 >= l && p.0 <= r && p.1 >= b && p.1 <= t) {
            result.push(region);
            continue;
        }
        if region.outer.len() + region.holes.iter().map(Vec::len).sum::<usize>() > 4 * MAX_SKETCH {
            return Err("too many edges to trim the extrusion profile".into());
        }
        let polygon = Polygon { outline: region.outer, holes: region.holes };
        for piece in polygon.intersect_above(&sheet, 1e-8) {
            result.push(Region { outer: piece.outline, holes: piece.holes });
        }
    }
    if result.is_empty() {
        return Err("the sketch lies outside the extrusion profile bounds".into());
    }
    Ok(result)
}

/// Keep the drawn generator intact. For a panelled barrel vault, meet
/// adjacent tangents instead of joining points on the arc. Walk both
/// skins in the same angular direction to align the seams through the
/// thickness, including the short panel at the end of a partial turn.
fn panelled(line: &SketchLine, count: u16) -> SketchLine {
    use crate::curves::Curve;
    let Curve::Poly { points, arcs, closed: false } = &line.curve else { return chorded(line, SEGMENTS) };
    let ([a, b], [turn]) = (points.as_slice(), arcs.as_slice()) else { return line.clone() };
    let (a, b) = if *turn > 0. { (*a, *b) } else { (*b, *a) };
    let angle = turn.abs();
    let pitch = 360. / f64::from(count.clamp(12, 256));
    let n = (angle / pitch).round() as usize;
    if n == 0 {
        return chorded(line, SEGMENTS);
    }
    let centre = (a + b) * 0.5 + (b - a).perp() * (0.5 / (angle.to_radians() * 0.5).tan());
    let spoke = (a - centre) * (1. / (pitch.to_radians() * 0.5).cos());
    let mut vertices = vec![a];
    for i in 0..n {
        let (s, c) = (pitch * (i as f64 + 0.5)).to_radians().sin_cos();
        let p = centre + spoke * c + spoke.perp() * s;
        if p.dist(b) > TOL {
            vertices.push(p);
        }
    }
    vertices.push(b);
    if *turn < 0. {
        vertices.reverse();
    }
    SketchLine { curve: Curve::Poly { points: vertices, arcs: Vec::new(), closed: false }, ..line.clone() }
}

fn solve_profile(lines: &[SketchLine], sides: usize) -> Result<crate::sketch::Profile, Vec<Problem>> {
    solve_profile_with(lines, sides, false)
}

fn solve_profile_with(lines: &[SketchLine], sides: usize, nearest: bool) -> Result<crate::sketch::Profile, Vec<Problem>> {
    use crate::curves::Curve;
    let curved = lines.iter().any(|l| match &l.curve {
        Curve::Poly { arcs, .. } => arcs.iter().any(|a| *a != 0.),
        Curve::Circle { .. } => true,
        _ => false,
    });
    if !curved {
        // Separate closed loops need no interactive snap between their edges.
        // Keep the usual short-line check and the ordinary solver for loose endpoints.
        return if lines.iter().any(|line| line.start().dist(line.end()) <= TOL) {
            crate::sketch::solve(lines)
        } else {
            crate::sketch::solve_contours(lines)
        };
    }
    let drawn: Vec<_> = lines.iter().map(|line| chorded_with(line, sides, nearest)).collect();
    crate::sketch::solve_contours(&drawn)
}

#[test]
fn opening_arc_divisions_preserve_native_rounding_and_follow_an_edited_count() {
    let mut form: super::Form = serde_json::from_value(serde_json::json!({
        "circle_segments":9, "from":0, "to":10,
        "sketch":[
            {"id":1,"start":[1000,0],"end":[0,1000],"turn":90},
            {"id":2,"start":[0,1000],"end":[0,0]},
            {"id":3,"start":[0,0],"end":[1000,0]}
        ]
    }))
    .unwrap();
    let profile = |form: &super::Form| {
        let regions = form
            .drawn_loops(&mut |n| match n {
                Expr::Number(x) => Ok(*x),
                _ => Err("expected a constant".into()),
            })
            .unwrap();
        regions.into_iter().next().unwrap().outer
    };
    // Two radial sides and 9/4 chords, normally rounded up.
    assert_eq!(profile(&form).len(), 5);
    assert!(serde_json::to_value(&form).unwrap().get("nearest_arc_segments").is_none());
    form.nearest_arc_segments = Some(Expr::Number(1.));
    let mut opened: super::Form = serde_json::from_value(serde_json::to_value(&form).unwrap()).unwrap();
    assert_eq!(profile(&opened).len(), 4);
    // Clip the first chord at y = 100. Re-segmenting a shorter arc
    // after the cut would change the width at the sill.
    opened.profile_bounds = Some(Box::new([-2000., 100., 2000., 2000.].map(Expr::Number)));
    let x = 1000. - 100. * (2_f64.sqrt() - 1.);
    assert!(profile(&opened).iter().any(|p| p.dist(P2(x, 100.)) < 1e-6));
    opened.profile_bounds = None;
    opened.circle_segments = Some(Expr::Number(11.));
    assert_eq!(profile(&opened).len(), 5);
}

#[test]
fn opening_arc_divisions_follow_the_resolution_branch_after_reopen() {
    let source = serde_json::json!({
        "circle_segments":9, "from":0, "to":10,
        "nearest_arc_segments":"if(Setting>3,1,0)",
        "sketch":[
            {"id":1,"start":[100,0],"end":[0,100],"turn":90},
            {"id":2,"start":[0,100],"end":[0,0]},
            {"id":3,"start":[0,0],"end":[100,0]}
        ]
    });
    let mut form: super::Form = serde_json::from_value(source.clone()).unwrap();
    form = serde_json::from_value(serde_json::to_value(form).unwrap()).unwrap();
    let count = |form: &super::Form, setting: f64| {
        let values = [("Setting".into(), super::Val::Number(setting))].into();
        let mut read = std::collections::HashMap::new();
        form.drawn_loops(&mut |n| super::number(n, &values, &mut read)).map(|regions| regions[0].outer.len())
    };
    assert_eq!(count(&form, 3.).unwrap(), 5);
    assert_eq!(count(&form, 8.).unwrap(), 4);
    assert_eq!(count(&form, 0.).unwrap(), 5);
    form.nearest_arc_segments = Some(Expr::Formula("Setting".into()));
    assert!(count(&form, 2.).is_err());
    let mut invalid = source;
    invalid["nearest_arc_segments"] = serde_json::json!(true);
    assert!(serde_json::from_value::<super::Form>(invalid).is_err());
}

#[test]
fn opening_arc_divisions_round_each_sweep_in_either_direction() {
    for (degrees, nearest, up) in [(1., 1, 1), (70., 2, 3), (75., 3, 3), (90., 3, 3)] {
        for turn in [degrees, -degrees] {
            let line =
                SketchLine::from(crate::curves::Curve::Poly { points: vec![P2(0., 0.), P2(1200., 0.)], arcs: vec![turn], closed: false });
            assert_eq!(chorded_with(&line, 12, true).curve.points().len(), nearest + 1);
            assert_eq!(chorded(&line, 12).curve.points().len(), up + 1);
        }
    }
}

#[test]
fn profile_precision_keeps_a_thin_rim_without_accepting_bad_edges() {
    let ring = |points: &[P2]| points.iter().zip(points.iter().cycle().skip(1)).map(|(&a, &b)| SketchLine::new(a, b)).collect::<Vec<_>>();
    let outer = ring(&[P2(0., 0.), P2(120., 0.), P2(120., 80.), P2(0., 80.)]);
    let inset = |gap| {
        let mut lines = outer.clone();
        lines.extend(ring(&[P2(gap, 1.), P2(119., 1.), P2(119., 79.), P2(gap, 79.)]));
        solve_profile(&lines, SEGMENTS)
    };
    for gap in [0.2, 1.] {
        let profile = inset(gap).unwrap();
        assert_eq!(profile.regions.len(), 1);
        assert_eq!(profile.regions[0].holes.len(), 1);
        assert!((profile.area() - (120. * 80. - (119. - gap) * 78.)).abs() < 1e-6);
    }
    for gap in [0., -0.5] {
        assert!(inset(gap).is_err());
    }
    let bow = ring(&[P2(0., 0.), P2(50., 50.), P2(0., 50.), P2(50., 0.)]);
    assert!(solve_profile(&bow, SEGMENTS).is_err());
    let mut bad = outer.clone();
    bad.extend(outer.clone());
    assert!(solve_profile(&bad, SEGMENTS).is_err());
    let mut short = outer.clone();
    short.push(SketchLine::new(P2(0., 0.), P2(0., 0.)));
    assert!(solve_profile(&short, SEGMENTS).is_err());
    let mut loose = outer;
    loose[0] = SketchLine::new(P2(0.25, 0.), P2(120., 0.));
    assert!(solve_profile(&loose, SEGMENTS).is_ok());
}

/// Sketch lines read off screen checked as Finish Edit Mode checks them, before any form is made of them: what
/// [`crate::sketch::solve`] finds wrong (lines that don't close into loops, cross or overlap, no lines at all), with each
/// line's place in `lines`; then, for a revolve, its `axis` (none, more than one) and loops that cross it.
pub fn finish_check(lines: &[SketchLine], axis: Option<[P2; 2]>, revolve: bool) -> Result<(), Finish> {
    let solved = solve_profile(lines, SEGMENTS).map_err(Finish::Problems)?;
    if revolve {
        let [a, b] = axis.ok_or(Finish::NoAxis)?;
        if a.dist(b) <= TOL {
            return Err(Finish::NoAxis);
        }
        let left = (b - a).unit().perp();
        let sides: Vec<f64> = solved
            .regions
            .iter()
            .flat_map(|r| r.outer.iter().chain(r.holes.iter().flatten()))
            .map(|p| (*p - a).dot(left))
            .map(|d| if d.abs() <= TOL { 0.0 } else { d })
            .collect();
        if sides.iter().any(|d| *d < 0.0) && sides.iter().any(|d| *d > 0.0) {
            return Err(Finish::CrossesAxis);
        }
    }
    Ok(())
}

/// Why Finish Edit Mode can't make a form of a sketch.
#[derive(Clone, Debug, PartialEq)]
pub enum Finish {
    /// The lines don't make loops, as [`crate::sketch::solve`] says.
    Problems(Vec<Problem>),
    /// A revolve with no axis line.
    NoAxis,
    /// A revolve's profile on both sides of its axis.
    CrossesAxis,
}

/// The centre and the radius of the circle that `lines` are, when they are one circle.
pub(super) fn one_circle<'a>(lines: impl IntoIterator<Item = &'a FormLine>) -> Option<(&'a [Expr; 2], &'a Expr)> {
    let mut lines = lines.into_iter();
    match (lines.next().map(|l| &l.curve), lines.next()) {
        (Some(FormCurve::Circle { centre, radius }), None) => Some((centre, radius)),
        _ => None,
    }
}

/// A circle's corners, counter-clockwise, `segments` of them.
pub(super) fn circle_ring<'a>(
    (centre, radius): (&'a [Expr; 2], &'a Expr),
    segments: usize,
    num: &mut dyn FnMut(&'a Expr) -> Result<f64, String>,
) -> Result<Vec<P2>, String> {
    let (x, y, r) = (num(&centre[0])?, num(&centre[1])?, num(radius)?);
    if r <= 0.0 {
        return Err(format!("its circle's radius is {r}; it needs one above zero"));
    }
    let corner = |k: usize| (k as f64 * std::f64::consts::TAU / segments as f64).sin_cos();
    Ok((0..segments).map(corner).map(|(s, c)| P2(x + r * c, y + r * s)).collect())
}

/// The corners of one closed loop of straight lines, each starting where the one before it ended.
pub(super) fn corners<'a>(lines: &[&'a FormLine]) -> Option<Vec<&'a [Expr; 2]>> {
    if lines.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(lines.len());
    for (i, l) in lines.iter().enumerate() {
        let FormCurve::Line { start, end, turn: None } = &l.curve else { return None };
        let FormCurve::Line { start: next, .. } = &lines[(i + 1) % lines.len()].curve else { return None };
        if end != next {
            return None;
        }
        out.push(start);
    }
    Some(out)
}

/// A line or an arc as straight pieces, an arc's `sides` to a whole turn (at least one), a circle's all round: what a
/// form is built of, and what its loops are found from. It keeps its id and GUID.
pub(crate) fn chorded(l: &SketchLine, sides: usize) -> SketchLine {
    chorded_with(l, sides, false)
}

fn chorded_with(l: &SketchLine, sides: usize, nearest: bool) -> SketchLine {
    use crate::curves::Curve;
    let steps = |turn: f64| {
        let count = turn.abs() / 360.0 * sides as f64;
        let n = if nearest { count.round() } else { (count - 1e-9).ceil() };
        n.max(1.) as usize
    };
    let curve = match &l.curve {
        Curve::Poly { points, arcs, closed: false } if points.len() == 2 && arcs.first().is_some_and(|t| *t != 0.0) => {
            let ax = Axis::new(points[0], points[1], arcs[0]);
            let n = steps(arcs[0]);
            let len = ax.length();
            let mut pts: Vec<P2> = (0..n).map(|k| ax.at(len * k as f64 / n as f64, 0.0)).collect();
            pts[0] = points[0];
            pts.push(points[1]);
            Curve::Poly { points: pts, arcs: Vec::new(), closed: false }
        }
        Curve::Circle { centre, radius } => {
            let ring = (0..sides)
                .map(|k| (k as f64 * std::f64::consts::TAU / sides as f64).sin_cos())
                .map(|(s, c)| P2(centre.0 + radius * c, centre.1 + radius * s))
                .collect();
            Curve::Poly { points: ring, arcs: Vec::new(), closed: true }
        }
        other => other.clone(),
    };
    SketchLine { curve, ..l.clone() }
}

/// The most edges of other forms a sketch snaps to and picks.
pub const MAX_EDGES: usize = 20_000;

/// How far a reference plane's trace runs either way across a sketch's plane, mm: past anything an object holds.
const TRACE: f64 = 100_000.0;

/// How far apart, degrees, two faces of a solid turn at an edge for it to be one of its edges as drawn: less, and it is a
/// facet of a curved surface or a cap's diagonal.
const CREASE: f64 = 20.0;

/// What a sketch on a plane snaps to and picks (F5), in that plane's own axes: the traces of the object's reference planes
/// across it (lines with no ends), and the edges of its other forms and its reference lines, as seen square on to it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Targets {
    pub traces: Vec<(P2, P2)>,
    pub segments: Vec<(P2, P2)>,
}

/// The edges of solid `tris` as drawn: where two faces meet at more than [`CREASE`], or where a face has no neighbour.
pub fn creases(tris: &[[crate::view3d::P3; 3]]) -> Vec<(crate::view3d::P3, crate::view3d::P3)> {
    use crate::view3d::{P3, cross, dot};
    use std::collections::HashMap;
    let key = |p: &P3| p.map(|x| (x * 1e3).round() as i64);
    // Each edge by its ends to the micron: its ends, and the normals of the faces that share it.
    type Shared = (P3, P3, Vec<P3>);
    let mut edges: HashMap<([i64; 3], [i64; 3]), Shared> = HashMap::new();
    for t in tris {
        let n = cross(std::array::from_fn(|i| t[1][i] - t[0][i]), std::array::from_fn(|i| t[2][i] - t[0][i]));
        let len = dot(n, n).sqrt();
        if len <= 1e-12 {
            continue;
        }
        let n = n.map(|x| x / len);
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let (ka, kb) = (key(&a), key(&b));
            if ka == kb {
                continue;
            }
            let id = if ka < kb { (ka, kb) } else { (kb, ka) };
            edges.entry(id).or_insert_with(|| (a, b, Vec::new())).2.push(n);
        }
    }
    let crease = CREASE.to_radians().cos();
    let mut out: Vec<(P3, P3)> = edges
        .into_values()
        .filter(|(_, _, ns)| match ns.as_slice() {
            [a, b] => dot(*a, *b) < crease,
            _ => true,
        })
        .map(|(a, b, _)| (a, b))
        .collect();
    out.sort_by(|x, y| {
        x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal).then(x.1.partial_cmp(&y.1).unwrap_or(std::cmp::Ordering::Equal))
    });
    out.truncate(MAX_EDGES);
    out
}

impl super::ObjectDefinition {
    /// The edges of its forms but `skip` (the one being sketched again), sized by `values`, in its own axes, and its
    /// reference lines and the lines its reference planes were drawn as: what Pick Lines picks in {3D}.
    pub fn edges_3d(
        &self,
        values: &std::collections::BTreeMap<String, super::Val>,
        skip: Option<usize>,
    ) -> Vec<(crate::view3d::P3, crate::view3d::P3)> {
        let mut read = std::collections::HashMap::new();
        let mut out: Vec<(crate::view3d::P3, crate::view3d::P3)> = Vec::new();
        for i in (0..self.forms.len()).filter(|i| Some(*i) != skip) {
            if let Ok(Some(piece)) = self.solid(i, values, &mut read) {
                out.extend(creases(&piece.tris));
            }
            if out.len() >= MAX_EDGES {
                break;
            }
        }
        out.extend(self.lines.iter().map(|l| (l.start, l.end)));
        out.extend(self.planes.iter().filter(|p| !p.datum()).map(|p| (p.start, p.end)));
        out.truncate(MAX_EDGES);
        out
    }

    /// What a sketch on `host` snaps to, in its axes ([`Targets`]): each reference plane's trace across it (none for one
    /// parallel to it), and the other forms' edges and the reference lines seen square on to it (none for one square to it).
    pub fn sketch_targets(
        &self,
        values: &std::collections::BTreeMap<String, super::Val>,
        host: &super::PlaneRef,
        skip: Option<usize>,
    ) -> Targets {
        let Ok(f) = self.frame(host) else { return Targets::default() };
        let mut t = Targets::default();
        t.traces.extend(self.planes.iter().filter_map(|plane| trace_across(&f, &plane.frame())));
        for (a, b) in self.edges_3d(values, skip) {
            let ((p, _), (q, _)) = (f.local(a), f.local(b));
            if p.dist(q) > TOL {
                t.segments.push((p, q));
            }
        }
        t
    }
}

/// Where plane `g` crosses plane `f`: its trace, in `f`'s axes, running [`TRACE`] either way; none where they are parallel.
pub fn trace_across(f: &super::Frame, g: &super::Frame) -> Option<(P2, P2)> {
    use crate::view3d::{cross, dot};
    let d = cross(f.z, g.z);
    let dd = dot(d, d);
    if dd < 1e-12 {
        return None;
    }
    // The point of both planes nearest the object's origin, and the way their crossing runs.
    let (h1, h2) = (dot(f.z, f.origin), dot(g.z, g.origin));
    let (a, b) = (cross(g.z, d), cross(d, f.z));
    let p0: crate::view3d::P3 = std::array::from_fn(|i| (h1 * a[i] + h2 * b[i]) / dd);
    let (q, _) = f.local(p0);
    let u = P2(dot(d, f.x), dot(d, f.y)).unit();
    Some((q - u * TRACE, q + u * TRACE))
}

/// Edge `(a, b)` of the object seen square on to plane `f`: its ends in the plane's axes, or why it has no line there.
pub fn on_plane(f: &super::Frame, (a, b): (crate::view3d::P3, crate::view3d::P3)) -> Result<(P2, P2), String> {
    let ((p, _), (q, _)) = (f.local(a), f.local(b));
    // Square to the plane as a way, however long: a line along what it faces, or of no length.
    let d: crate::view3d::P3 = std::array::from_fn(|i| b[i] - a[i]);
    let len = crate::view3d::dot(d, d).sqrt();
    if len <= 1e-9 || p.dist(q) <= len * 1e-6 {
        return Err("it runs square to the work plane: it has no line on it".into());
    }
    Ok((p, q))
}
