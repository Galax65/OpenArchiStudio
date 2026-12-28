//! What a plan's kept triangles are drawn as while the view zooms: lines that stay sharp at any scale, as a GPU map or a vector
//! design tool draws them (docs/sharp-zoom-research.md). egui's tessellator bakes a line's width and its one-pixel fade into its
//! triangles, so scaled they blur: a hairline at four times is four pixels wide with four of fade each side. Here a line is a
//! strip that keeps its centre line and how far across each corner lies apart: the shader places the centre line where the
//! zoom puts it, draws the line as wide as the exact drawing at that zoom would (its pen's width on paper, at least a pixel:
//! [`crate::canvas::on_screen`]), and fades the last pixel on screen. Held at the width it was drawn with, a plan zoomed out
//! was a blot of bold lines until its exact drawing came. The strip's segments meet at egui's mitres, and only a line's own two
//! ends fade past it: a quad to each segment, drawn past both its ends, laid a letter's strokes one over another, and a zoomed
//! plan's dimensions were blots. A pattern's lines, once a zoom out has brought them more than twice as near, lose as
//! much of their ink, as the exact drawing leaves out those less than a pixel apart. Fills are their triangles, which scale without blurring. A view that stops moving gets its exact drawing,
//! egui's triangles, from a worker, as before; a pan alone (no zoom) draws those moved.
//!
//! The shapes are the ones [`crate::canvas::paint_prim`] makes for the exact triangles, so the colours, the tints and what is
//! left out are the same.

use bytemuck::{Pod, Zeroable};
use egui::epaint::{self, ColorMode, Shape};
use egui::{Color32, Pos2, Vec2};

/// A vertex as the motion shader takes it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub(crate) struct Vertex {
    /// On its line's centre line (or a fill's corner), points, as the drawing was made.
    pub pos: [f32; 2],
    /// Which way its corner lies from the centre line, a unit across (more at a mitre); none for a fill's.
    pub out: [f32; 2],
    /// Half its pen's width, points, as the drawing was made, before it is held to a pixel: what the zoom widens. 0 for a
    /// hairline, a line of a width of its own on screen and a fill.
    pub half: f32,
    /// Half the least its line is drawn wide, points, signed by the side of the centre line it is on; 0 for a fill's.
    pub least: f32,
    /// [`FADES`], and at an end of its line [`BEFORE`] or [`PAST`].
    pub how: u32,
    /// sRGBA, premultiplied, as egui's.
    pub color: u32,
}

/// The bytes of a [`Vertex`].
pub(crate) const STRIDE: u64 = 32;

/// A pattern's line: it fades once a zoom out has brought it more than twice as near the next.
pub(crate) const FADES: u32 = 1;
/// A pixel before its line's beginning, where the line has faded away; and a pixel past its end.
pub(crate) const BEFORE: u32 = 2;
pub(crate) const PAST: u32 = 4;

/// How the lines of a shape are drawn as the zoom changes.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Pen {
    /// The pen's width in the drawing, points, not held to a pixel; none for a line as wide on screen at any zoom.
    pub width: Option<f32>,
    /// A pattern's line.
    pub pattern: bool,
}

/// The vertices and triangles of shapes, for the card.
#[derive(Clone, Debug, Default)]
pub(crate) struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

fn packed(c: Color32) -> u32 {
    u32::from_le_bytes(c.to_array())
}

impl Mesh {
    /// `shape`'s lines, drawn with `pen`, and fills added.
    pub(crate) fn add(&mut self, shape: &Shape, pen: Pen) {
        match shape {
            Shape::Vec(shapes) => shapes.iter().for_each(|s| self.add(s, pen)),
            Shape::LineSegment { points, stroke } => self.line(points, false, stroke.width, stroke.color, pen),
            Shape::Path(path) => {
                if path.fill != Color32::TRANSPARENT && path.points.len() >= 3 {
                    // A convex ring, as egui fills it: a fan.
                    let first = self.vertices.len() as u32;
                    for p in &path.points {
                        self.vertices.push(Vertex { pos: [p.x, p.y], color: packed(path.fill), ..Default::default() });
                    }
                    for i in 1..path.points.len() as u32 - 1 {
                        self.indices.extend([first, first + i, first + i + 1]);
                    }
                }
                if let ColorMode::Solid(color) = path.stroke.color {
                    self.line(&path.points, path.closed, path.stroke.width, color, pen);
                }
            }
            Shape::Mesh(mesh) => self.mesh(mesh),
            // The canvas's plan shapes are lines, fills and meshes; anything else waits for the exact drawing.
            _ => {}
        }
    }

    fn mesh(&mut self, mesh: &epaint::Mesh) {
        let first = self.vertices.len() as u32;
        self.vertices.extend(mesh.vertices.iter().map(|v| Vertex {
            pos: [v.pos.x, v.pos.y],
            color: packed(v.color),
            ..Default::default()
        }));
        self.indices.extend(mesh.indices.iter().map(|i| first + i));
    }

    /// A line through `points` (`closed`, back to the first), `width` points wide: a strip along it, two corners to a point, its
    /// segments meeting as egui joins them ([`epaint::tessellator::Path`]): at a mitre, or in an open line's corner sharper than
    /// a right angle cut off. An open line's ends have two corners more each, a pixel on, where it has faded.
    fn line(&mut self, points: &[Pos2], closed: bool, width: f32, color: Color32, pen: Pen) {
        if width <= 0.0 || color == Color32::TRANSPARENT || points.iter().any(|p| !p.is_finite()) {
            return;
        }
        // The next point elsewhere: one drawn twice has no direction from itself, and egui draws nothing of a line of no length.
        let mut points: Vec<Pos2> = points.to_vec();
        points.dedup();
        if closed && points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        let n = points.len();
        if n < 2 {
            return;
        }
        let closed = closed && n > 2;
        let (half, least) = match pen.width {
            Some(w) if w.is_finite() => (w.max(0.0) / 2.0, crate::canvas::on_screen(0.0, 1.0, false) / 2.0),
            _ => (0.0, width / 2.0),
        };
        let (fades, color) = (if pen.pattern { FADES } else { 0 }, packed(color));
        let first = self.vertices.len() as u32;
        let mut put = |p: Pos2, normal: Vec2, how: u32| {
            for side in [-1.0f32, 1.0] {
                let out = normal * side;
                self.vertices.push(Vertex { pos: [p.x, p.y], out: [out.x, out.y], half, least: least * side, how: fades | how, color });
            }
        };
        // Across the segment from point `i` to the next.
        let across = |i: usize| (points[(i + 1) % n] - points[i % n]).normalized().rot90();
        if !closed {
            put(points[0], across(0), BEFORE);
            put(points[0], across(0), 0);
        }
        for i in if closed { 0..n } else { 1..n - 1 } {
            let (n0, n1) = (across(i + n - 1), across(i));
            let normal = (n0 + n1) / 2.0;
            let long = normal.length_sq();
            // egui mitres a closed line's corners however sharp; `canvas::outline` hands it none so sharp that it would run off.
            if long < if closed { 1e-3 } else { 0.5 } {
                let middle = normal.normalized();
                for n in [(n0 + middle) / 2.0, (n1 + middle) / 2.0] {
                    put(points[i], n / n.length_sq(), 0);
                }
            } else {
                put(points[i], normal / long, 0);
            }
        }
        if !closed {
            put(points[n - 1], across(n - 2), 0);
            put(points[n - 1], across(n - 2), PAST);
        }
        let end = self.vertices.len() as u32;
        for a in (first..end).step_by(2) {
            let b = if a + 2 < end { a + 2 } else { first };
            if b != first || closed {
                self.indices.extend([a, a + 1, b + 1, a, b + 1, b]);
            }
        }
    }
}

/// Where the shader puts vertex `v` on screen at scale `k` and moved by `moved`, `ppp` pixels to a point, as `motion.wgsl` does,
/// and how far across its line it is and half how wide that is drawn (points): for the tests, which hold the shader's sums to these.
#[cfg(test)]
pub(crate) fn placed(v: &Vertex, k: f32, moved: Vec2, ppp: f32) -> (Pos2, f32, f32) {
    let fade = 1.0 / ppp;
    let half = (v.half * k).max(v.least.abs());
    let reach = if v.least == 0.0 { 0.0 } else { half + fade };
    let out = Vec2::new(v.out[0], v.out[1]);
    let on = f32::from(u8::from(v.how & BEFORE != 0)) - f32::from(u8::from(v.how & PAST != 0));
    let back = (out * v.least.signum()).rot90() * on * fade;
    let at = Pos2::new(v.pos[0], v.pos[1]) * k + moved + out * reach + back;
    (at, reach * v.least.signum(), half)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Stroke, pos2};

    /// The lines of the plan of a house, each as wide at any zoom as the exact drawing there draws it: a zoom out left every line
    /// as bold as it was drawn, one blot over another.
    #[test]
    fn a_line_zoomed_is_as_wide_as_the_exact_drawing_makes_it_and_fades_one_pixel_on_screen() {
        for width in [0.0, 0.4, 1.0, 3.0, 12.0] {
            let mut m = Mesh::default();
            let drawn = crate::canvas::on_screen(width, 1.0, false);
            let line = Shape::line_segment([pos2(10.0, 10.0), pos2(110.0, 10.0)], Stroke::new(drawn, Color32::BLACK));
            m.add(&line, Pen { width: Some(width), pattern: false });
            // Its two ends, and a pixel past each.
            assert_eq!((m.vertices.len(), m.indices.len()), (8, 18));
            for k in [0.05, 0.25, 1.0, 4.0] {
                let (at, across, half) = placed(&m.vertices[1], k, Vec2::ZERO, 1.0);
                assert_eq!(half * 2.0, crate::canvas::on_screen(width, k, false), "{width} wide at {k}");
                // Its centre line where the zoom puts it, its corners a pixel past its width, and past its end.
                assert_eq!((at, across), (pos2(10.0 * k - 1.0, 10.0 * k - half - 1.0), half + 1.0));
                assert_eq!(placed(&m.vertices[3], k, Vec2::ZERO, 1.0).0, pos2(10.0 * k, 10.0 * k - half - 1.0));
                assert_eq!(placed(&m.vertices[7], k, Vec2::ZERO, 1.0).0, pos2(110.0 * k + 1.0, 10.0 * k - half - 1.0));
                assert_eq!(placed(&m.vertices[1], k, Vec2::ZERO, 2.0).1, half + 0.5, "half a point of fade where a point is two pixels");
            }
        }
        // The edge of a letter, of a width of its own on screen: the same at any zoom.
        let mut m = Mesh::default();
        m.add(&Shape::line_segment([pos2(0.0, 0.0), pos2(9.0, 0.0)], Stroke::new(0.5, Color32::BLACK)), Pen::default());
        assert!([0.1, 1.0, 8.0].iter().all(|k| placed(&m.vertices[0], *k, Vec2::ZERO, 1.0).2 == 0.25));
        // Only a pattern's lines fade as they come together.
        assert!(m.vertices.iter().all(|v| v.how & FADES == 0));
        m.add(
            &Shape::line_segment([pos2(0.0, 0.0), pos2(9.0, 0.0)], Stroke::new(1.0, Color32::BLACK)),
            Pen { width: Some(0.2), pattern: true },
        );
        assert!(m.vertices[8..].iter().all(|v| v.how & FADES != 0));
    }

    /// The strokes of a letter, an arc's chords: one strip, its segments meeting at their corners and nowhere one over another.
    #[test]
    fn a_line_of_many_segments_is_one_strip_and_fades_past_its_two_ends_alone() {
        let line = |points: Vec<Pos2>, closed: bool| {
            let mut m = Mesh::default();
            let stroke = Stroke::new(1.0, Color32::BLACK);
            m.add(&if closed { Shape::closed_line(points, stroke) } else { Shape::line(points, stroke) }, Pen::default());
            m
        };
        let corner = line(vec![pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 10.0)], false);
        assert_eq!((corner.vertices.len(), corner.indices.len()), (10, 4 * 6), "a point drawn twice is one");
        assert_eq!(corner.vertices.iter().filter(|v| v.how & (BEFORE | PAST) != 0).count(), 4);
        // The corner is a mitre: as far across each segment as the rest of the line.
        let out = corner.vertices[5].out;
        assert!((out[0].abs() - 1.0).abs() < 1e-6 && (out[1].abs() - 1.0).abs() < 1e-6, "{out:?}");
        // One that folds back is cut off, not drawn out to a spike; and a line of no length draws nothing, as egui.
        let fold = line(vec![pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(0.0, 0.1)], false);
        assert!(fold.vertices.iter().all(|v| Vec2::new(v.out[0], v.out[1]).length() < 2.01));
        assert!(line(vec![pos2(1.0, 1.0); 3], false).vertices.is_empty());
        let ring = line(vec![pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 10.0), pos2(0.0, 10.0)], true);
        assert_eq!((ring.vertices.len(), ring.indices.len()), (8, 4 * 6), "it comes round to where it began, with no end");
        assert!(ring.vertices.iter().all(|v| v.how == 0));
    }

    #[test]
    fn fills_are_their_triangles_and_paths_their_segments() {
        let mut m = Mesh::default();
        let square = vec![pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 10.0), pos2(0.0, 10.0)];
        m.add(&Shape::convex_polygon(square.clone(), Color32::RED, Stroke::new(2.0, Color32::BLUE)), Pen::default());
        // Four corners filled as two triangles, and a strip of four sides round them.
        assert_eq!(m.vertices.len(), 4 + 4 * 2);
        assert_eq!(m.indices.len(), 6 + 4 * 6);
        assert!(m.vertices[..4].iter().all(|v| v.least == 0.0 && v.out == [0.0, 0.0]));
        // A fill's corner goes where the zoom puts it, and nowhere past.
        assert_eq!(placed(&m.vertices[2], 2.0, Vec2::new(5.0, 0.0), 1.0).0, pos2(25.0, 20.0));
        let mut n = Mesh::default();
        n.add(&Shape::Noop, Pen::default());
        n.add(&Shape::line_segment([pos2(1.0, 1.0), pos2(1.0, 1.0)], Stroke::new(1.0, Color32::BLACK)), Pen::default());
        assert!(n.vertices.is_empty(), "egui draws nothing of a segment of no length");
    }
}
