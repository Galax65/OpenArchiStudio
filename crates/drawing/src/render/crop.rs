//! What `render::crop` has beside its part in `openarchistudio-parametric`.

use super::Drawing;
use super::Prim;
pub use openarchistudio_model::render::crop::*;

impl Drawing {
    /// What of it lies in the rectangle `lo`–`hi` of its pixels, drawn with that rectangle's top left corner as its own:
    /// the drawing, and for each primitive of it the one it was cut from. `view` is the drawing's view made the same; another
    /// view of the same pixels (a plan's in the model) is moved with [`View::cropped`].
    pub fn cropped(&self, lo: (f32, f32), hi: (f32, f32)) -> (Drawing, Vec<usize>) {
        let mut d = Drawing::new(self.view.cropped(lo, hi));
        d.notes = self.notes.clone();
        d.weights = self.weights;
        d.k = self.k;
        let mut from = Vec::new();
        let shift = |p: (f32, f32)| (p.0 - lo.0, p.1 - lo.1);
        for label in &self.dimension_labels {
            let (x, y) = label.centre;
            if x >= lo.0 && x <= hi.0 && y >= lo.1 && y <= hi.1 {
                let mut label = label.clone();
                label.centre = shift(label.centre);
                label.station = shift(label.station);
                d.dimension_labels.push(label);
            }
        }
        let mut keep = |d: &mut Drawing, i: usize, p: Prim| {
            d.prims.push(p);
            d.owners.push(self.owners.get(i).copied().flatten());
            d.parts.push(self.parts.get(i).copied().unwrap_or_default());
            d.pens.push(self.pens.get(i).copied().flatten());
            from.push(i);
        };
        for (i, p) in self.prims.iter().enumerate() {
            match p {
                Prim::Text { frame, layout, fallback } => {
                    let mut raw = Drawing::new(self.view);
                    raw.prims = fallback.clone();
                    let (clipped, _) = raw.cropped(lo, hi);
                    if !clipped.prims.is_empty() {
                        let frame = super::NoteFrame { at: shift(frame.at), ..*frame };
                        keep(&mut d, i, Prim::Text { frame, layout: layout.clone(), fallback: clipped.prims });
                    }
                }
                Prim::Line { pts, width, color, dash, closed } => {
                    let inside = pts.iter().all(|q| q.0 >= lo.0 && q.0 <= hi.0 && q.1 >= lo.1 && q.1 <= hi.1);
                    if inside {
                        let pts = pts.iter().map(|q| shift(*q)).collect();
                        keep(&mut d, i, Prim::Line { pts, width: *width, color: *color, dash: dash.clone(), closed: *closed });
                        continue;
                    }
                    if let Some(parts) = clipped_dash(pts, *closed, dash.as_deref(), *width, *color, lo, hi) {
                        for part in parts {
                            keep(&mut d, i, part.moved(-lo.0, -lo.1));
                        }
                        continue;
                    }
                    for piece in clip_line(pts, *closed, lo, hi) {
                        let pts = piece.into_iter().map(shift).collect();
                        keep(&mut d, i, Prim::Line { pts, width: *width, color: *color, dash: dash.clone(), closed: false });
                    }
                }
                Prim::Fill { alpha, rings, color } => {
                    let rings: Vec<Vec<(f32, f32)>> = rings
                        .iter()
                        .map(|r| clip_ring(r, lo, hi))
                        .filter(|r| r.len() > 2)
                        .map(|r| r.into_iter().map(shift).collect())
                        .collect();
                    if !rings.is_empty() {
                        keep(&mut d, i, Prim::Fill { alpha: *alpha, rings, color: *color });
                    }
                }
                Prim::Image { at, width, height, rgba, ink, angle, source } => {
                    // The picture's pixels inside, whole ones.
                    let x0 = (lo.0 - at.0).floor().max(0.0) as u32;
                    let y0 = (lo.1 - at.1).floor().max(0.0) as u32;
                    let x1 = ((hi.0 - at.0).ceil().max(0.0) as u32).min(*width);
                    let y1 = ((hi.1 - at.1).ceil().max(0.0) as u32).min(*height);
                    if x0 >= x1 || y0 >= y1 || rgba.len() != (*width as usize) * (*height as usize) * 4 {
                        continue;
                    }
                    let (w, h) = (x1 - x0, y1 - y0);
                    let mut px = Vec::with_capacity((w * h * 4) as usize);
                    for row in y0..y1 {
                        let start = ((row * width + x0) * 4) as usize;
                        px.extend_from_slice(rgba.get(start..start + (w * 4) as usize).unwrap_or_default());
                    }
                    let at = shift((at.0 + x0 as f32, at.1 + y0 as f32));
                    let source = source.clone().map(|s| s.cropped(x0, y0));
                    keep(&mut d, i, Prim::Image { at, width: w, height: h, rgba: px, ink: *ink, angle: *angle, source });
                }
            }
        }
        (d, from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::P2;
    use crate::render::Rgb;
    use crate::render::View;

    #[test]
    fn centre_line_balances_long_ends_and_keeps_the_short_dash_at_a_crop() {
        let mut d = Drawing::new(View { width: 120, height: 20, scale: 1., cx: 0., cy: 0., angle: 0. });
        let ink = Rgb(0, 0, 0);
        let dash = [12., 3., 2., 3.];
        assert!(d.balanced_dashes(&[(0., 0.), (78., 0.)], Some(&dash), 1., ink, None));
        let spans: Vec<_> = d
            .prims
            .iter()
            .filter_map(|p| match p {
                Prim::Line { pts, .. } => Some((pts[0].0.round(), pts[1].0.round())),
                _ => None,
            })
            .collect();
        assert_eq!(spans, [(0., 5.), (8., 10.), (13., 70.), (73., 78.)]);
        let parts = clipped_dash(&[(0., 0.), (80., 0.)], false, Some(&dash), 1., ink, (16., -1.), (40., 1.)).unwrap();
        assert!(matches!(&parts[0], Prim::Line { pts, dash: None, .. } if pts == &[(16., 0.), (17., 0.)]));
    }

    #[test]
    fn a_crop_cuts_lines_and_fills_at_its_edge_and_keeps_the_model_where_it_was() {
        let view = View { angle: 30.0, scale: 0.1, cx: 500.0, cy: 200.0, width: 400, height: 300 };
        let mut d = Drawing::new(view);
        // A line across the whole drawing, a square half in, and one wholly out.
        d.push(Prim::Line { pts: vec![(0.0, 150.0), (400.0, 150.0)], width: 1.0, color: Rgb(0, 0, 0), dash: None, closed: false });
        d.push(Prim::Fill {
            alpha: 255,
            rings: vec![vec![(50.0, 50.0), (150.0, 50.0), (150.0, 150.0), (50.0, 150.0)]],
            color: Rgb(9, 9, 9),
        });
        d.push(Prim::Fill { alpha: 255, rings: vec![vec![(350.0, 0.0), (390.0, 0.0), (390.0, 40.0)]], color: Rgb(9, 9, 9) });
        let (c, from) = d.cropped((100.0, 100.0), (300.0, 200.0));
        assert_eq!(from, vec![0, 1], "what lies outside is gone");
        assert_eq!((c.view.width, c.view.height), (200, 100));
        match &c.prims[0] {
            Prim::Line { pts, .. } => assert_eq!(pts, &vec![(0.0, 50.0), (200.0, 50.0)]),
            _ => panic!("not what was cut"),
        }
        match &c.prims[1] {
            Prim::Fill { rings, .. } => {
                let xs: Vec<f32> = rings[0].iter().map(|p| p.0).collect();
                assert!(xs.iter().all(|x| (0.0..=50.0).contains(x)), "{rings:?}");
            }
            _ => panic!("not what was cut"),
        }
        // A point of the model is at the same place in both, the crop's corner off.
        let p = P2(520.0, 180.0);
        let (a, b) = (view.px(p), c.view.px(p));
        assert!((a.0 - 100.0 - b.0).abs() < 1e-3 && (a.1 - 100.0 - b.1).abs() < 1e-3, "{a:?} {b:?}");
    }
}
