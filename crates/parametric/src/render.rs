//! What `render` has for the crates below `openarchistudio-drawing`, which holds the rest of it.

use crate::geom::P2;
pub use crop::FrameMask;
pub use openarchistudio_formats::render::*;

pub mod crop;

/// The full picture for vector output, separate from the preview's pixel grid.
/// Signed extents preserve mirroring. The origin is relative to the preview
/// so moving and rotating the primitive also moves and rotates its source.
#[derive(Clone, PartialEq)]
pub struct PictureSource {
    pub data: std::sync::Arc<Vec<u8>>,
    pub rect: [f32; 4],
    /// Only interactive plans use a shared mip instead of resampling RGBA on each pan.
    /// Printing, exchange and persistent drawings always use their own raster.
    pub canvas: Option<CanvasPixels>,
}

#[derive(Clone, PartialEq)]
pub struct CanvasPixels {
    pub size: [usize; 2],
    pub rgb: std::sync::Arc<Vec<u8>>,
}

impl PictureSource {
    pub fn cropped(mut self: Box<Self>, x: u32, y: u32) -> Box<Self> {
        self.rect[0] -= x as f32;
        self.rect[1] -= y as f32;
        self
    }
}

/// What a primitive draws of its element, for the view's overrides: lines and fills in projection
/// (what lies below the cut plane, beyond a section's line, annotation) or where the view cuts
/// it; lettering, which takes a line colour and no weight; and hatching, which takes neither.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Part {
    #[default]
    Projection,
    Cut,
    Text,
    Pattern,
    /// A model hatch keeps the layer and scope whose ink the view overrides.
    /// A nonzero index selects the source pen before the override.
    Hatch {
        cut: bool,
        background: bool,
        pen: u8,
    },
    /// Stroke-like pattern graphics: filled dots and font outlines take line colour overrides.
    LinePattern,
    /// A marker or projection stroke with its own index, including on a placed drawing.
    IndexedPen(u8),
    /// Opaque paper under a label, independent of the pen used for its glyphs.
    Paper,
    /// What hides, as paper does, in the colour of a pen of its own. An override of the lines' pen leaves it.
    PaperPen(u8),
    /// What a placed image or PDF draws: its fills by the non-zero rule (a letter's counters and a frame's opening stay open),
    /// and kept in their own colours when it is selected or hovered, which a front end shows over the whole of it.
    Picture,
}

impl Part {
    pub fn is_pattern(self) -> bool {
        matches!(self, Self::Pattern | Self::Hatch { .. })
    }

    /// Whether this part's lines turn their corners mitred, square as a cut wall's corner: all but lettering, whose strokes
    /// turn round, so a V's point doesn't stick out.
    pub fn mitred(self) -> bool {
        self != Part::Text
    }
}

#[derive(Clone)]
pub enum Prim {
    /// Notes and title-block lettering: layout in paper mm, placement in pixels, and the exact paint it replaces.
    /// The fallback contains only fills and lines, already placed, in their original paint order.
    /// Cropping may leave only a subset of the layout; a text exporter must clip characters itself.
    /// After `Look::dress`, fallback fills take the override fill colour and lines take its color.
    Text {
        frame: NoteFrame,
        layout: std::sync::Arc<crate::text::Layout>,
        fallback: Vec<Prim>,
    },
    Fill {
        alpha: u8,
        rings: Vec<Vec<(f32, f32)>>,
        color: Rgb,
    },
    Line {
        pts: Vec<(f32, f32)>,
        width: f32,
        color: Rgb,
        /// Its on and off lengths, px, again and again; none, solid.
        dash: Option<Vec<f32>>,
        closed: bool,
    },
    /// A picture, its top left corner `at`, a pixel to a pixel: a section's on a sheet. `ink` when all of it is one colour
    /// the view gives (a scan the view fills), not colours of its own: a dark canvas shows it as it is rather than dimmed.
    /// `angle` turns it about its own middle, radians on the drawing (y down; a positive angle looks clockwise).
    Image {
        at: (f32, f32),
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        source: Option<Box<PictureSource>>,
        ink: bool,
        angle: f32,
    },
}

impl Prim {
    /// Existing painters use these primitives, in order; lettering keeps its exact fallback paint.
    pub fn paint(&self) -> &[Prim] {
        match self {
            Prim::Text { fallback, .. } => fallback,
            _ => std::slice::from_ref(self),
        }
    }
    pub fn paint_mut(&mut self) -> &mut [Prim] {
        match self {
            Prim::Text { fallback, .. } => fallback,
            _ => std::slice::from_mut(self),
        }
    }

    pub fn restyled(&self, f: &impl Fn(&Prim) -> Prim) -> Prim {
        match self {
            Prim::Text { frame, layout, fallback } => {
                Prim::Text { frame: *frame, layout: layout.clone(), fallback: fallback.iter().map(f).collect() }
            }
            _ => f(self),
        }
    }

    /// Whether it is `o` to the bit: what it paints, where, in what. Lettering by its paint.
    pub fn same_as(&self, o: &Prim) -> bool {
        let pts = |x: &[(f32, f32)], y: &[(f32, f32)]| {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.0.to_bits() == q.0.to_bits() && p.1.to_bits() == q.1.to_bits())
        };
        let bits = |x: &Option<Vec<f32>>, y: &Option<Vec<f32>>| match (x, y) {
            (Some(x), Some(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| a.to_bits() == b.to_bits()),
            (None, None) => true,
            _ => false,
        };
        match (self, o) {
            (Prim::Text { frame: f, layout: l, fallback: x }, Prim::Text { frame: g, layout: m, fallback: y }) => {
                f == g && (std::sync::Arc::ptr_eq(l, m) || l == m) && x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.same_as(q))
            }
            (Prim::Fill { rings: r, color: c, alpha: a }, Prim::Fill { rings: s, color: e, alpha: b }) => {
                a == b && c == e && r.len() == s.len() && r.iter().zip(s).all(|(x, y)| pts(x, y))
            }
            (
                Prim::Line { pts: p, width: w, color: c, dash: x, closed: k },
                Prim::Line { pts: q, width: v, color: e, dash: y, closed: l },
            ) => pts(p, q) && w.to_bits() == v.to_bits() && c == e && k == l && bits(x, y),
            (
                Prim::Image { at: p, width: w, height: h, rgba: r, ink: i, angle: a, source: u },
                Prim::Image { at: q, width: v, height: g, rgba: s, ink: j, angle: b, source: z },
            ) => pts(&[*p], &[*q]) && w == v && h == g && i == j && a.to_bits() == b.to_bits() && r == s && u == z,
            _ => false,
        }
    }

    /// What it paints, hashed into `h`: the same for primitives [`Prim::same_as`] each other, by their paint (lettering's
    /// fallback, a picture's size and place).
    pub fn hash_paint(&self, h: &mut impl std::hash::Hasher) {
        for p in self.paint() {
            match p {
                Prim::Fill { alpha, rings, color } => {
                    h.write_u8(1);
                    h.write_u8(*alpha);
                    h.write_u32(u32::from(color.0) << 16 | u32::from(color.1) << 8 | u32::from(color.2));
                    for r in rings {
                        h.write_usize(r.len());
                        r.iter().for_each(|q| h.write_u64(u64::from(q.0.to_bits()) << 32 | u64::from(q.1.to_bits())));
                    }
                }
                Prim::Line { pts, width, color, dash, closed } => {
                    h.write_u8(2);
                    h.write_u32(width.to_bits());
                    h.write_u32(u32::from(color.0) << 16 | u32::from(color.1) << 8 | u32::from(color.2));
                    h.write_u8(u8::from(*closed));
                    dash.iter().flatten().for_each(|v| h.write_u32(v.to_bits()));
                    h.write_usize(pts.len());
                    pts.iter().for_each(|q| h.write_u64(u64::from(q.0.to_bits()) << 32 | u64::from(q.1.to_bits())));
                }
                Prim::Image { at, width, height, .. } => {
                    h.write_u8(3);
                    h.write_u64(u64::from(at.0.to_bits()) << 32 | u64::from(at.1.to_bits()));
                    h.write_u32(*width);
                    h.write_u32(*height);
                }
                Prim::Text { .. } => h.write_u8(4),
            }
        }
    }

    /// Its points, px: a fill's rings', a line's, a picture's corners.
    pub fn points(&self) -> Vec<(f32, f32)> {
        match self {
            Prim::Text { fallback, .. } => fallback.iter().flat_map(Prim::points).collect(),
            Prim::Fill { rings, .. } => rings.iter().flatten().copied().collect(),
            Prim::Line { pts, .. } => pts.clone(),
            Prim::Image { at, width, height, angle, .. } => Prim::image_corners(*at, *width, *height, *angle),
        }
    }

    /// The same, `dx` px right and `dy` down.
    pub fn moved(self, dx: f32, dy: f32) -> Prim {
        let mv = |pts: Vec<(f32, f32)>| pts.into_iter().map(|(x, y)| (x + dx, y + dy)).collect();
        match self {
            Prim::Text { mut frame, layout, fallback } => {
                frame.at = (frame.at.0 + dx, frame.at.1 + dy);
                Prim::Text { frame, layout, fallback: fallback.into_iter().map(|p| p.moved(dx, dy)).collect() }
            }
            Prim::Fill { alpha, rings, color } => Prim::Fill { alpha, rings: rings.into_iter().map(mv).collect(), color },
            Prim::Line { pts, width, color, dash, closed } => Prim::Line { pts: mv(pts), width, color, dash, closed },
            Prim::Image { at, width, height, rgba, ink, angle, source } => {
                Prim::Image { at: (at.0 + dx, at.1 + dy), width, height, rgba, ink, angle, source }
            }
        }
    }

    /// The same, turned `angle` radians about `about`, in the drawing's pixels (y down; a positive angle looks
    /// clockwise). Lettering carries its frame's angle and turns its fallback paint; a picture carries its own angle,
    /// so a painter turns it exactly, without resampling its pixels.
    pub fn rotated(self, about: (f32, f32), angle: f32) -> Prim {
        let (sin, cos) = snap_sin_cos(angle.sin_cos());
        let at = |(x, y): (f32, f32)| {
            let (dx, dy) = (x - about.0, y - about.1);
            (about.0 + dx * cos - dy * sin, about.1 + dx * sin + dy * cos)
        };
        let pts = |pts: Vec<(f32, f32)>| pts.into_iter().map(&at).collect();
        match self {
            Prim::Text { mut frame, layout, fallback } => {
                frame.at = at(frame.at);
                frame.angle += angle;
                Prim::Text { frame, layout, fallback: fallback.into_iter().map(|p| p.rotated(about, angle)).collect() }
            }
            Prim::Fill { alpha, rings, color } => {
                Prim::Fill { alpha, rings: rings.into_iter().map(|r| r.into_iter().map(&at).collect()).collect(), color }
            }
            Prim::Line { pts: line, width, color, dash, closed } => Prim::Line { pts: pts(line), width, color, dash, closed },
            Prim::Image { at: corner, width, height, rgba, ink, angle: turn, source } => {
                let (w, h) = (width as f32 / 2.0, height as f32 / 2.0);
                let middle = at((corner.0 + w, corner.1 + h));
                Prim::Image { at: (middle.0 - w, middle.1 - h), width, height, rgba, ink, angle: turn + angle, source }
            }
        }
    }

    /// An image's corners, clockwise from its top left, turned about its middle by `angle`.
    pub fn image_corners(at: (f32, f32), width: u32, height: u32, angle: f32) -> Vec<(f32, f32)> {
        let plain = Prim::corners(at, width, height);
        if !(angle.is_finite() && angle != 0.0) {
            return plain;
        }
        let middle = (at.0 + width as f32 / 2.0, at.1 + height as f32 / 2.0);
        let (sin, cos) = snap_sin_cos(angle.sin_cos());
        plain
            .into_iter()
            .map(|(x, y)| {
                let (dx, dy) = (x - middle.0, y - middle.1);
                (middle.0 + dx * cos - dy * sin, middle.1 + dx * sin + dy * cos)
            })
            .collect()
    }

    /// An image's corners, clockwise from its top left.
    fn corners(at: (f32, f32), width: u32, height: u32) -> Vec<(f32, f32)> {
        let (w, h) = (width as f32, height as f32);
        vec![at, (at.0 + w, at.1), (at.0 + w, at.1 + h), (at.0, at.1 + h)]
    }

    /// What of it lies inside the box from pixel `lo` to `hi`: a fill's rings clipped, a line in
    /// the pieces inside, a picture's whole pixels inside.
    pub fn cropped(self, lo: (f32, f32), hi: (f32, f32)) -> Vec<Prim> {
        let mm = |p: (f32, f32)| P2(f64::from(p.0), f64::from(p.1));
        let px = |p: P2| (p.0 as f32, p.1 as f32);
        match self {
            Prim::Text { frame, layout, fallback } => {
                let fallback: Vec<_> = fallback.into_iter().flat_map(|p| p.cropped(lo, hi)).collect();
                if fallback.is_empty() { Vec::new() } else { vec![Prim::Text { frame, layout, fallback }] }
            }
            Prim::Fill { alpha, rings, color } => {
                let rings: Vec<Vec<(f32, f32)>> = rings.iter().map(|r| clip_ring(r, lo, hi)).filter(|r| r.len() >= 3).collect();
                if rings.is_empty() { Vec::new() } else { vec![Prim::Fill { alpha, rings, color }] }
            }
            Prim::Line { pts, width, color, dash, closed } => {
                let inside = |p: &(f32, f32)| (lo.0..=hi.0).contains(&p.0) && (lo.1..=hi.1).contains(&p.1);
                if pts.iter().all(inside) {
                    return vec![Prim::Line { pts, width, color, dash, closed }];
                }
                if let Some(parts) = crop::clipped_dash(&pts, closed, dash.as_deref(), width, color, lo, hi) {
                    return parts;
                }
                let close = closed.then(|| pts.last().copied().zip(pts.first().copied())).flatten();
                let mut runs: Vec<Vec<(f32, f32)>> = Vec::new();
                for (a, b) in pts.iter().copied().zip(pts.iter().copied().skip(1)).chain(close) {
                    let Some((p, q)) = clip(mm(a), mm(b), mm(lo), mm(hi)) else { continue };
                    let (p, q) = (px(p), px(q));
                    match runs.last_mut() {
                        Some(run) if run.last() == Some(&p) => run.push(q),
                        _ => runs.push(vec![p, q]),
                    }
                }
                runs.into_iter().map(|pts| Prim::Line { pts, width, color, dash: dash.clone(), closed: false }).collect()
            }
            Prim::Image { at, width, height, rgba, ink, angle, source } => {
                let side = |lo: f32, hi: f32, from: f32, n: u32| {
                    let first = (lo - from).ceil().clamp(0.0, n as f32) as u32;
                    (first, ((hi - from).floor().clamp(0.0, n as f32) as u32).max(first))
                };
                let ((x0, x1), (y0, y1)) = (side(lo.0, hi.0, at.0, width), side(lo.1, hi.1, at.1, height));
                if x1 == x0 || y1 == y0 {
                    return Vec::new();
                }
                let row = (x1 - x0) as usize * 4;
                let mut kept = Vec::with_capacity(rgba.len().min(row * (y1 - y0) as usize));
                if !rgba.is_empty() {
                    for y in y0..y1 {
                        let from = (y as usize * width as usize + x0 as usize) * 4;
                        kept.extend_from_slice(rgba.get(from..from + row).unwrap_or_default());
                    }
                }
                let source = source.map(|s| s.cropped(x0, y0));
                vec![Prim::Image {
                    at: (at.0 + x0 as f32, at.1 + y0 as f32),
                    width: x1 - x0,
                    height: y1 - y0,
                    rgba: kept,
                    ink,
                    angle,
                    source,
                }]
            }
        }
    }
}

/// Model millimetres (y up) to image pixels (y down). In a section or elevation, the first
/// coordinate runs along its line from its start, the second up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Pixels per millimetre.
    pub scale: f64,
    pub cx: f64,
    pub cy: f64,
    pub width: u32,
    pub height: u32,
    /// How far the model is turned on screen about the view's middle, degrees counter-clockwise: a plan oriented to true
    /// north turns it by the angle to true north ([`view_angle`]); 0, project north up.
    pub angle: f64,
}

impl View {
    /// The turn's sine and cosine; none for a view not turned, which takes the plain path.
    fn turn(&self) -> Option<(f64, f64)> {
        (self.angle != 0.0 && self.angle.is_finite()).then(|| self.angle.to_radians().sin_cos())
    }

    pub fn px(&self, p: P2) -> (f32, f32) {
        let (mut dx, mut dy) = (p.0 - self.cx, p.1 - self.cy);
        if let Some((sin, cos)) = self.turn() {
            (dx, dy) = (dx * cos - dy * sin, dx * sin + dy * cos);
        }
        ((f64::from(self.width) / 2.0 + dx * self.scale) as f32, (f64::from(self.height) / 2.0 - dy * self.scale) as f32)
    }

    /// The model point at a pixel: the inverse of [`View::px`].
    pub fn mm(&self, (x, y): (f32, f32)) -> P2 {
        let (mut dx, mut dy) =
            ((f64::from(x) - f64::from(self.width) / 2.0) / self.scale, -(f64::from(y) - f64::from(self.height) / 2.0) / self.scale);
        if let Some((sin, cos)) = self.turn() {
            (dx, dy) = (dx * cos + dy * sin, -dx * sin + dy * cos);
        }
        P2(self.cx + dx, self.cy + dy)
    }

    /// A model direction (a vector, mm) as it runs on screen, px: x right, y down.
    pub fn along(&self, v: P2) -> (f64, f64) {
        let (mut dx, mut dy) = (v.0, v.1);
        if let Some((sin, cos)) = self.turn() {
            (dx, dy) = (dx * cos - dy * sin, dx * sin + dy * cos);
        }
        (dx * self.scale, -dy * self.scale)
    }

    /// The model box the view shows: its four corners' bounds, the whole of it however it is turned.
    pub fn shown(&self) -> [P2; 2] {
        let (w, h) = (self.width as f32, self.height as f32);
        let corners = [self.mm((0.0, 0.0)), self.mm((w, 0.0)), self.mm((0.0, h)), self.mm((w, h))];
        let lo = corners.iter().fold(P2(f64::MAX, f64::MAX), |a, p| P2(a.0.min(p.0), a.1.min(p.1)));
        let hi = corners.iter().fold(P2(f64::MIN, f64::MIN), |a, p| P2(a.0.max(p.0), a.1.max(p.1)));
        [lo, hi]
    }
}

/// A sine/cosine pair with values within `1e-6` of `0`, `1` or `-1` snapped exactly: a quarter turn
/// must not leave `6e-8` in a coordinate.
pub fn snap_sin_cos((sin, cos): (f32, f32)) -> (f32, f32) {
    let snap = |v: f32| {
        if v.abs() < 1e-6 {
            0.0
        } else if (v.abs() - 1.0).abs() < 1e-6 {
            v.signum()
        } else {
            v
        }
    };
    (snap(sin), snap(cos))
}

/// The part of the segment from `p` to `q` inside the box from `lo` to `hi` (Liang-Barsky); its
/// ends as they were where they're inside.
pub fn clip(p: P2, q: P2, lo: P2, hi: P2) -> Option<(P2, P2)> {
    let d = q - p;
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (pk, qk) in [(-d.0, p.0 - lo.0), (d.0, hi.0 - p.0), (-d.1, p.1 - lo.1), (d.1, hi.1 - p.1)] {
        if pk == 0.0 {
            if qk < 0.0 {
                return None;
            }
        } else if pk < 0.0 {
            t0 = t0.max(qk / pk);
        } else {
            t1 = t1.min(qk / pk);
        }
    }
    (t0 <= t1).then(|| (if t0 > 0.0 { p + d * t0 } else { p }, if t1 < 1.0 { p + d * t1 } else { q }))
}

/// The part of a ring inside the box from `lo` to `hi`, side by side (Sutherland-Hodgman): exact
/// for the convex rings plans fill.
fn clip_ring(ring: &[(f32, f32)], lo: (f32, f32), hi: (f32, f32)) -> Vec<(f32, f32)> {
    let mut pts = ring.to_vec();
    // Each side of the box: which coordinate, where, and whether inside lies above it.
    for (x, bound, above) in [(true, lo.0, true), (true, hi.0, false), (false, lo.1, true), (false, hi.1, false)] {
        let at = |p: (f32, f32)| if x { p.0 } else { p.1 };
        let inside = |p: (f32, f32)| if above { at(p) >= bound } else { at(p) <= bound };
        let cross = |a: (f32, f32), b: (f32, f32)| {
            let t = (bound - at(a)) / (at(b) - at(a));
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        };
        let n = pts.len();
        let mut kept = Vec::with_capacity(n + 4);
        for i in 0..n {
            let (a, b) = (pts[(i + n - 1) % n], pts[i]);
            match (inside(a), inside(b)) {
                (true, true) => kept.push(b),
                (true, false) => kept.push(cross(a, b)),
                (false, true) => kept.extend([cross(a, b), b]),
                (false, false) => {}
            }
        }
        pts = kept;
    }
    pts
}

/// Where a note's layout lands in a drawing: the pixel of its top left, the pixels a mm of paper is, and how far it is
/// turned, radians clockwise on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteFrame {
    pub at: (f32, f32),
    pub k: f32,
    pub angle: f32,
}

impl NoteFrame {
    /// Point `(x, y)` of the layout (mm, y down) as a pixel of the drawing.
    pub fn px(&self, (x, y): (f64, f64)) -> (f32, f32) {
        let (sin, cos) = self.angle.sin_cos();
        let (x, y) = (x as f32 * self.k, y as f32 * self.k);
        (self.at.0 + x * cos - y * sin, self.at.1 + x * sin + y * cos)
    }

    /// Pixel `p` of the drawing as a point of the layout.
    pub fn mm(&self, p: (f32, f32)) -> (f64, f64) {
        let (sin, cos) = self.angle.sin_cos();
        let (dx, dy) = (p.0 - self.at.0, p.1 - self.at.1);
        let k = self.k.max(f32::EPSILON);
        (f64::from((dx * cos + dy * sin) / k), f64::from((-dx * sin + dy * cos) / k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_picture_keeps_its_middle() {
        let p = Prim::Image {
            at: (10.0, 20.0),
            width: 4,
            height: 2,
            rgba: vec![0; 4 * 2 * 4],
            ink: false,
            angle: std::f32::consts::FRAC_PI_2,
            source: None,
        };
        let mut pts = p.points();
        pts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        // The plain corners (10,20), (14,20), (14,22), (10,22) turned a quarter about (12,21).
        assert_eq!(pts, vec![(11.0, 19.0), (11.0, 23.0), (13.0, 19.0), (13.0, 23.0)]);
    }
}
