//! Dimensions in 3D views (`Element::Dimension3D`), as Revit's aligned dimension in a 3D view: how far apart two points of
//! the model are, or a point and an edge, or two parallel edges (square to them). It draws as its dimension type says: a
//! witness line from each end of what it measures to its line, which runs through a point picked off it, a tick at each end
//! and its number lettered along it, over the picture (nothing hides it). The core works out what it measures and draws it,
//! in pixels through a camera, as [`Mark`]s: painted into the processor's picture ([`paint`]), lines on a sheet, and what a
//! front end draws over the graphics card's picture; a front end only picks ([`pick`], [`line_through`]).

use crate::font;
use crate::graphics::Look;
use crate::ids::Key;
use crate::model::{Dimension3D, Element, Id, Model, Ref3};
use crate::render::{Drawing, Part, Prim, Rgb};
use crate::view3d::{Camera, Image, P3, add, dot, mul, sub, unit};

/// Pixels a millimetre of paper takes on a screen of 96 dots an inch: how big a dimension's ticks and number are on screen.
pub const SCREEN: f64 = 96.0 / 25.4;

/// A line a dimension draws, in pixels of the picture (y down): its points, how wide and in what colour, and whose it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub owner: Id,
    pub pts: Vec<(f32, f32)>,
    pub width: f32,
    pub color: Rgb,
    pub number: u8,
    pub filled: bool,
}

impl Mark {
    pub(crate) fn draw(self, drawing: &mut Drawing) {
        drawing.own(Some(self.owner));
        let part = if self.number == 0 { Part::Projection } else { Part::IndexedPen(self.number) };
        let prev = std::mem::replace(&mut drawing.part, part);
        if self.filled {
            drawing.push(Prim::Fill { rings: vec![self.pts], color: self.color, alpha: 255 });
        } else {
            drawing.push(Prim::Line { pts: self.pts, width: self.width, color: self.color, dash: None, closed: false });
        }
        drawing.part = prev;
    }
}

/// The foot of the square from `p` to the line through edge `e`.
fn foot(p: P3, [a, b]: [P3; 2]) -> P3 {
    let d = sub(b, a);
    let l = dot(d, d);
    if l <= 1e-12 { a } else { add(a, mul(d, dot(sub(p, a), d) / l)) }
}

fn dist(a: P3, b: P3) -> f64 {
    let d = sub(b, a);
    dot(d, d).sqrt()
}

/// The two points `d` measures between: its first reference's and its second's; to an edge, the foot of the square to it.
pub fn measured(d: &Dimension3D) -> (P3, P3) {
    ends(d.refs)
}

/// The two points a dimension of references `a` and `b` measures between, as [`measured`] says.
pub fn ends([a, b]: [Ref3; 2]) -> (P3, P3) {
    match (a.edge, b.edge) {
        (_, Some(e)) => (a.at, foot(a.at, e)),
        (Some(e), None) => (foot(b.at, e), b.at),
        (None, None) => (a.at, b.at),
    }
}

/// How long `d` is, mm.
pub fn length(d: &Dimension3D) -> f64 {
    let (p, q) = measured(d);
    dist(p, q)
}

#[derive(Clone, Copy)]
pub(crate) struct ObjectFrame {
    origin: P3,
    axes: [P3; 3],
    extent: [P3; 2],
}

impl ObjectFrame {
    pub(crate) fn new(m: &Model, c: &crate::model::Component, points: &[P3]) -> Option<Self> {
        let placed = m.component_placement(c);
        let mut axes = placed.axes;
        if c.mirrored {
            axes[1] = mul(axes[1], -1.)
        }
        let mut frame = Self { origin: placed.origin, axes, extent: [[0.; 3]; 2] };
        frame.extent = crate::view3d::bounds(points.iter().map(|&p| frame.local(p)))?;
        Some(frame)
    }
    fn local(&self, p: P3) -> P3 {
        self.axes.map(|v| dot(v, sub(p, self.origin)))
    }
    fn world(&self, p: P3) -> P3 {
        self.axes.into_iter().zip(p).fold(self.origin, |pos, (v, t)| add(pos, mul(v, t)))
    }
}

pub(crate) struct HostGeometry {
    pub bounds: [P3; 2],
    pub frame: Option<ObjectFrame>,
}

type Bounds = std::collections::BTreeMap<Id, HostGeometry>;

/// A line or a fill is drawn in the axes of its view. Elevation values
/// are already in model millimetres, not coordinates on the layout.
fn drawing_axes(m: &Model, view: crate::ids::Guid) -> [P3; 2] {
    if let Some(Element::View3D(v)) = m.elements.get(view)
        && let Some(axes) = v.document.as_ref().and_then(|d| d.axes)
    {
        return axes;
    }
    [[1., 0., 0.], [0., 1., 0.]]
}

fn drawn_curve(e: &Element, key: crate::ids::Guid) -> Option<(crate::ids::Guid, &crate::curves::Curve)> {
    match e {
        Element::DetailLine(l) => Some((l.view, &l.curve)),
        Element::FilledRegion(r) => Some((r.view, &r.sketch.iter().find(|s| s.guid == key)?.curve)),
        _ => None,
    }
}

fn drawing_snap(m: &Model, e: &Element, owner: crate::ids::Guid, p: P3) -> Option<crate::model::WitnessAttachment> {
    let candidate = |view, line: crate::ids::Guid, curve: &crate::curves::Curve| {
        let [u, v] = drawing_axes(m, view);
        let q = crate::geom::P2(dot(p, u), dot(p, v));
        let (parameter, distance) = curve.nearest(q);
        let point = curve.at(parameter);
        (!line.is_nil() && distance <= 0.05 && point.dist(q) <= 0.05).then_some(crate::model::WitnessAttachment::Drawing {
            line,
            parameter,
            point,
        })
    };
    match e {
        Element::DetailLine(l) => candidate(l.view, owner, &l.curve),
        Element::FilledRegion(r) => r.sketch.iter().find_map(|s| candidate(r.view, s.guid, &s.curve)),
        _ => None,
    }
}

impl HostGeometry {
    // Voids have no visible solid. A dimension can still refer to the
    // opening itself, including an arch without a frame or door leaf.
    pub(crate) fn without_solid(m: &Model, e: &Element) -> Option<Self> {
        let mut frame = None;
        let points: Vec<P3> = match e {
            Element::DetailLine(l) => [l.curve.start(), l.curve.end()].map(|p| [p.0, p.1, 0.]).to_vec(),
            Element::FilledRegion(r) => r.sketch.iter().flat_map(|s| [s.start(), s.end()]).map(|p| [p.0, p.1, 0.]).collect(),
            Element::Component(c) => {
                let points: Vec<_> = m.face_voids(c).into_iter().flatten().flatten().collect();
                frame = ObjectFrame::new(m, c, &points);
                points
            }
            Element::Window(o) | Element::Door(o) => {
                let placed = m.opening_placement(o)?;
                let mut points: Vec<_> = m.opening_voids(e).into_iter().flatten().flatten().collect();
                if points.is_empty() {
                    let dims = m.opening_type(e)?;
                    let depth = m.thickness(m.wall(o.host)?);
                    for sx in [-0.5, 0.5] {
                        for sy in [-0.5, 0.5] {
                            for z in [0., dims.height] {
                                points.push(placed.place([sx * dims.width, sy * depth, z]));
                            }
                        }
                    }
                }
                let mut local = ObjectFrame { origin: placed.origin, axes: placed.axes, extent: [[0.; 3]; 2] };
                if local.axes[2][0].abs() < 1e-8 && local.axes[2][1].abs() < 1e-8 {
                    local.extent = crate::view3d::bounds(points.iter().map(|&p| local.local(p)))?;
                    frame = Some(local);
                }
                points
            }
            _ => return None,
        };
        let bounds = crate::view3d::bounds(points.into_iter())?;
        Some(Self { bounds, frame })
    }
}

impl HostGeometry {
    pub(crate) fn anchor(&self, m: &Model, element: crate::ids::Guid, p: P3) -> crate::model::DimensionHost {
        use crate::model::WitnessAttachment;
        // Match only the exact corner, never a nearby edge or a different
        // host. The sketch line keeps its identity across boundary edits.
        let attachment = match m.elements.get(element) {
            Some(Element::Floor(f)) => {
                let q = crate::geom::P2(p[0], p[1]);
                f.sketch.iter().find_map(|s| {
                    if s.guid.is_nil() {
                        return None;
                    }
                    [s.start(), s.end()].into_iter().enumerate().find_map(|(i, vertex)| {
                        (vertex.dist(q) <= 0.05).then_some(WitnessAttachment::Boundary { line: s.guid, end: i == 1, vertex })
                    })
                })
            }
            Some(e @ (Element::DetailLine(_) | Element::FilledRegion(_))) => drawing_snap(m, e, element, p),
            Some(Element::Component(_) | Element::Door(_) | Element::Window(_)) => {
                self.frame.map(|frame| WitnessAttachment::Object { at: frame.local(p), extent: frame.extent })
            }
            _ => None,
        };
        crate::model::DimensionHost { element, bounds: self.bounds, attachment }
    }
}

fn extent_delta(point: P3, [old, end]: [P3; 2], [lo, hi]: [P3; 2]) -> P3 {
    std::array::from_fn(|j| {
        let extent = end[j] - old[j];
        let fraction = if extent > 1e-6 { ((point[j] - old[j]) / extent).clamp(0., 1.) } else { 0.5 };
        lo[j] - old[j] + fraction * (hi[j] - lo[j] - extent)
    })
}

fn current_bounds<'a>(m: &Model, dims: impl Iterator<Item = &'a Dimension3D>) -> Bounds {
    let ids =
        dims.filter_map(|d| d.chain.as_deref()).flat_map(|c| c.anchors.iter().flatten()).filter_map(|a| m.elements.id(a.element)).collect();
    crate::view3d::witness_geometry(m, &ids)
}

// Keep the dimension line in its construction plane. Each moving snap
// changes just the measured component along that line.
fn resolved(m: &Model, d: &Dimension3D, boxes: &Bounds) -> Dimension3D {
    let mut live = d.clone();
    if let Some(chain) = &mut live.chain {
        let direction = chain.axis.unwrap_or_else(|| unit(sub(d.refs[1].at, d.refs[0].at)));
        for (i, key) in chain.anchors.iter().enumerate() {
            let Some(a) = key else { continue };
            use crate::model::WitnessAttachment;
            let Some(k) = m.elements.id(a.element) else { continue };
            let Some(h) = boxes.get(&k) else { continue };
            let point = chain.origins[i];
            let mut delta = extent_delta(point, a.bounds, h.bounds);
            match a.attachment {
                Some(WitnessAttachment::Drawing { line, parameter, point: before }) => {
                    let Some((view, curve)) = m.elements.get(k).and_then(|e| drawn_curve(e, line)) else { continue };
                    let q = curve.at(parameter) - before;
                    let [u, v] = drawing_axes(m, view);
                    delta = add(mul(u, q.0), mul(v, q.1));
                }
                Some(WitnessAttachment::Boundary { line, end, vertex }) => {
                    if let Some(Element::Floor(f)) = m.elements.get(k)
                        && let Some(s) = f.sketch.iter().find(|s| s.guid == line)
                    {
                        let q = if end { s.end() } else { s.start() };
                        delta[0] = q.0 - vertex.0;
                        delta[1] = q.1 - vertex.1;
                    }
                }
                Some(WitnessAttachment::Object { at, extent }) => {
                    if let Some(frame) = h.frame {
                        delta = sub(frame.world(add(at, extent_delta(at, extent, frame.extent))), point);
                    }
                }
                None => {}
            }
            chain.origins[i] = add(point, delta);
            live.refs[i].at = add(d.refs[i].at, mul(direction, dot(delta, direction)));
        }
    }
    if let Some(c) = &mut live.chain
        && c.retained_measure.is_some()
        && (dist(live.refs[0].at, live.refs[1].at) - length(d)).abs() > 0.001
    {
        c.retained_measure = None;
    }
    live
}

pub(crate) fn live_length(m: &Model, d: &Dimension3D) -> f64 {
    if d.chain.is_none() {
        return length(d);
    }
    length(&resolved(m, d, &current_bounds(m, std::iter::once(d))))
}

/// Where its line runs: from over its first point to over its second, moved square off them to pass through `d.at`.
pub fn line(d: &Dimension3D) -> (P3, P3) {
    let (p, q) = measured(d);
    let u = unit(sub(q, p));
    let off = sub(d.at, p);
    let off = sub(off, mul(u, dot(off, u)));
    (add(p, off), add(q, off))
}

/// How far apart `a` and `b` are, and how far from `a` to `b` along x, y and z: what the Measure tool reads in a 3D view. Each
/// axis's is unsigned: it says how long, as a ruler does, and the picture says which way.
pub fn reading(a: P3, b: P3) -> (f64, P3) {
    let d = sub(b, a);
    (dot(d, d).sqrt(), d.map(f64::abs))
}

/// What a chain of points measures, as the Measure tool reads it in a 3D view: how long it is end to end (and back to its start,
/// `closed`), and, closed round three points or more that lie in one plane (within a millimetre), the area they enclose, mm².
pub fn chain_reading(points: &[P3], closed: bool) -> (f64, Option<f64>) {
    let n = points.len();
    let edge = |i: usize| (points[i], points[(i + 1) % n]);
    let edges = if closed { n } else { n.saturating_sub(1) };
    let total = (0..edges)
        .map(|i| {
            let (a, b) = edge(i);
            reading(a, b).0
        })
        .sum();
    if !closed || n < 3 {
        return (total, None);
    }
    // Newell's normal: its length is twice the area of a plane polygon, whichever way it faces.
    let mut normal = [0.0; 3];
    for i in 0..n {
        let (a, b) = edge(i);
        normal[0] += (a[1] - b[1]) * (a[2] + b[2]);
        normal[1] += (a[2] - b[2]) * (a[0] + b[0]);
        normal[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let twice = dot(normal, normal).sqrt();
    if !(twice.is_finite() && twice > 1e-9) {
        return (total, None);
    }
    let unit = mul(normal, 1.0 / twice);
    let off = dot(points[0], unit);
    let planar = points.iter().all(|p| (dot(*p, unit) - off).abs() <= 1.0);
    (total, planar.then_some(twice / 2.0))
}

/// Where a pick at pixel `at` through `cam` puts the line of a dimension from `p` to `q`: on the plane through them that
/// faces the camera most. None where the view runs along it.
pub fn line_through(cam: &Camera, p: P3, q: P3, at: (f64, f64)) -> Option<P3> {
    let u = unit(sub(q, p));
    let to = cam.toward(p);
    let n = unit(sub(to, mul(u, dot(to, u))));
    let on = cam.unproject(at);
    let (from, along) = match cam.eye() {
        Some(eye) => (eye, sub(on, eye)),
        None => (on, cam.toward(on)),
    };
    let k = dot(along, n);
    let t = dot(sub(p, from), n) / k;
    (k.abs() > 1e-9 && t.is_finite()).then(|| add(from, mul(along, t))).filter(|x| x.iter().all(|v| v.is_finite()))
}

/// What the 3D dimensions of `view` that `look` shows draw through `cam`, `mm` pixels to a millimetre of paper.
pub fn marks(m: &Model, view: impl Key, cam: &Camera, look: &Look, mm: f64) -> Vec<Mark> {
    projected_marks(m, view, &cam.projector(), look, mm, None)
}

pub(crate) fn draw_projected(m: &Model, view: impl Key, cam: &crate::view3d::Projector, look: &Look, mm: f64, paper: &mut Drawing) {
    projected_marks(m, view, cam, look, mm, Some(paper));
}

fn projected_marks(
    m: &Model,
    view: impl Key,
    cam: &crate::view3d::Projector,
    look: &Look,
    mm: f64,
    mut paper: Option<&mut crate::render::Drawing>,
) -> Vec<Mark> {
    let Some(g) = m.elements.guid(view) else { return Vec::new() };
    let lookup = m.lookup();
    let mut views = std::collections::BTreeSet::from([g]);
    if let Some(Element::View3D(v)) = m.elements.get(g)
        && let Some(doc) = &v.document
    {
        views.extend(lookup.rare("view3d").filter_map(|id| match m.elements.get(id) {
            Some(Element::View3D(v)) if v.document.as_ref().is_some_and(|d| d.source == doc.source) => Some(m.guid(id)),
            _ => None,
        }));
    }
    let mine = |id: Id, e: &'_ Element| match e {
        Element::Dimension3D(d) if views.contains(&d.view) && look.shows(id) => Some(id),
        _ => None,
    };
    // A dimension points at its view: the view's referrers, in the order of their ids, are its dimensions and more.
    let mut found: Vec<Id> = views.iter().flat_map(|key| lookup.referrers(key)).filter_map(|id| mine(id, m.elements.get(id)?)).collect();
    if views.len() > 1 {
        found.sort_unstable();
        found.dedup();
    }
    #[cfg(any(test, feature = "oracles"))]
    assert_eq!(
        found,
        m.elements.iter().filter_map(|(id, e)| mine(*id, e)).collect::<Vec<_>>(),
        "a 3D view's dimensions, from the lookup, aren't every one in it"
    );
    let dims: Vec<_> = found
        .into_iter()
        .filter_map(|id| match m.elements.get(id) {
            Some(Element::Dimension3D(d)) if !d.chain.as_ref().is_some_and(|c| c.detached) => Some((id, d)),
            _ => None,
        })
        .collect();
    let boxes = current_bounds(m, dims.iter().map(|(_, d)| *d));
    // A witness shared with the next visible span has just one slash and
    // no line extension. Derive this at view time so filtering and moving a
    // coincident pair can change which end is free.
    let mut starts = std::collections::BTreeMap::new();
    let mut ends = std::collections::BTreeMap::new();
    let mut space = Vec::new();
    let spans: Vec<_> = dims
        .into_iter()
        .filter_map(|(id, d)| {
            let live = resolved(m, d, &boxes);
            if let Some(chain) = &live.chain {
                if length(&live) <= 1e-5 {
                    return None;
                }
                starts.insert((chain.source, chain.witnesses[0]), space.len());
                ends.insert((chain.source, chain.witnesses[1]), space.len());
            }
            let t = number_type(m, &live);
            let (a, b) = line(&live);
            let ((x, y, _), (u, v, _)) = (cam.at(a), cam.at(b));
            let span = (x - u).hypot(y - v).max(1e-10);
            let direction = ((u - x) / span, (v - y) / span);
            let scale = cam.scale_at(mul(add(a, b), 0.5)) / mm;
            let manual = live.chain.as_ref().and_then(|c| c.label).map(|p| p.map(|n| n * scale));
            space.push(crate::dims::NumberSpace::new(&t, &number(m, &live, &t), span / mm, direction, manual));
            Some((id, live))
        })
        .collect();
    for ((_, live), slot) in spans.iter().zip(&mut space) {
        if let Some(c) = &live.chain {
            slot.adjacent = [ends.get(&(c.source, c.witnesses[0])).copied(), starts.get(&(c.source, c.witnesses[1])).copied()];
        }
    }
    crate::dims::NumberSpace::arrange(&mut space);
    let mut out = Vec::new();
    for ((id, live), slot) in spans.into_iter().zip(&space) {
        out.extend(projected(m, id, &live, cam, mm, Some(slot), paper.as_deref_mut()));
    }
    out
}

/// What dimension `d` (element `owner`, or one being placed) draws through `cam`, `mm` pixels to a millimetre of paper: its
/// witness lines, its line, its ticks and its number, as its type says. Nothing where an end of it is behind the eye.
pub fn marks_of(m: &Model, owner: Id, d: &Dimension3D, cam: &Camera, mm: f64) -> Vec<Mark> {
    projected(m, owner, d, &cam.projector(), mm, None, None)
}

fn number_type(m: &Model, d: &Dimension3D) -> crate::dims::DimensionType {
    let mut t = m.dimension_types.get(&d.type_name).cloned().unwrap_or_default();
    if let Some(style) = d.chain.as_ref().and_then(|c| c.lettering.as_ref()) {
        style.apply(&mut t);
    }
    t
}

fn number(m: &Model, d: &Dimension3D, t: &crate::dims::DimensionType) -> String {
    let readout = d.chain.as_ref().and_then(|c| c.retained_measure).unwrap_or_else(|| length(d));
    let mut text = t.length(m.units, m.decimals, readout);
    if let Some(c) = &d.chain {
        if text.len() > 3 && text.bytes().all(|v| v.is_ascii_digit()) {
            for i in (1..=(text.len() - 1) / 3).rev() {
                text.insert(text.len() - i * 3, '\u{00a0}');
            }
        }
        if let Some(value) = &c.value {
            text = crate::dims::custom_label(value, &text);
        }
    }
    text
}

fn projected(
    m: &Model,
    owner: Id,
    d: &Dimension3D,
    cam: &crate::view3d::Projector,
    mm: f64,
    slot: Option<&crate::dims::NumberSpace>,
    paper: Option<&mut crate::render::Drawing>,
) -> Vec<Mark> {
    let neighbours = slot.map_or([false; 2], |s| s.adjacent.map(|a| a.is_some()));
    let t = number_type(m, d);
    let set = m.pen_sets.sets.get(&m.pen_set(d.view));
    let inherited = d.chain.as_ref().and_then(|_| m.element_pen(owner));
    let weights = m.line_weights().at(m.units.default_scale());
    let pen = |p, number: u8| {
        let ink = set.and_then(|s| s.entry(if number == 0 { inherited? } else { number }));
        let [r, g, b] = ink.map_or(t.color, |s| s.rgb);
        let width = ink.map_or_else(|| weights.mm(p, true), |s| s.mm) * mm;
        (width.max(if paper.is_some() { 0.05 } else { 1. }) as f32, Rgb(r, g, b), number)
    };
    let line_pen = pen(t.line_pen, t.line_number);
    let marker_pen = pen(t.tick_pen, t.marker_number);
    let text_pen = pen(t.tick_pen, t.text_number);
    let (p, q) = measured(d);
    let (a, b) = line(d);
    let at = |x: P3| -> Option<(f64, f64)> {
        cam.line_in_front(x, x)?;
        let (x, y, _) = cam.at(x);
        (x.is_finite() && y.is_finite()).then_some((x, y))
    };
    let [wp, wq] = d.chain.as_ref().map_or([p, q], |c| c.origins);
    let (Some(sp), Some(sq), Some(sa), Some(sb)) = (at(wp), at(wq), at(a), at(b)) else { return Vec::new() };
    let v2 = |a: (f64, f64), b: (f64, f64)| (b.0 - a.0, b.1 - a.1);
    let len = |v: (f64, f64)| v.0.hypot(v.1);
    let norm = |v: (f64, f64), or: (f64, f64)| {
        let l = len(v);
        if l > 1e-6 { (v.0 / l, v.1 / l) } else { or }
    };
    // Along the line on screen, and square to it.
    let along = norm(v2(sa, sb), (1.0, 0.0));
    let across = (-along.1, along.0);
    // Project the plane's transverse axis independently. A screen-space
    // right angle would make an isometric slash point along the wrong axis.
    let transverse = d
        .chain
        .as_ref()
        .and_then(|chain| {
            let axis = chain.axis.unwrap_or_else(|| unit(sub(b, a)));
            let v = crate::view3d::cross(axis, chain.plane_normal?);
            let dir = norm(v2(sa, at(add(a, v))?), across);
            ((dir.0 * along.1 - dir.1 * along.0).abs() > 1e-6).then_some(dir)
        })
        .unwrap_or(across);
    let mut out = Vec::new();
    let mut put = |pts: Vec<(f64, f64)>, (width, color, number), filled| {
        let pts: Vec<(f32, f32)> = pts.into_iter().map(|(x, y)| (x as f32, y as f32)).collect();
        if pts.iter().all(|(x, y)| x.is_finite() && y.is_finite()) {
            out.push(Mark { owner, pts, width, color, number, filled });
        }
    };
    let plus = |a: (f64, f64), v: (f64, f64), k: f64| (a.0 + v.0 * k, a.1 + v.1 * k);
    // On a recovered chain the readout stays centred between the
    // surviving references. Archival ticks start at the first witness.
    // Once a host changes the span, resolved() clears the retained value.
    let retained = d.chain.as_ref().and_then(|c| c.retained_measure);
    let stop = retained.filter(|n| *n < dist(p, q)).and_then(|n| at(add(a, mul(unit(sub(b, a)), n)))).unwrap_or(sb);
    let witness = plus(sq, v2(sb, stop), 1.);
    // Witness lines, from a gap off what it measures to past its line; across it where the line runs over what it measures.
    for (i, (from, to)) in [(sp, sa), (witness, stop)].into_iter().enumerate() {
        if t.text_only {
            break;
        }
        if i == 0 && neighbours[0] {
            continue;
        }
        let off = v2(to, from);
        let dir = if t.witness == crate::dims::Witness::Short { transverse } else { norm(off, transverse) };
        if let Some((lo, hi)) = t.witness_span(len(off) / mm) {
            put(vec![plus(to, dir, lo * mm), plus(to, dir, hi * mm)], line_pen, false);
        }
    }
    let line_ext = t.line_extension * mm;
    let left = if neighbours[0] { sa } else { plus(sa, along, -line_ext) };
    let right = if neighbours[1] && retained.is_none() { stop } else { plus(stop, along, line_ext) };
    if !t.text_only {
        put(vec![left, right], line_pen, false);
    }
    // A tick at each end, as the type's.
    let size = t.tick_size * mm;
    for (i, (end, inward)) in [(sa, along), (stop, (-along.0, -along.1))].into_iter().enumerate() {
        if t.text_only {
            break;
        }
        if i == 0 && neighbours[0] && !t.tick.directional() {
            continue;
        }
        let axis = if t.tick.directional() { inward } else { along };
        let normal = if matches!(t.tick, crate::dims::Tick::Diagonal | crate::dims::Tick::HalfDiagonal) { transverse } else { across };
        t.tick.paths(size, |path, filled| {
            let pts = path.into_iter().map(|[x, y]| plus(plus(end, axis, x), normal, -y)).collect();
            put(pts, marker_pen, filled);
        });
    }
    // Its number, along the line, on the side of it away from what it measures, reading from the left.
    let text = number(m, d, &t);
    let h = t.text_size * mm;
    let read = if along.0 < -1e-9 || (along.0.abs() <= 1e-9 && along.1 > 0.0) { (-along.0, -along.1) } else { along };
    let up = (read.1, -read.0);
    // Keep the frame of the stored offset tied to the measured span.
    // A change of reading direction only rotates the lettering about its centre.
    let text_dir = if t.horizontal_text {
        (1., 0.)
    } else if t.read == crate::dims::Read::UpThenRight && read.1.abs() > read.0.abs() {
        (-read.0, -read.1)
    } else {
        read
    };
    let text_up = (text_dir.1, -text_dir.0);
    let away = norm(v2(sp, sa), (0.0, -1.0));
    let middle = ((sa.0 + sb.0) / 2.0, (sa.1 + sb.1) / 2.0);
    let centre_height = t.label_height() * mm;
    let off = centre_height - h * 0.5;
    let base = if away.0 * up.0 + away.1 * up.1 >= 0.0 { plus(middle, up, off) } else { plus(middle, up, -(off + h)) };
    let centre = if let Some(space) = slot.filter(|_| d.chain.is_some()) {
        let [x, y] = space.offset;
        plus(plus(middle, along, x * mm), up, y * mm)
    } else {
        plus(base, up, 0.5 * h)
    };
    let scale = cam.scale_at(mul(add(a, b), 0.5));
    if let Some(drawing) = paper {
        let ty = t.lettering();
        let layout = crate::text::layout(&ty, &text, &crate::text::styles(&ty, &text, false, &[]));
        // The stored centre is halfway up the printed capitals. Leading
        // and descenders belong to the layout box, not the dimension.
        let baseline = layout.lines.first().map_or(t.text_size, |line| line.baseline);
        if d.chain.is_some() {
            let point = |(x, y): (f64, f64)| (x as f32, y as f32);
            drawing.dimension_labels.push(crate::render::DimensionLabel {
                size: crate::render::DimensionLabel::size(layout.width, t.text_size, mm as f32, text_dir.1.atan2(text_dir.0) as f32),
                owner,
                segment: 0,
                text: text.clone(),
                centre: point(centre),
                station: point(middle),
                along: (along.0 * scale, along.1 * scale),
                above: (up.0 * scale, up.1 * scale),
            });
        }
        let at = plus(centre, text_up, baseline * mm - 0.5 * h);
        let (x, y) = plus(at, text_dir, -layout.width * mm * 0.5);
        let frame = crate::render::NoteFrame { at: (x as f32, y as f32), k: mm as f32, angle: text_dir.1.atan2(text_dir.0) as f32 };
        drawing.own(Some(owner));
        for mark in out.drain(..) {
            mark.draw(drawing);
        }
        crate::render::dimension_lettering(drawing, &t, &layout, frame, text_pen.1);
        return out;
    }
    let w = f64::from(font::width(&text, h as f32));
    let base = plus(centre, text_up, -0.5 * h);
    for stroke in font::strokes(&text, (-w / 2.0) as f32, 0.0, h as f32) {
        let pts = stroke.into_iter().map(|(x, y)| {
            let (x, y) = (f64::from(x), f64::from(y));
            (base.0 + text_dir.0 * x - text_up.0 * y, base.1 + text_dir.1 * x - text_up.1 * y)
        });
        put(pts.collect(), (text_pen.0.min(line_pen.0 + 1.0), text_pen.1, text_pen.2), false);
    }
    out
}

/// `marks` painted into `image`, each as wide as it says.
pub fn paint(image: &mut Image, marks: &[Mark]) {
    let (w, h) = (image.width as i64, image.height as i64);
    for mk in marks {
        // Dots and filled arrowheads are convex. Intersect the closed
        // outline with each pixel row, including the final return edge.
        if mk.filled && mk.pts.len() >= 3 {
            let y0 = mk.pts.iter().map(|p| p.1).fold(f32::INFINITY, f32::min).floor() as i64;
            let y1 = mk.pts.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max).ceil() as i64;
            for row in y0.max(0)..y1.min(h) {
                let y = row as f32 + 0.5;
                let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
                for (&(a, b), &(c, d)) in mk.pts.iter().zip(mk.pts.iter().cycle().skip(1)) {
                    if (b <= y) != (d <= y) {
                        let x = a + (c - a) * ((y - b) / (d - b));
                        lo = lo.min(x);
                        hi = hi.max(x);
                    }
                }
                let start = ((lo - 0.5).ceil() as i64).clamp(0, w);
                let stop = ((hi - 0.5).ceil() as i64).clamp(0, w);
                if start < stop
                    && let Some(pixels) = image.rgba.get_mut((4 * (row * w + start)) as usize..(4 * (row * w + stop)) as usize)
                {
                    for pixel in pixels.as_chunks_mut::<4>().0 {
                        pixel[..3].copy_from_slice(&[mk.color.0, mk.color.1, mk.color.2]);
                    }
                }
            }
            continue;
        }
        let r = (f64::from(mk.width) / 2.0).max(0.5);
        let reach = r.ceil() as i64;
        for seg in mk.pts.windows(2) {
            let [(x0, y0), (x1, y1)] = [seg[0], seg[1]].map(|(x, y)| (f64::from(x), f64::from(y)));
            // A quarter of a pixel apart, so a slanting line misses none of the pixels it crosses.
            let steps = (((x1 - x0).hypot(y1 - y0) * 4.0).ceil() as usize).clamp(1, 1 << 18);
            for k in 0..=steps {
                let t = k as f64 / steps as f64;
                let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
                for dy in -reach..=reach {
                    for dx in -reach..=reach {
                        let (px, py) = (x.floor() as i64 + dx, y.floor() as i64 + dy);
                        // The pixel the point is in, and those whose middles are within the line's half width.
                        let near = (dx, dy) == (0, 0) || ((px as f64 + 0.5 - x).powi(2) + (py as f64 + 0.5 - y).powi(2)).sqrt() <= r;
                        if near && (0..w).contains(&px) && (0..h).contains(&py) {
                            let at = 4 * (py as usize * w as usize + px as usize);
                            if let Some(c) = image.rgba.get_mut(at..at + 3) {
                                c.copy_from_slice(&[mk.color.0, mk.color.1, mk.color.2]);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn hits(marks: &[Mark], at: (f64, f64), reach: f64) -> impl Iterator<Item = (Id, f64)> + '_ {
    use crate::geom::{P2, dist_to_segment};
    let point = |(x, y): (f32, f32)| P2(x.into(), y.into());
    marks.iter().flat_map(move |mk| {
        mk.pts.windows(2).filter_map(move |s| {
            let distance = dist_to_segment(P2(at.0, at.1), point(s[0]), point(s[1]));
            (distance <= reach).then_some((mk.owner, distance))
        })
    })
}

/// The dimension whose marks pass nearest pixel `at`, within `reach` pixels.
pub fn pick(marks: &[Mark], at: (f64, f64), reach: f64) -> Option<Id> {
    hits(marks, at, reach).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id)
}

/// Each dimension under the pointer, nearest mark first, in the same order as ordinary picking.
pub fn pick_all(marks: &[Mark], at: (f64, f64), reach: f64) -> Vec<Id> {
    let mut hits: Vec<_> = hits(marks, at, reach).collect();
    hits.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut seen = std::collections::BTreeSet::new();
    hits.into_iter().map(|(id, _)| id).filter(|id| seen.insert(*id)).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::engine::Session;
    use crate::view3d::Scene;

    fn boxed() -> Session {
        let mut s = Session::new();
        s.script(r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}"#).unwrap();
        s
    }

    fn run(s: &mut Session, c: &str, p: Value) -> Value {
        s.execute(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
    }

    /// The south wall's outer top corners, its line 1500 mm south of them at the ground.
    fn across_the_south_wall(s: &mut Session) -> Id {
        let d = run(s, "dimension_3d", json!({"refs": [{"at": [-100, -100, 3000]}, {"at": [8100, -100, 3000]}], "at": [4000, -1600, 0]}));
        assert_eq!(d["length"], 8200.0);
        d["id"].as_u64().unwrap()
    }

    fn the(s: &Session, id: Id) -> &Dimension3D {
        match s.model.elements.get(id) {
            Some(Element::Dimension3D(d)) => d,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_dimension_in_a_3d_view_measures_between_points_or_square_to_an_edge_and_reports_its_length() {
        let mut s = boxed();
        let id = across_the_south_wall(&mut s);
        let e = crate::element_json(&s.model, id);
        assert_eq!((e["category"].as_str(), e["length"].as_f64()), (Some("dimension3d"), Some(8200.0)));
        assert_eq!(s.model.elements.id(the(&s, id).view), s.model.default_3d(), "kept by the default 3D view, made for it");
        // A point to an edge: square to the edge's line, the north wall's top.
        let d = run(
            &mut s,
            "dimension_3d",
            json!({"refs": [{"at": [0, 0, 0]}, {"at": [3000, 6000, 3000], "edge": [[0, 6000, 3000], [8000, 6000, 3000]]}], "at": [0, 3000, 4000]}),
        );
        assert_eq!(d["length"], 6708.2, "the hypotenuse of 6000 north and 3000 up");
        // Two parallel edges: how far apart they are.
        let d = run(
            &mut s,
            "dimension_3d",
            json!({"refs": [{"at": [1000, 0, 3000], "edge": [[0, 0, 3000], [8000, 0, 3000]]}, {"at": [5000, 6000, 3000], "edge": [[0, 6000, 3000], [8000, 6000, 3000]]}],
                   "at": [-500, 3000, 3000]}),
        );
        assert_eq!(d["length"], 6000.0);
        // Refused: nothing between them, a plan as its view, a point out of the project.
        let refused = [
            json!({"refs": [{"at": [0, 0, 0]}, {"at": [0, 0, 0]}], "at": [0, 0, 100]}),
            json!({"refs": [{"at": [0, 0, 0]}, {"at": [1000, 0, 0]}], "at": [0, 0, 100], "view": "Level 1"}),
            json!({"refs": [{"at": [0, 0, 0]}, {"at": [1e12, 0, 0]}], "at": [0, 0, 100]}),
            json!({"refs": [{"at": [0, 0, 0]}], "at": [0, 0, 100]}),
        ];
        let before = s.model.elements.len();
        for p in refused {
            assert!(s.execute("dimension_3d", &p).is_err(), "{p}");
        }
        assert_eq!(s.model.elements.len(), before);
        // A move takes it along; its view deleted takes it too.
        run(&mut s, "move", json!({"ids": [id], "by": [0, 1000]}));
        assert_eq!(the(&s, id).refs[0].at, [-100.0, 900.0, 3000.0]);
        let view = s.model.default_3d().unwrap();
        run(&mut s, "delete", json!({"ids": [view]}));
        assert!(s.model.elements.values().all(|e| !matches!(e, Element::Dimension3D(_))));
    }

    #[test]
    fn its_line_and_number_are_painted_into_the_processors_picture_where_the_camera_sees_them() {
        let mut s = boxed();
        let id = across_the_south_wall(&mut s);
        let m = &s.model;
        let view = m.default_3d().unwrap();
        let (scene, look) = (Scene::new(m), Look::of_3d(m));
        let cam = scene.fit_in(crate::view3d::AZIMUTH, crate::view3d::ELEVATION, 800, 600, &look);
        let (a, b) = line(the(&s, id));
        // Its line, a third of the way along: off the model, where the picture is paper.
        let along = add(a, mul(sub(b, a), 1.0 / 3.0));
        for cam in [cam, cam.orbit(40.0, 10.0)] {
            let mut image = scene.render_in(&cam, &[], &look);
            let (x, y, _) = cam.project(along);
            assert_eq!(image.color(x, y), Rgb(255, 255, 255), "nothing there before");
            let marks = marks(m, view, &cam, &look, SCREEN);
            assert!(marks.len() > 6, "witness lines, its line, ticks and letters: {}", marks.len());
            paint(&mut image, &marks);
            assert_eq!(image.color(x, y), Rgb(0, 0, 0), "its line, in its type's colour, where the camera sees it");
            assert_eq!(pick(&marks, (x + 1.0, y - 1.0), 6.0), Some(id), "picked where it's drawn");
        }
        // The render of the view has it.
        let with = run(&mut s, "render", json!({"view": "{3D}"}))["pngBase64"].as_str().map(String::from);
        run(&mut s, "delete", json!({"ids": [id]}));
        let without = run(&mut s, "render", json!({"view": "{3D}"}))["pngBase64"].as_str().map(String::from);
        assert_ne!(with, without, "the 3D view's PNG draws it");
        // Hidden with the Dimensions category in the view's Visibility/Graphics.
        let id = across_the_south_wall(&mut s);
        run(&mut s, "graphics", json!({"view": "{3D}", "hide": ["dimension"]}));
        let m = &s.model;
        assert!(marks(m, view, &cam, &Look::of_3d(m), SCREEN).iter().all(|mk| mk.owner != id));
    }

    #[test]
    fn a_3d_views_dimension_prints_on_the_sheet_that_holds_the_view() {
        let mut s = boxed();
        let sheet = run(&mut s, "sheet", json!({}))["id"].as_u64().unwrap();
        let id = across_the_south_wall(&mut s);
        let view = s.model.default_3d().unwrap();
        run(&mut s, "place", json!({"sheet": sheet, "view": view}));
        let paper = s.model.sheet(sheet).unwrap().paper().unwrap();
        // The sheet's lines, and the strokes of its PDF page.
        let strokes = |s: &Session| {
            let d = crate::sheet::draw(&s.model, sheet).unwrap();
            let lines = d.prims.iter().filter(|p| matches!(p, crate::render::Prim::Line { .. })).count();
            (lines, crate::pdf::contents(&d, paper).0.lines().filter(|l| *l == "S").count())
        };
        let (lines, with) = strokes(&s);
        run(&mut s, "delete", json!({"ids": [id]}));
        let (fewer, without) = strokes(&s);
        assert!(lines - fewer > 6, "its witness lines, line, ticks and letters on the sheet: {}", lines - fewer);
        assert_eq!(with - without, lines - fewer, "each a stroke of the sheet's PDF");
    }
}

#[cfg(test)]
mod chain {
    use super::chain_reading;

    #[test]
    fn a_closed_chain_in_one_plane_has_an_area_and_one_out_of_it_none() {
        // A 4 m by 3 m rectangle up a wall: 14 m round, 12 m².
        let wall = [[0.0, 0.0, 0.0], [4000.0, 0.0, 0.0], [4000.0, 0.0, 3000.0], [0.0, 0.0, 3000.0]];
        assert_eq!(chain_reading(&wall, false), (11000.0, None), "open: no area, and no way back");
        let (total, area) = chain_reading(&wall, true);
        assert_eq!(total, 14000.0);
        assert!((area.unwrap_or_default() - 12e6).abs() < 1e-3);
        let bent = [[0.0, 0.0, 0.0], [4000.0, 0.0, 0.0], [4000.0, 500.0, 3000.0], [0.0, 0.0, 3000.0]];
        assert_eq!(chain_reading(&bent, true).1, None, "not in one plane");
    }
}
