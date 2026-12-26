//! What `view3d::document` has for the crates below `openarchistudio-drawing`, which holds the rest of it.

use super::P3;
use super::Projector;
use super::add;
use super::cross;
use super::dot;
use super::mul;
use super::sub;
use crate::geom::P2;
use crate::model::Element;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Model;
use crate::render::Rgb;
use crate::render::View;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

pub mod surfaces;

#[derive(Clone, Copy)]
pub struct Endpoint {
    pub offset: f64,
    pub station: f64,
    pub point: ScreenPoint,
    // Visible contours mask the hidden runs on this axis.
    pub owner: Option<Id>,
    pub start: bool,
}

// In plan projection a sketched slab arc has a known centre and radius.
// Place the dash breaks on the tangents of the construction circle,
// independently of how finely the solid was triangulated. For an ellipse,
// a clipped end or a gap too small to print, keep the continuous phase.
pub fn tangent_path(m: &Model, k: &Projector, owner: Id, pts: &[ScreenPoint], period: f32) -> Option<Vec<ScreenPoint>> {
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

// The chords of a projected curve can each be shorter than a dash.
// Link only unambiguous, nearly tangent neighbours of the same element
// after coincident runs have been merged. Corners keep their own end dashes.
pub type ScreenPoint = (f32, f32);

pub fn hidden_paths(lines: &[(Id, [ScreenPoint; 2])], dashed: bool) -> Vec<(Id, Vec<ScreenPoint>)> {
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
    pub fn check(&self) -> Result<(), String> {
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

    pub fn frame(&self, scale: f64) -> View {
        let [a, b] = self.bounds;
        let P2(cx, cy) = (a + b) * 0.5;
        let P2(w, h) = (b - a) * scale;
        View { cx, cy, width: w.round().max(1.) as u32, height: h.round().max(1.) as u32, scale, angle: 0. }
    }
}

/// Solve the two projection equations on the plane through the origin.
pub fn centre([r, u]: [P3; 2], p: P2) -> P3 {
    let n = cross(r, u);
    mul(add(mul(cross(u, n), p.0), mul(cross(n, r), p.1)), 1. / dot(n, n))
}

// Endpoints have affine depth on the projection plane, including for the
// perspective projector. Clip a parameter interval to one half-plane.
pub fn keep(range: &mut [f64; 2], a: f64, b: f64) -> bool {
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

pub struct Face {
    pub p: [P3; 3],
    pub normal: P3,
    // Unit normal in the model and the corresponding separation along
    // the viewing direction for a flush join.
    pub plane: P3,
    pub flush: f64,
    // Dividing by the depth component loses which way the face points.
    // Preserve it to distinguish two sides of a contact from a flush join.
    pub forward: bool,
}

impl Face {
    pub fn new(p: [P3; 3]) -> Option<Self> {
        let mut normal = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        if normal[2].abs() < 1e-9 {
            return None;
        }
        let forward = normal[2] > 0.;
        normal = mul(normal, 1. / normal[2]);
        Some(Self { p, normal, forward, plane: normal, flush: super::FLUSH })
    }

    pub fn projected(p: [P3; 3], k: &Projector) -> Option<Self> {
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
    pub fn covers(&self, [a, b]: [P3; 2], mut t: [f64; 2], margin: f64) -> Option<[f64; 2]> {
        let depth = |p| dot(self.normal, sub(self.p[0], p)) - OCCLUSION_DEPTH;
        if !keep(&mut t, depth(a), depth(b)) {
            return None;
        }
        // Keep rear edges from leaking through submicron cracks.
        // Limit extrapolated depth on steep faces.
        let slope = self.normal[0].abs() + self.normal[1].abs();
        self.inside_with_margin([a, b], t, margin.min(0.5 * OCCLUSION_DEPTH / slope))
    }
    pub fn inside(&self, line: [P3; 2], t: [f64; 2]) -> Option<[f64; 2]> {
        self.inside_with_margin(line, t, 0.)
    }
    pub fn inside_with_margin(&self, [a, b]: [P3; 2], mut t: [f64; 2], margin: f64) -> Option<[f64; 2]> {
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
pub fn cut(p: [P3; 3], bx: Option<(P3, P3)>, k: &Projector, mut emit: impl FnMut([P3; 3])) {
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

// A cut and the mesh in front of it, or a new intersection and the
// existing end of a panel, can produce the same stroke with different
// endpoints. Suppress only fully covered strokes with the same explicit
// pen. Keep the surviving strokes in their original display order.
type Stroke = (Id, Vec<ScreenPoint>, Rgb, Option<u8>);

pub fn covered_strokes(lines: &[Stroke], tolerance: f64) -> Vec<bool> {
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

pub const GRID: usize = 64;

pub fn cells<const N: usize>(pts: [P3; N], size: P2) -> impl Iterator<Item = usize> {
    let span = |j: usize, extent: f64| {
        let cells = pts.map(|p| ((p[j] * GRID as f64 / extent) as usize).min(GRID - 1));
        let (lo, hi) = cells.iter().fold((GRID - 1, 0), |(lo, hi), &c| (lo.min(c), hi.max(c)));
        lo..=hi
    };
    let x = span(0, size.0);
    span(1, size.1).flat_map(move |y| x.clone().map(move |i| y * GRID + i))
}

/// A duplicate is a new document with its own references to the original
/// model elements. No sheet placement or source database identity is copied.
pub fn duplicate(m: &mut Model, view: Id, name: String, detailing: bool) -> Result<(Id, usize), String> {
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
}
