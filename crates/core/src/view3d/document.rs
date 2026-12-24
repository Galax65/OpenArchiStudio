//! A live projection of part of the building. A document may feed several
//! saved views. Each drawing clips the projection in its own paper frame.
use super::{Camera, P3, Projector, Scene, add, cross, dot, mul, sub, unit, within};
use crate::{
    geom::P2,
    graphics::{Look, VisualStyle},
    model::{Element, Guid, Id, Model, View3D},
    render::{Drawing, Prim, Rgb, View},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(super) mod sun;
mod surfaces;

// Different shelves, backs and joints can share a projected axis even
// when their 3D edges are unrelated. Paint coincident hidden segments once.
// Restarting the dash phase at every occluder makes a dashed line solid.
#[derive(Default)]
struct HiddenEdges {
    axis_tolerance: f64,
    runs: BTreeMap<i32, Vec<Endpoint>>,
}

#[derive(Clone, Copy)]
struct Endpoint {
    offset: f64,
    station: f64,
    point: ScreenPoint,
    // Visible contours mask the hidden runs on this axis.
    owner: Option<Id>,
    start: bool,
}

impl HiddenEdges {
    fn record(&mut self, owner: Option<Id>, [a, b]: [P3; 2], start: f64, end: f64) {
        let [dx, dy, _] = sub(b, a);
        let len = dx.hypot(dy);
        if len * (end - start) <= 1e-4 {
            return;
        }
        // Orient horizontal runs to the right and vertical runs upwards.
        let flip = if dx.abs() >= dy.abs() { dx < 0. } else { dy > 0. };
        let m = if flip { -len } else { len };
        let (x, y) = (dx / m, dy / m);
        // A tiny tilt between nominally parallel parts must not change
        // the distance key by the tilt times the distance to the origin.
        // Use the common direction of the bin, and measure at the midpoint.
        let quarter = std::f64::consts::FRAC_PI_2;
        let angle = (y.atan2(x) / quarter * 200_000.).round() as i32;
        let (sin, cos) = (f64::from(angle) * quarter / 200_000.).sin_cos();
        let offset = ((a[1] + b[1]) * cos - (a[0] + b[0]) * sin) * 0.5;
        let station = a[0] * cos + a[1] * sin;
        let (l, r) = if flip { (end, start) } else { (start, end) };
        let ends = self.runs.entry(angle).or_default();
        for (u, start) in [(l, true), (r, false)] {
            ends.push(Endpoint {
                offset,
                station: station + u * (dx * cos + dy * sin),
                point: ((a[0] + u * dx) as f32, (a[1] + u * dy) as f32),
                owner,
                start,
            });
        }
    }

    fn lines(self) -> Vec<(Id, [ScreenPoint; 2])> {
        let mut lines = Vec::new();
        let tol = self.axis_tolerance.max(1e-4);
        for ends in self.runs.into_values() {
            // A visible stroke masks nearby hidden edges within the flush
            // tolerance. Distinct hidden edges use the tighter visibility
            // threshold, so a nearby parallel run keeps its own dash phase.
            let (mut visible, mut hidden): (Vec<_>, Vec<_>) = ends.into_iter().partition(|e| e.owner.is_none());
            let order = |a: &Endpoint, b: &Endpoint| a.offset.total_cmp(&b.offset);
            visible.sort_unstable_by(order);
            hidden.sort_unstable_by(order);
            let mut rest = hidden.as_slice();
            let mut axis = Vec::new();
            while let Some(anchor) = rest.first() {
                let tight = (tol * 0.1).max(1e-4);
                let mut n = rest.partition_point(|e| e.offset - anchor.offset <= tight);
                // Seen edge-on, a slightly skewed panel can contribute both
                // its near and far edge. Follow coincident ends of the same
                // body across neighbouring axes, never beyond the flush band.
                let limit = rest.partition_point(|e| e.offset - anchor.offset <= tol);
                if n < limit {
                    let mut ends = Vec::new();
                    while n < limit {
                        let next = n + rest[n..limit].partition_point(|e| e.offset - rest[n].offset <= tight);
                        ends.clear();
                        ends.extend_from_slice(&rest[..n]);
                        ends.sort_unstable_by(|a, b| a.owner.cmp(&b.owner).then(a.station.total_cmp(&b.station)));
                        if !rest[n..next].iter().any(|e| {
                            let i = ends.partition_point(|p| p.owner < e.owner || p.owner == e.owner && p.station < e.station - tol);
                            ends[i..].iter().take_while(|p| p.owner == e.owner && p.station <= e.station + tol).any(|p| p.start == e.start)
                        }) {
                            break;
                        }
                        n = next;
                    }
                }
                let lo = visible.partition_point(|e| e.offset < anchor.offset - tol);
                let hi = visible.partition_point(|e| e.offset <= anchor.offset + tol);
                axis.clear();
                axis.extend_from_slice(&rest[..n]);
                axis.extend_from_slice(&visible[lo..hi]);
                Self::sweep(&mut axis, tol, &mut lines);
                rest = &rest[n..];
            }
        }
        lines
    }

    fn sweep(ends: &mut [Endpoint], tol: f64, lines: &mut Vec<(Id, [ScreenPoint; 2])>) {
        ends.sort_unstable_by(|a, b| a.station.total_cmp(&b.station).then(a.owner.cmp(&b.owner)));
        let mut ends = &*ends;
        // Sweep coincident strokes once. A visible interval breaks
        // the pattern, changes of hidden depth or multiplicity do not.
        let mut visible = 0;
        let mut hidden = BTreeMap::<Id, i32>::new();
        let mut first = None;
        while let Some(first_end) = ends.first() {
            let count = ends.partition_point(|e| e.station - first_end.station <= tol);
            let group = &ends[..count];
            ends = &ends[count..];
            for e in group {
                let delta = if e.start { 1 } else { -1 };
                if let Some(owner) = e.owner {
                    let count = hidden.entry(owner).or_default();
                    *count += delta;
                    if *count == 0 {
                        hidden.remove(&owner);
                    }
                } else {
                    visible += delta;
                }
            }
            if visible == 0
                && let Some(&owner) = hidden.keys().next()
            {
                first.get_or_insert((owner, group[0].point));
            } else if let Some((owner, point)) = first.take() {
                lines.push((owner, [point, group[0].point]));
            }
        }
    }

    fn draw(self, m: &Model, k: &Projector, drawing: &mut Drawing, dash: Option<Vec<f32>>, density: f32, dotted: bool) {
        let mut lines = self.lines();
        // Keep nominally axial runs axial. A microscopic slope switches
        // PDF viewers from a crisp hairline to subpixel coverage.
        for (_, [a, b]) in &mut lines {
            let fuzz = 0.001 * density;
            if (a.0 - b.0).abs() < fuzz {
                a.0 = (a.0 + b.0) * 0.5;
                b.0 = a.0;
            }
            if (a.1 - b.1).abs() < fuzz {
                a.1 = (a.1 + b.1) * 0.5;
                b.1 = a.1;
            }
        }
        let width = 0.1 * density;
        let color = Rgb(0, 0, 0);
        for (owner, mut pts) in hidden_paths(&lines, dash.is_some()) {
            drawing.own(Some(owner));
            if !dotted
                && pts.len() > 2
                && let Some(&[on, off]) = dash.as_deref()
                && let Some(path) = tangent_path(m, k, owner, &pts, on + off)
            {
                for edge in path.windows(2) {
                    drawing.balanced_dashes(edge, dash.as_deref(), width, color, None);
                }
                continue;
            }
            if !dotted
                && pts.len() > 2
                && let Some(&[on, off]) = dash.as_deref()
                && dash_curve(drawing, &pts, on, off, width, color)
            {
                continue;
            }
            if !dotted && drawing.balanced_dashes(&pts, dash.as_deref(), width, color, None) {
                continue;
            }
            let closed = pts.len() > 3 && pts.first() == pts.last();
            let mut pattern = dash.clone();
            if closed {
                // Fit a whole number of periods around the ring. Leave
                // the ink length alone and distribute the residual over gaps.
                if let Some([on, off]) = pattern.as_deref_mut() {
                    let length: f32 = pts.windows(2).map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1)).sum();
                    let count = (length / (*on + *off)).round();
                    if count >= 2. && length > count * *on {
                        *off = length / count - *on;
                    }
                }
                pts.pop();
            }
            drawing.push(Prim::Line { pts, width, color, dash: pattern, closed });
        }
    }
}

// In plan projection a sketched slab arc has a known centre and radius.
// Place the dash breaks on the tangents of the construction circle,
// independently of how finely the solid was triangulated. For an ellipse,
// a clipped end or a gap too small to print, keep the continuous phase.
fn tangent_path(m: &Model, k: &Projector, owner: Id, pts: &[ScreenPoint], period: f32) -> Option<Vec<ScreenPoint>> {
    if pts.len() < 4 || k.eye.is_some() || k.back[2].abs() < 1. - 1e-10 || period <= 0. {
        return None;
    }
    let Element::Floor(f) = m.elements.get(owner)? else { return None };
    let point = |p: ScreenPoint| P2(f64::from(p.0), f64::from(p.1));
    let tol = (super::FLUSH * k.scale).max(0.001);
    for ax in f.sketch.iter().flat_map(|line| line.curve.segments()) {
        let (Some(c), Some(r)) = (ax.centre(), ax.radius()) else { continue };
        let (x, y, _) = k.at([c.0, c.1, 0.]);
        let centre = P2(x, y);
        let radius = r * k.scale;
        if !pts.iter().all(|&p| (centre.dist(point(p)) - radius).abs() <= tol) {
            continue;
        }
        let mut sweep = 0.;
        for pair in pts.windows(2) {
            let (a, b) = (point(pair[0]) - centre, point(pair[1]) - centre);
            let step = a.cross(b).atan2(a.dot(b));
            if step * sweep < 0. {
                return None;
            }
            sweep += step;
        }
        let n = (sweep.abs() / crate::sketch::tangent_pitch(r)).round();
        if !(2.0..=4096.0).contains(&n) {
            return None;
        }
        let step = sweep / n;
        let outer = radius / (0.5 * step).cos();
        if (outer - radius) > 1.3 * k.scale + tol || 2. * radius * (step.abs() * 0.5).tan() < f64::from(period) {
            return None;
        }
        let v = point(pts[0]) - centre;
        let angle = v.1.atan2(v.0);
        let mut result = Vec::with_capacity(n as usize + 2);
        result.push(pts[0]);
        for i in 0..n as usize {
            let (sin, cos) = (angle + (i as f64 + 0.5) * step).sin_cos();
            result.push(((x + outer * cos) as f32, (y + outer * sin) as f32));
        }
        result.push(*pts.last()?);
        return Some(result);
    }
    None
}

// Walk the full polyline in paper units, even across a chord shorter
// than a dash. Centre the end dashes on open arcs and close loops in a gap.
fn dash_curve(d: &mut Drawing, pts: &[ScreenPoint], on: f32, off: f32, width: f32, color: Rgb) -> bool {
    let len = |a: ScreenPoint, b: ScreenPoint| f64::from((b.0 - a.0).hypot(b.1 - a.1));
    let total: f64 = pts.windows(2).map(|p| len(p[0], p[1])).sum();
    let (on, off) = (f64::from(on), f64::from(off));
    let count = (total / (on + off)).round();
    if !(1.0..=100_000.).contains(&count) || on <= 0. || off <= 0. {
        return false;
    }
    let period = total / count;
    let dash = on * period / (on + off);
    let looped = pts.first() == pts.last();
    let mut start = if looped { (period - dash) * 0.5 } else { -dash * 0.5 };
    let mut at = 0.;
    let mut stroke = Vec::new();
    for pair in pts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let length = len(a, b);
        if length == 0. {
            continue;
        }
        let point = |s: f64| {
            let t = ((s - at) / length).clamp(0., 1.) as f32;
            (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
        };
        while start < at + length {
            if stroke.is_empty() {
                stroke.push(point(start));
            }
            stroke.push(point(start + dash));
            if start + dash > at + length && at + length < total {
                break;
            }
            d.push(Prim::Line { pts: std::mem::take(&mut stroke), width, color, dash: None, closed: false });
            start += period;
        }
        at += length;
    }
    true
}

// The chords of a projected curve can each be shorter than a dash.
// Link only unambiguous, nearly tangent neighbours of the same element
// after coincident runs have been merged. Corners keep their own end dashes.
type ScreenPoint = (f32, f32);
fn hidden_paths(lines: &[(Id, [ScreenPoint; 2])], dashed: bool) -> Vec<(Id, Vec<ScreenPoint>)> {
    let mut next = vec![None; 2 * lines.len()];
    if dashed {
        let mut ends = BTreeMap::new();
        for (i, &(owner, points)) in lines.iter().enumerate() {
            for (end, (x, y)) in points.into_iter().enumerate() {
                let key = (owner, (x * 1000.).round() as i64, (y * 1000.).round() as i64);
                ends.entry(key).or_insert_with(Vec::new).push(2 * i + end);
            }
        }
        let dir = |end: usize| {
            let p = lines[end / 2].1;
            let (a, b) = (p[end % 2], p[1 - end % 2]);
            (b.0 - a.0, b.1 - a.1)
        };
        for group in ends.values() {
            let &[a, b] = group.as_slice() else { continue };
            let ((x, y), (u, v)) = (dir(a), dir(b));
            if a / 2 != b / 2 && x * u + y * v < -0.93969 * x.hypot(y) * u.hypot(v) {
                next[a] = Some(b);
                next[b] = Some(a);
            }
        }
    }
    let mut used = vec![false; lines.len()];
    let mut paths = Vec::new();
    // Open chains start at a free end. Only loops remain on the second pass.
    for start in (0..next.len()).filter(|&i| next[i].is_none()).chain((0..next.len()).step_by(2)) {
        if used[start / 2] {
            continue;
        }
        let (owner, p) = lines[start / 2];
        let mut pts = vec![p[start % 2]];
        let mut end = start;
        loop {
            used[end / 2] = true;
            let other = end ^ 1;
            let to = next[other];
            pts.push(if to == Some(start) { pts[0] } else { lines[end / 2].1[other % 2] });
            let Some(i) = to.filter(|&i| !used[i / 2]) else { break };
            end = i;
        }
        paths.push((owner, pts));
    }
    paths
}

/// A sample of the diffuse response at a signed angle of incidence.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightSample {
    pub base: [u8; 3],
    pub incidence: f64,
    pub up: bool,
    pub gain: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lighting: Vec<LightSample>,
    pub source: Guid,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reference: String,
    /// None means the whole live model, including future elements.
    pub members: Option<BTreeSet<Guid>>,
    /// For an imported axonometry the three axes can be foreshortened
    /// independently. A pair of Euler angles would lose that information.
    pub axes: Option<[P3; 2]>,
    pub bounds: [P2; 2],
    /// From the insertion point in model space to the text origin in paper mm.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub paper_offsets: BTreeMap<Guid, P2>,
}

impl Document {
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.lighting.iter().any(|k| !(-1.0..=1.0).contains(&k.incidence) || !(0.0..=2.0).contains(&k.gain)) {
            return Err("invalid directional light sample".into());
        }
        if self.reference.chars().count() > crate::model::MAX_TEXT || self.reference.chars().any(char::is_control) {
            return Err("invalid document reference".into());
        }
        if self.paper_offsets.values().any(|p| ![p.0, p.1].iter().all(|v| v.is_finite() && v.abs() <= crate::model::MAX_COORD)) {
            return Err("invalid paper offset".into());
        }
        let [a, b] = self.bounds;
        if ![a.0, a.1, b.0, b.1].iter().all(|v| v.is_finite() && v.abs() <= crate::model::MAX_COORD)
            || b.0 - a.0 < 0.001
            || b.1 - a.1 < 0.001
        {
            return Err("invalid 3D document bounds".into());
        }
        if let Some([r, u]) = self.axes {
            let n = cross(r, u);
            if !(1e-10..1e8).contains(&dot(n, n)) || dot(r, r) > 1e4 || dot(u, u) > 1e4 {
                return Err("invalid projection axes".into());
            }
        }
        Ok(())
    }

    pub(crate) fn frame(&self, scale: f64) -> View {
        let [a, b] = self.bounds;
        let P2(cx, cy) = (a + b) * 0.5;
        let P2(w, h) = (b - a) * scale;
        View { cx, cy, width: w.round().max(1.) as u32, height: h.round().max(1.) as u32, scale, angle: 0. }
    }
}

/// Solve the two projection equations on the plane through the origin.
pub(crate) fn centre([r, u]: [P3; 2], p: P2) -> P3 {
    let n = cross(r, u);
    mul(add(mul(cross(u, n), p.0), mul(cross(n, r), p.1)), 1. / dot(n, n))
}

// Endpoints have affine depth on the projection plane, including for the
// perspective projector. Clip a parameter interval to one half-plane.
fn keep(range: &mut [f64; 2], a: f64, b: f64) -> bool {
    if a < 0. && b < 0. {
        return false;
    }
    if a < 0. {
        range[0] = range[0].max(a / (a - b));
    }
    if b < 0. {
        range[1] = range[1].min(a / (a - b));
    }
    range[0] < range[1]
}

// An edge obscured by more than this depth needs an intersection
// stroke where the two visible faces cross.
const OCCLUSION_DEPTH: f64 = 0.001;

struct Face {
    p: [P3; 3],
    normal: P3,
    // Unit normal in the model and the corresponding separation along
    // the viewing direction for a flush join.
    plane: P3,
    flush: f64,
    // Dividing by the depth component loses which way the face points.
    // Preserve it to distinguish two sides of a contact from a flush join.
    forward: bool,
}
impl Face {
    fn new(p: [P3; 3]) -> Option<Self> {
        let mut normal = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        if normal[2].abs() < 1e-9 {
            return None;
        }
        let forward = normal[2] > 0.;
        normal = mul(normal, 1. / normal[2]);
        Some(Self { p, normal, forward, plane: normal, flush: super::FLUSH })
    }

    fn projected(p: [P3; 3], k: &Projector) -> Option<Self> {
        let mut face = Self::new(p)?;
        if k.eye.is_none() {
            // The projected plane is expressed in pixels, pixels and
            // millimetres. Pull its equation back through the projection,
            // including the actual axes of an oblique document.
            let [x, y, _] = face.normal;
            let n = add(k.back, mul(sub(mul(k.right, x), mul(k.up, y)), k.scale));
            let length = dot(n, n).sqrt();
            face.plane = mul(n, 1. / length);
            face.flush *= length;
        }
        Some(face)
    }
    fn covers(&self, [a, b]: [P3; 2], mut t: [f64; 2], margin: f64) -> Option<[f64; 2]> {
        let depth = |p| dot(self.normal, sub(self.p[0], p)) - OCCLUSION_DEPTH;
        if !keep(&mut t, depth(a), depth(b)) {
            return None;
        }
        // Keep rear edges from leaking through submicron cracks.
        // Limit extrapolated depth on steep faces.
        let slope = self.normal[0].abs() + self.normal[1].abs();
        self.inside_with_margin([a, b], t, margin.min(0.5 * OCCLUSION_DEPTH / slope))
    }
    fn inside(&self, line: [P3; 2], t: [f64; 2]) -> Option<[f64; 2]> {
        self.inside_with_margin(line, t, 0.)
    }
    fn inside_with_margin(&self, [a, b]: [P3; 2], mut t: [f64; 2], margin: f64) -> Option<[f64; 2]> {
        let sign = if self.forward { 1. } else { -1. };
        for j in 0..3 {
            let o = self.p[j];
            let v = sub(self.p[(j + 1) % 3], o);
            let bias = if margin > 0. { margin * v[0].hypot(v[1]) + 1e-9 } else { 1e-9 };
            let side = |p| sign * cross(v, sub(p, o))[2] + bias;
            if !keep(&mut t, side(a), side(b)) {
                return None;
            }
        }
        Some(t)
    }
}

// Cutting a solid to the section box must also cut its occluding faces.
fn cut(p: [P3; 3], bx: Option<(P3, P3)>, k: &Projector, mut emit: impl FnMut([P3; 3])) {
    let mut ring = Vec::from(p);
    let mut next = Vec::with_capacity(10);
    let mut plane = |distance: &dyn Fn(P3) -> f64| {
        next.clear();
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            let (x, y) = (distance(a), distance(b));
            if x >= 0. {
                next.push(a);
            }
            if (x >= 0.) != (y >= 0.) {
                next.push(add(a, mul(sub(b, a), x / (x - y))));
            }
        }
        std::mem::swap(&mut next, &mut ring);
    };
    if let Some((lo, hi)) = bx {
        for j in 0..3 {
            plane(&|p| p[j] - lo[j]);
            plane(&|p| hi[j] - p[j]);
        }
    }
    if k.eye.is_some() {
        plane(&|p| k.ahead(p) - super::NEAR);
    }
    for i in 2..ring.len() {
        emit([ring[0], ring[i - 1], ring[i]]);
    }
}

/// Project the visible storey onto its reference plane. Keeping one
/// winding for all facets gives a union without darkening overlaps.
pub(crate) fn plan_shadows(m: &Model, members: &BTreeSet<Id>, d: &mut Drawing, look: &Look, base: f64, top: f64) {
    if top <= base || members.is_empty() {
        return;
    }
    let Some(scene) = Scene::new_among_cancellable(m, Some(members), look.joins, &|| false) else {
        return;
    };
    let k = Camera { width: 1, height: 1, azimuth: 0., elevation: 90., target: [0.; 3], scale: 1., lens: None }.projector();
    let bounds = Some(([-f64::MAX, -f64::MAX, base + 0.01], [f64::MAX, f64::MAX, top]));
    let Some(map) = sun::Map::within(&scene, look, &k, bounds, &|| false) else {
        return;
    };
    let mut rings = Vec::new();
    let mut edges = Vec::new();
    let mut candidates = Vec::new();
    let mut spans = Vec::new();
    let pixel = |mut p: P3| {
        p[2] = base;
        let [x, y, _] = map.world(p);
        d.view.px(P2(x, y))
    };
    for face in &map.faces {
        let [a, b, c] = face.p;
        let forward = cross(sub(b, a), sub(c, a))[2] > 0.;
        let ring = if forward { [a, b, c] } else { [a, c, b] };
        rings.push(ring.map(pixel).to_vec());
        if look.sun.contours {
            for [a, b] in [[ring[0], ring[1]], [ring[1], ring[2]], [ring[2], ring[0]]] {
                let [x, y, _] = sub(b, a);
                let len = x.hypot(y);
                if len < 0.01 {
                    continue;
                }
                // Follow the *outside* of this counter-clockwise edge.
                // Another caster can hide just one end, or its middle.
                // Split at those crossings to outline the union only.
                let side = mul([y, -x, 0.], 0.001 / len);
                let probe = [a, b].map(|p| add([p[0], p[1], base - 0.01], side));
                map.candidates(&probe, &mut candidates);
                spans.clear();
                for &j in &candidates {
                    if let Some(t) = map.faces[j].inside(probe, [0., 1.]) {
                        spans.push(t);
                        if t == [0., 1.] {
                            break;
                        }
                    }
                }
                spans.sort_unstable_by(|u, v| u[0].total_cmp(&v[0]));
                let at = |t| pixel(add(a, mul(sub(b, a), t)));
                let mut from: f64 = 0.;
                for &[start, end] in &spans {
                    if (start - from) * len > 0.005 {
                        edges.push([at(from), at(start)]);
                    }
                    from = from.max(end);
                }
                if (1. - from) * len > 0.005 {
                    edges.push([at(from), at(1.)]);
                }
            }
        }
    }
    d.own(None);
    let gray = (255. * (1. - f64::from(look.sun.strength) / 100.)).round() as u8;
    d.push(Prim::Fill { alpha: 255, rings, color: Rgb(gray, gray, gray) });
    for pts in edges {
        d.stroke(pts.to_vec(), crate::pen::Pen::FINE, Rgb(0, 0, 0), None, false);
    }
}

// A cut and the mesh in front of it, or a new intersection and the
// existing end of a panel, can produce the same stroke with different
// endpoints. Suppress only fully covered strokes with the same explicit
// pen. Keep the surviving strokes in their original display order.
type Stroke = (Id, Vec<ScreenPoint>, Rgb, Option<u8>);

fn covered_strokes(lines: &[Stroke], tolerance: f64) -> Vec<bool> {
    let mut skip = vec![false; lines.len()];
    let mut drawn = std::collections::HashSet::new();
    let mut order = Vec::new();
    let endpoint = |x: f32, y: f32| ((x * 1000.).round() as i64, (y * 1000.).round() as i64);
    for (i, (_, pts, Rgb(r, g, b), pen)) in lines.iter().enumerate() {
        let Some(pen) = pen else { continue };
        let [(x, y), (u, v)] = [pts[0], pts[1]];
        let (start, end) = (endpoint(x, y), endpoint(u, v));
        if !drawn.insert((start.min(end), start.max(end), *pen, *r, *g, *b)) {
            skip[i] = true;
            continue;
        }
        let vertical = (v - y).abs() > (u - x).abs();
        let [a, b0, c, d] = if vertical { [y, x, v, u] } else { [x, y, u, v] }.map(f64::from);
        if a == c {
            continue;
        }
        let slope = ((d - b0) / (c - a) * 100_000.).round() as i32;
        let offset = ((b0 + d - (a + c) * f64::from(slope) / 100_000.) * 0.5 / tolerance).round() as i64;
        let key = (*pen, *r, *g, *b, vertical, slope, offset);
        order.push((key, a.min(c), a.max(c), i));
    }
    order.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(b.2.total_cmp(&a.2)).then(a.3.cmp(&b.3)));
    for group in order.chunk_by(|x, y| x.0 == y.0) {
        let mut front = &group[0];
        for line in &group[1..] {
            if line.2 > front.2 + tolerance {
                front = line;
                continue;
            }
            // The endpoint test above handles equal extents. A parallel
            // contour of the same length can be a separate panel edge.
            if line.1 >= front.2 || (line.1 - front.1 <= tolerance && front.2 - line.2 <= tolerance) {
                continue;
            }
            // The quantised key only finds candidates. Test both endpoints
            // against the actual supporting segment before discarding ink.
            let p = &lines[front.3].1;
            let point = |(x, y): ScreenPoint| P2(f64::from(x), f64::from(y));
            let (a, b) = (point(p[0]), point(p[1]));
            let span = b - a;
            let eps = span.length() * tolerance;
            skip[line.3] = lines[line.3].1.iter().all(|&q| (point(q) - a).cross(span).abs() <= eps);
        }
    }
    skip
}

const GRID: usize = 64;
fn cells<const N: usize>(pts: [P3; N], size: P2) -> impl Iterator<Item = usize> {
    let span = |j: usize, extent: f64| {
        let cells = pts.map(|p| ((p[j] * GRID as f64 / extent) as usize).min(GRID - 1));
        let (lo, hi) = cells.iter().fold((GRID - 1, 0), |(lo, hi), &c| (lo.min(c), hi.max(c)));
        lo..=hi
    };
    let x = span(0, size.0);
    span(1, size.1).flat_map(move |y| x.clone().map(move |i| y * GRID + i))
}

pub(crate) fn draw(m: &Model, id: Id, v: &View3D, doc: &Document, view: View, look: &Look) -> Option<Drawing> {
    let members = doc.members.as_ref().map(|keys| keys.iter().filter_map(|&g| m.elements.id(g)).collect::<BTreeSet<_>>());
    let scene = Scene::new_among_cancellable(m, members.as_ref(), look.joins, &|| false)?;
    let size = P2(f64::from(view.width), f64::from(view.height));
    let mut cam = Camera {
        width: view.width,
        height: view.height,
        azimuth: v.azimuth,
        elevation: v.elevation,
        target: [0.; 3],
        scale: view.scale,
        lens: v.lens(),
    };
    let (_, r, u) = cam.axes();
    let axes = doc.axes.unwrap_or([r, u]);
    let mut k = if let (Some(c), Some(lens)) = (v.camera, v.lens()) {
        let full = doc.frame(view.scale);
        cam = Camera::at(c.eye, c.target, lens, full.width, full.height);
        let mut k = cam.projector();
        k.middle = (size.0 * 0.5 - view.cx * view.scale, size.1 * 0.5 + view.cy * view.scale);
        k
    } else {
        cam.target = centre(axes, P2(view.cx, view.cy));
        cam.projector()
    };
    k.right = axes[0];
    k.up = axes[1];
    k.back = unit(cross(k.right, k.up));
    let project = |p| {
        let (x, y, z) = k.at(p);
        [x, y, z]
    };
    let bx = look.section_box();
    let mut bins = vec![Vec::<usize>::new(); GRID * GRID];
    let mut faces = Vec::new();
    let mut inks = Vec::new();
    let shaded = look.style() == VisualStyle::Shaded;
    let settings = &v.graphics.projection;
    let show_hidden = settings.hidden_edges && look.style() != VisualStyle::Wireframe;
    let caps = if bx.is_some() && look.style() != VisualStyle::Wireframe {
        super::CapSource::among(m, members.as_ref(), look.joins, &|| false)?.caps_in(m, Some(id), look)
    } else {
        super::Caps::default()
    };
    let curves = surfaces::Curves::new(&scene, look, &k, &doc.lighting);
    if look.style() != VisualStyle::Wireframe {
        let mut insert = |p: [P3; 3], tri: &super::Tri, joinable: bool| {
            let pts = p.map(project);
            if pts.iter().all(|p| p[0] < 0.)
                || pts.iter().all(|p| p[1] < 0.)
                || pts.iter().all(|p| p[0] > size.0)
                || pts.iter().all(|p| p[1] > size.1)
            {
                return;
            }
            if let Some(face) = Face::projected(pts, &k) {
                for i in cells(pts, size) {
                    bins[i].push(faces.len());
                }
                let mut ink = curves.ink(tri, joinable, look, &k, p, shaded && settings.shaded_fill);
                if !settings.shaded_fill {
                    ink.surface_colour();
                }
                if !settings.transparency {
                    ink.opaque();
                }
                inks.push(ink);
                faces.push(face);
            }
        };
        let mut prev = None;
        let mut joinable = false;
        for tri in scene.tris.iter().filter(|t| t.seen_in(look) && !look.wire(t.owner)) {
            if prev != Some(tri.owner) {
                prev = Some(tri.owner);
                joinable = super::construction(m, tri.owner);
            }
            if bx.is_none() && k.eye.is_none() {
                insert(tri.p, &tri, joinable);
            } else {
                cut(tri.p, bx, &k, |p| insert(p, &tri, joinable));
            }
        }
    }
    for cap in caps.tris.iter().filter(|cap| !look.wire(cap.owner)) {
        cut(cap.p, None, &k, |p| {
            let pts = p.map(project);
            if let Some(face) = Face::projected(pts, &k) {
                for i in cells(pts, size) {
                    bins[i].push(faces.len());
                }
                inks.push(surfaces::Ink::cap(cap, settings.cut_fill));
                faces.push(face);
            }
        });
    }
    let mut drawing = Drawing::new(view);
    let contacts = surfaces::paint_faces(&mut drawing, &faces, &bins, &inks, size, shaded, &k, &scene, look);
    let mut seen = vec![usize::MAX; faces.len()];
    let mut spans = Vec::new();
    // Independently placed parts can differ by a few microns.
    // Expand only in parallel views, in model millimetres.
    let micron = if k.eye.is_none() { 0.001 * k.scale } else { 0. };
    let mut joins = surfaces::Joins::new(&faces, &inks, &bins, size, micron);
    let projected = curves.edges.iter().filter_map(|&(i, [a, b])| {
        let tri = scene.tris.get(i)?;
        let [a, b] = bx.map_or(Some([a, b]), |bx| within(a, b, bx))?;
        let line = k.line_in_front(a, b)?;
        Some((tri.owner, tri.edge(look, Rgb(0, 0, 0)), line.map(project), true, false))
    });
    // The supporting face extends to both sides of an intersection by
    // definition. Only an original mesh edge can be a coplanar join.
    let contacts = contacts.into_iter().map(|(id, ink, line)| (id, ink, line, false, false));
    let cut_lines =
        caps.lines.iter().filter_map(|&([a, b], ink, owner)| Some((owner, ink, k.line_in_front(a, b)?.map(project), false, true)));
    // Separate genuinely offset hidden ends at the same model tolerance
    // as visible joins, independently of the scale of the drawing.
    let mut hidden_lines =
        HiddenEdges { axis_tolerance: if k.eye.is_none() { super::FLUSH * k.scale } else { 0.01 }, ..HiddenEdges::default() };
    let mut visible = Vec::new();
    let show_edges = look.display().edges || !shaded;
    let model = projected.chain(contacts).filter(|_| show_edges);
    for (serial, (owner, color, [a, b], mesh, section)) in model.chain(cut_lines).enumerate() {
        let mut t = [0., 1.];
        if !keep(&mut t, a[0], b[0])
            || !keep(&mut t, size.0 - a[0], size.0 - b[0])
            || !keep(&mut t, a[1], b[1])
            || !keep(&mut t, size.1 - a[1], size.1 - b[1])
        {
            continue;
        }
        let pos = |x| add(a, mul(sub(b, a), x));
        let group = if mesh { super::junction(look, owner, super::construction(m, owner)).1 } else { 0 };
        spans.clear();
        for bin in cells(t.map(pos), size) {
            for &j in &bins[bin] {
                if seen[j] == serial {
                    continue;
                }
                seen[j] = serial;
                if mesh {
                    joins.collect(j, group, [a, b], t, super::FLUSH * 1000. * micron);
                }
                if !inks[j].transparent()
                    && let Some(s) = faces[j].covers([a, b], t, micron)
                {
                    spans.push(s);
                }
            }
        }
        // Suppressed coplanar joins are not hidden edges. Draw only the
        // portions behind another face, then paint visible lines above them.
        let hidden_count = spans.len();
        if mesh {
            joins.hide(owner, [a, b], &mut spans);
        }
        let edge = |start: f64, end: f64| {
            let [p, q] = [start, end].map(pos);
            ((q[0] - p[0]).hypot(q[1] - p[1]) > 1e-4).then(|| vec![(p[0] as f32, p[1] as f32), (q[0] as f32, q[1] as f32)])
        };
        if show_hidden && mesh && hidden_count != 0 {
            spans[..hidden_count].sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
            spans[hidden_count..].sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
            let mut last = t[0];
            for &[x, y] in &spans[..hidden_count] {
                let mut from = x.max(last);
                last = last.max(y);
                if from >= y {
                    continue;
                }
                for &[lo, hi] in &spans[hidden_count..] {
                    if lo >= y {
                        break;
                    }
                    if from < lo {
                        hidden_lines.record(Some(owner), [a, b], from, lo);
                    }
                    from = from.max(hi);
                }
                if from < y {
                    hidden_lines.record(Some(owner), [a, b], from, y);
                }
            }
        }
        spans.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
        let mut start = t[0];
        for [end, next] in spans.iter().copied().chain([[t[1], t[1]]]) {
            if end > start
                && let Some(pts) = edge(start, end)
            {
                if show_hidden {
                    hidden_lines.record(None, [a, b], start, end);
                }
                // In a sectioned view the uncut edges beyond the cut use the
                // element's projection pen. In a whole-model view, leave the
                // contour to the element unless this view overrides it.
                let pen = if section {
                    settings.cut_pen.or_else(|| match m.elements.get(owner) {
                        Some(Element::Floor(_) | Element::Ceiling(_)) => m.element_pen(owner),
                        _ => m.projection_pen(owner),
                    })
                } else {
                    settings.outline_pen.or_else(|| {
                        let outline = m.pen_sets.outlines.get(&m.guid(owner)).copied();
                        if bx.is_none() && outline.is_some() { outline } else { m.projection_pen(owner) }
                    })
                };
                visible.push((owner, pts, color, pen));
            }
            start = start.max(next);
            if start >= t[1] {
                break;
            }
        }
    }
    use crate::render::Part;
    if !hidden_lines.runs.is_empty() {
        drawing.part(Part::IndexedPen(settings.hidden_pen));
        let pattern = settings
            .hidden_style
            .as_ref()
            .and_then(|s| m.line_styles.get(s))
            .and_then(|s| s.pattern.as_ref())
            .and_then(|key| m.line_patterns.get(key));
        let density = crate::sheet::DENSITY as f32;
        let dash = match pattern {
            Some(p) => p.dash(p.density(density, view.scale)),
            None if settings.hidden_style.is_none() => Some(vec![density * 2., density]),
            None => None,
        };
        let dotted = pattern.is_some_and(|p| matches!(p.segments.first(), Some(crate::lines::Segment::Dot)));
        hidden_lines.draw(m, &k, &mut drawing, dash, density, dotted);
    }
    // Coincident edges can have different occluders. Only consolidate
    // equal strokes after both owners have been tested for visibility.
    let covered = covered_strokes(&visible, (super::FLUSH * 1000. * micron).max(1e-4));
    for ((owner, pts, color, pen), skip) in visible.into_iter().zip(covered) {
        if skip {
            continue;
        }
        drawing.own(Some(owner));
        drawing.part(pen.map_or(Part::Projection, Part::IndexedPen));
        drawing.push(Prim::Line { pts, width: 0.13 * crate::sheet::DENSITY as f32, color, dash: None, closed: false });
    }
    drawing.part(Part::Projection);
    let model_end = drawing.prims.len();
    // Notes, 2D additions and dimensions belong to the document plane, so
    // sibling views share them even at different page scales.
    use crate::{model::Element, render};
    let lookup = m.lookup();
    drawing.weights = m.line_weights().at(crate::sheet::DENSITY / view.scale);
    for key in lookup.rare("view3d") {
        let Some(Element::View3D(s)) = m.elements.get(key) else { continue };
        let Some(other) = s.document.as_ref().filter(|d| d.source == doc.source) else { continue };
        let guid = m.guid(key);
        let mut additions: Vec<_> = lookup.referrers(&guid).filter(|&i| look.shows(i)).collect();
        // Leader lines end under a marker's opaque disc, followed by its lettering.
        additions.sort_by_key(|&i| match m.elements.get(i) {
            Some(Element::Text(_)) => 2,
            Some(Element::FilledRegion(_)) => 1,
            _ => 0,
        });
        for owner in additions {
            drawing.own(Some(owner));
            match m.elements.get(owner) {
                Some(Element::DetailLine(l)) if l.view == guid => render::detail_line(&mut drawing, m, l),
                Some(Element::Text(t)) if t.view == guid => {
                    if let Some(offset) = other.paper_offsets.get(&m.guid(owner)) {
                        let mut note = t.clone();
                        note.at = note.at + *offset * (crate::sheet::DENSITY / view.scale);
                        render::note(&mut drawing, m, &note);
                    } else {
                        render::note(&mut drawing, m, t);
                    }
                }
                Some(Element::FilledRegion(r)) if r.view == guid => render::filled_region(&mut drawing, m, r),
                _ => {}
            }
        }
    }
    drawing.weigh(|_| true);
    crate::dims3d::draw_projected(m, id, &k, look, crate::sheet::DENSITY, &mut drawing);
    drawing.apply_set(m, m.pen_set(id), false);
    drawing.apply_graphics(m, m.guid(id));
    drawing.stack_projection(m, model_end);
    Some(drawing)
}

/// A duplicate is a new document with its own references to the original
/// model elements. No sheet placement or source database identity is copied.
pub(crate) fn duplicate(m: &mut Model, view: Id, name: String, detailing: bool) -> Result<(Id, usize), String> {
    let Some(Element::View3D(mut v)) = m.elements.get(view).cloned() else {
        return Err("missing view".into());
    };
    let Some(doc) = &mut v.document else {
        return Err("missing document".into());
    };
    let old_source = doc.source;
    v.name = name;
    doc.source = Guid::new();
    doc.paper_offsets.clear();
    let mut notes = Vec::new();
    if detailing {
        let lookup = m.lookup();
        for key in lookup.rare("view3d") {
            let Some(Element::View3D(sibling)) = m.elements.get(key) else {
                continue;
            };
            let Some(d) = sibling.document.as_ref().filter(|d| d.source == old_source) else {
                continue;
            };
            let owner = m.guid(key);
            for id in lookup.referrers(&owner) {
                let Some(e) = m.elements.get(id) else {
                    continue;
                };
                let parent = match e {
                    Element::Dimension3D(d) => d.view,
                    Element::Text(t) => t.view,
                    Element::DetailLine(l) => l.view,
                    Element::FilledRegion(r) => r.view,
                    _ => continue,
                };
                if parent == owner {
                    let from = m.guid(id);
                    notes.push((from, e.clone(), d.paper_offsets.get(&from).copied()));
                }
            }
        }
    }
    let old = m.guid(view);
    let id = m.insert(Element::View3D(v));
    let owner = m.guid(id);
    m.copy_graphic_assignments(old, id);
    let mut references = BTreeMap::new();
    let mut remap = |from: Guid| *references.entry(from).or_insert_with(Guid::new);
    let count = notes.len();
    let mut offsets = BTreeMap::new();
    for (from, mut note, offset) in notes {
        match &mut note {
            Element::Dimension3D(d) => {
                d.view = owner;
                if let Some(chain) = &mut d.chain {
                    chain.source = remap(chain.source);
                    chain.witnesses = chain.witnesses.map(&mut remap);
                }
            }
            Element::Text(t) => t.view = owner,
            Element::DetailLine(l) => l.view = owner,
            Element::FilledRegion(r) => r.view = owner,
            _ => continue,
        }
        let copy = m.insert(note);
        let to = m.guid(copy);
        if let Some(delta) = offset {
            offsets.insert(to, delta);
        }
        if let Some(&level) = m.project_layers.display_order.get(&from) {
            m.project_layers.display_order.insert(to, level);
        }
        if let Some(layer) = m.project_layers.members.get(&from).copied() {
            m.project_layers.members.insert(to, layer);
        }
        if let Some(pen) = m.pen_sets.numbers.get(&from).copied() {
            m.pen_sets.numbers.insert(to, pen);
        }
        if let Some(pen) = m.pen_sets.outlines.get(&from).copied() {
            m.pen_sets.outlines.insert(to, pen);
        }
    }
    if let Some(Element::View3D(v)) = m.elements.get_mut(id)
        && let Some(doc) = &mut v.document
    {
        doc.paper_offsets = offsets;
    }
    Ok((id, count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::Session, model::Element};
    use serde_json::json;
    #[test]
    fn coincident_hidden_depths_share_one_run_and_stop_at_visible_contours() {
        let mut edges = HiddenEdges::default();
        let line = [[0., 0., 1.], [10., 0., 1.]];
        edges.record(Some(1), line, 0., 0.6);
        edges.record(Some(2), [[10., 0., -1.], [0., 0., -1.]], 0., 0.7);
        edges.record(None, line, 0.7, 0.8);
        assert_eq!(edges.lines(), [(1, [(0., 0.), (7., 0.)]), (2, [(8., 0.), (10., 0.)])]);
    }

    #[test]
    fn hidden_chords_share_a_dash_path_without_rounding_corners_or_connecting_owners() {
        let circle: Vec<_> = (0..64)
            .map(|i| {
                let at = |i: usize| (std::f32::consts::TAU * (i % 64) as f32 / 64.).sin_cos();
                (1, if i % 2 == 0 { [at(i), at(i + 1)] } else { [at(i + 1), at(i)] })
            })
            .collect();
        let paths = hidden_paths(&circle, true);
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].1.len(), 65);
        assert_eq!(paths[0].1.first(), paths[0].1.last());
        let lines = [(1, [(0., 0.), (1., 0.)]), (1, [(2., 0.1), (1., 0.)]), (1, [(2., 0.1), (2., 1.)]), (2, [(2., 1.), (2., 2.)])];
        assert_eq!(hidden_paths(&lines, true).len(), 3);
    }

    #[test]
    fn visibility_splits_edges_at_silhouettes_and_depth_crossings() {
        let face = Face::new([[0., 0., 1.], [4., 0., 1.], [0., 4., 1.]]).unwrap();
        assert_eq!(face.covers([[0., 1., 2.], [3., 1., 2.]], [0., 1.], 0.), None);
        let [a, b] = face.covers([[-1., 1., 0.], [4., 1., 0.]], [0., 1.], 0.).unwrap();
        assert!((a - 0.2).abs() < 1e-6 && (b - 0.8).abs() < 1e-6);
        let [a, b] = face.covers([[0., 1., 0.], [3., 1., 2.]], [0., 1.], 0.).unwrap();
        assert!(a == 0. && (b - 0.4995).abs() < 1e-6);
        let side = Face::new([[0., 0., 0.], [4., 0., 2.], [0., 4., 0.]]).unwrap();
        let [p, q] = face.crossing(&side, true).unwrap();
        assert_eq!([p[0], q[0], p[2], q[2]], [2., 2., 1., 1.]);
        assert!(((p[1] - q[1]).abs() - 2.).abs() < 1e-6);
        assert!(face.crossing(&face, true).is_none());
        let near = [[0.5, -0.00001, 1.], [2.5, -0.00001, 1.]];
        assert!(face.inside(near, [0., 1.]).is_none());
        assert!(face.covers(near, [0., 1.], 0.0001).is_none());
        let behind = near.map(|[x, y, _]| [x, y, 0.]);
        assert_eq!(face.covers(behind, [0., 1.], 0.0001), Some([0., 1.]));
        assert_eq!(face.inside_with_margin(near, [0., 1.], 0.0001), Some([0., 1.]));
        let reveal = near.map(|p| [p[0], -0.01, p[2]]);
        assert!(face.inside_with_margin(reveal, [0., 1.], 0.0001).is_none());
        assert!(face.crossing(&Face::new([[5., 0., 0.], [9., 0., 2.], [5., 4., 0.]]).unwrap(), true).is_none());
    }
    #[test]
    fn document_is_vector_and_keeps_dimensions_and_placements_on_redefinition() {
        let mut s = Session::new();
        s.script(
            r#"wall {"points":[[0,0],[3000,0]]}
        wall {"points":[[0,1500],[3000,1500]]}
        sheet {"name":"Paper","title_block":"none"}"#,
        )
        .unwrap();
        let walls: Vec<_> = s.model.elements.iter().filter_map(|(&k, e)| matches!(e, Element::Wall(_)).then_some(k)).collect();
        s.execute("camera", &json!({"view":"{3D}","sun":{"azimuth":90.,"altitude":32.}})).unwrap();
        let args = json!({"name":"Assembly","target":[1500,0,1000],"width":6000,"height":4500,"ids":[walls[0]],"scale":50});
        let reply = s.execute("document_3d", &args).unwrap();
        let id = reply["id"].as_u64().unwrap();
        let camera = s.execute("camera", &json!({"eye":[2000,-5000,3500],"target":[0,0,0]})).unwrap();
        s.execute("camera", &json!({"view":"{3D}","sun":{"azimuth":210.,"altitude":60.}})).unwrap();
        for view in [id, camera["view"].as_u64().unwrap()] {
            let sun = crate::graphics::graphics_of(&s.model, view).unwrap().sun;
            assert_eq!([sun.azimuth, sun.altitude], [90., 32.]);
        }
        let dim = s.execute("dimension_3d", &json!({"view":id,"refs":[{"at":[0,0,0]},{"at":[3000,0,0]}],"at":[0,-500,0]})).unwrap()["id"]
            .as_u64()
            .unwrap();
        s.execute("place", &json!({"sheet":"A101","view":"Assembly","at":[160,110],"hide_title":true})).unwrap();
        let page = s.model.sheet_numbered("A101").unwrap();
        let vp = s.model.on_sheet(page)[0];
        let first = crate::sheet::draw_view(&s.model, id, 50.).unwrap();
        assert!(first.owners.contains(&Some(walls[0])) && !first.owners.contains(&Some(walls[1])));
        assert!(first.owners.contains(&Some(dim)));
        let paper = crate::sheet::draw(&s.model, page).unwrap();
        assert!(paper.prims.iter().any(|p| matches!(p, Prim::Line { .. })));
        assert!(paper.prims.iter().any(|p| matches!(p, Prim::Fill { .. })));
        assert!(!paper.prims.iter().any(|p| matches!(p, Prim::Image { .. })));
        let copy = s.execute("duplicate_view", &json!({"view":id,"mode":"detailing","name":"Assembly 2"})).unwrap();
        assert_eq!(copy["annotations"], 1);
        let second = copy["id"].as_u64().unwrap();
        s.execute("graphics", &json!({"view":id,"sun":{"shadows":true,"azimuth":305.0,"altitude":50.0}})).unwrap();
        s.execute("graphics", &json!({"view":id,"sun":{"contours":true}})).unwrap();
        let again = s.execute("document_3d", &json!({"replace":id,"ids":[walls[1]],"azimuth":30,"elevation":40})).unwrap();
        assert_eq!(reply["source"], again["source"]);
        let (m, _) = Model::read(&s.model.to_json().unwrap()).unwrap();
        assert_eq!(m.on_sheet(page), vec![vp]);
        assert_eq!(m.view_named("Assembly"), Some(id));
        let next = crate::sheet::draw_view(&m, id, 50.).unwrap();
        assert!(next.owners.contains(&Some(walls[1])) && !next.owners.contains(&Some(walls[0])));
        assert!(next.owners.contains(&Some(dim)));
        let sun = crate::graphics::graphics_of(&m, id).unwrap().sun;
        assert!(sun.shadows && sun.contours && sun.azimuth == 305.);
        let other = crate::graphics::graphics_of(&m, second).unwrap().sun;
        assert!(!other.shadows && other.azimuth == 90. && other.altitude == 32.);
        let changed = s.execute("document_3d", &json!({"view":id,"replace":id,"sun":{"azimuth":210.}})).unwrap();
        assert_eq!(changed["sun"]["azimuth"], 210.);
        let own = crate::graphics::graphics_of(&s.model, id).unwrap().sun;
        assert!(own.shadows && own.contours && own.altitude == 50.);
        assert_eq!(crate::graphics::graphics_of(&s.model, second).unwrap().sun, other);
        assert!(s.execute("camera", &json!({"view":id,"sun":{"altitude":91.}})).is_err());
        assert_eq!(crate::graphics::graphics_of(&s.model, id).unwrap().sun, own);
        let copy = crate::sheet::draw_view(&m, second, 50.).unwrap();
        assert!(copy.owners.contains(&Some(walls[0])) && !copy.owners.contains(&Some(walls[1])) && !copy.owners.contains(&Some(dim)));
    }
}
