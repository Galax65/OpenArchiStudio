//! A live projection of part of the building. A document may feed several
//! saved views. Each drawing clips the projection in its own paper frame.

use super::Camera;
use super::P3;
use super::Projector;
use super::Scene;
use super::add;
use super::cross;
use super::mul;
use super::sub;
use super::unit;
use super::within;
use crate::geom::P2;
use crate::graphics::Look;
use crate::graphics::VisualStyle;
use crate::model::Id;
use crate::model::Model;
use crate::model::View3D;
use crate::render::Drawing;
use crate::render::Prim;
use crate::render::Rgb;
use crate::render::View;
pub use openarchistudio_model::view3d::document::*;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

pub mod sun;

pub mod surfaces;

// Different shelves, backs and joints can share a projected axis even
// when their 3D edges are unrelated. Paint coincident hidden segments once.
// Restarting the dash phase at every occluder makes a dashed line solid.
#[derive(Default)]
struct HiddenEdges {
    axis_tolerance: f64,
    runs: BTreeMap<i32, Vec<Endpoint>>,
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

pub(crate) fn draw(m: &Model, id: Id, v: &View3D, doc: &Document, view: View, look: &Look) -> Option<Drawing> {
    let members = doc.members.as_ref().map(|keys| keys.iter().filter_map(|&g| m.elements.id(g)).collect::<BTreeSet<_>>());
    let snapshot = m.with_geometry_options(look.model_options_id);
    let m = snapshot.as_ref();
    let scene = Scene::new_among_cancellable(m, members.as_ref(), look.joins, &|| false)?;
    let look = scene.look_in_stories(look);
    let look = look.as_ref();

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
    // In a vertical projection an axis normal to the drawing plane is a
    // vertical line. Follow its current plan position and label, drawing
    // only those grids given extents in this document's view.
    if v.lens().is_none() && axes[1] == [0., 0., 1.] && axes[0][2] == 0. {
        let right = P2(axes[0][0], axes[0][1]);
        for key in lookup.grids().filter(|&key| look.shows(key)) {
            let Some([a, b]) = look.over(key).and_then(|o| o.grid_extent) else { continue };
            let Some(Element::Grid(g)) = m.elements.get(key) else { continue };
            let x = g.start.dot(right);
            if (g.end.dot(right) - x).abs() > 0.01 {
                continue;
            }
            drawing.own(Some(key));
            render::grid(&mut drawing, m, g, P2(x, a), P2(x, b), Some(m.guid(id)));
        }
        drawing.own(None);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projected_grid_follows_one_axis_only_in_its_own_vertical_view() {
        use crate::model::{Element, Grid};
        let mut m = Model::new("Studio");
        let g = m.insert(Element::Grid(Grid {
            name: "R2".into(),
            type_name: m.default_type("grid").unwrap().into(),
            start: P2(260., 100.),
            end: P2(260., 800.),
            ..Default::default()
        }));
        let mut v = View3D::default_view();
        let doc = Document {
            source: m.guid(m.levels()[0].0),
            reference: "S".into(),
            members: None,
            axes: Some([[1., 0., 0.], [0., 0., 1.]]),
            bounds: [P2(-1000., -1000.), P2(1000., 3000.)],
            paper_offsets: Default::default(),
            lighting: Vec::new(),
        };
        v.document = Some(Box::new(doc.clone()));
        let other = m.insert(Element::View3D(v.clone()));
        v.name = "Elevation".into();
        v.graphics.elements.entry(m.guid(g)).or_default().grid_extent = Some([2400., -650.]);
        let id = m.insert(Element::View3D(v));
        let view = doc.frame(0.1);
        let ring = |m: &Model, id| {
            let Some(Element::View3D(v)) = m.elements.get(id) else { panic!("missing view") };
            let drawing = draw(m, id, v, &doc, view, &Look::of(m, id)).unwrap();
            drawing.prims.iter().zip(&drawing.owners).find_map(|(p, o)| match p {
                Prim::Line { pts, closed: true, .. } if *o == Some(g) && pts.len() == 32 => Some((pts[0].0 + pts[16].0) * 0.5),
                _ => None,
            })
        };
        assert_eq!(ring(&m, other), None);
        let x = ring(&m, id).unwrap();
        let Some(Element::Grid(grid)) = m.elements.get_mut(g) else { panic!("missing grid") };
        grid.start.0 += 110.;
        grid.end.0 += 110.;
        assert!((ring(&m, id).unwrap() - x - 11.).abs() < 0.01);
        let guid = m.guid(g);
        let Some(Element::View3D(v)) = m.elements.get_mut(id) else { panic!("missing view") };
        v.graphics.elements.entry(guid).or_default().hidden = true;
        assert_eq!(ring(&m, id), None);
    }

    #[test]
    fn coincident_hidden_depths_share_one_run_and_stop_at_visible_contours() {
        let mut edges = HiddenEdges::default();
        let line = [[0., 0., 1.], [10., 0., 1.]];
        edges.record(Some(1), line, 0., 0.6);
        edges.record(Some(2), [[10., 0., -1.], [0., 0., -1.]], 0., 0.7);
        edges.record(None, line, 0.7, 0.8);
        assert_eq!(edges.lines(), [(1, [(0., 0.), (7., 0.)]), (2, [(8., 0.), (10., 0.)])]);
    }
}
