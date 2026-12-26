//! What `view3d::background` has beside its part in `openarchistudio-model`.

use super::Camera;
use super::Image;
use crate::render::PAPER;
use crate::texture::Picture;
pub use openarchistudio_model::view3d::background::*;
use std::collections::BTreeMap;

/// `image`, a picture through `cam`, with this background where nothing is drawn: no surface there, and the paper showing.
pub fn paint(background: &Background, image: &mut Image, images: &BTreeMap<String, Picture>, cam: &Camera) {
    if background.is_none() {
        return;
    }
    let (w, h) = (image.width as usize, image.height as usize);
    let picture = background.picture().and_then(|p| images.get(p));
    let fit = match &background.fill {
        Fill::Image { fit, .. } => *fit,
        _ => Fit::Fill,
    };
    let placed = picture.map(|p| {
        let (pw, ph, px) = p.pixels();
        (pw, ph, px, fit.place((pw as f64, ph as f64), (w as f64, h as f64)))
    });
    let horizon = horizon_y(cam);
    for y in 0..h {
        let down = (y as f64 + 0.5) / h.max(1) as f64;
        let row = match background.ground {
            Some(g) if y as f64 + 0.5 >= horizon => Some(g),
            _ => background.fill.color_at(down),
        };
        for x in 0..w {
            let i = y * w + x;
            if !image.empty_at(i) {
                continue;
            }
            let c = match (&placed, row) {
                (_, Some(c)) => c,
                (Some((pw, ph, px, (on, uv))), None) => {
                    let (sx, sy) = ((x as f64 + 0.5) / w.max(1) as f64, down);
                    if sx < on[0] || sx > on[2] || sy < on[1] || sy > on[3] {
                        [PAPER.0, PAPER.1, PAPER.2]
                    } else {
                        // Nearest texel of the part shown.
                        let (u, v) = ((sx - on[0]) / (on[2] - on[0]).max(1e-9), (sy - on[1]) / (on[3] - on[1]).max(1e-9));
                        let (u, v) = (uv[0] + (uv[2] - uv[0]) * u, uv[1] + (uv[3] - uv[1]) * v);
                        let tx = ((u * *pw as f64) as usize).min(pw.saturating_sub(1));
                        let ty = ((v * *ph as f64) as usize).min(ph.saturating_sub(1));
                        let k = (ty * pw + tx) * 3;
                        match px.get(k..k + 3) {
                            Some([r, g, b]) => [*r, *g, *b],
                            _ => [PAPER.0, PAPER.1, PAPER.2],
                        }
                    }
                }
                (None, None) => continue,
            };
            if let Some(p) = image.rgba.get_mut(i * 4..i * 4 + 3) {
                p.copy_from_slice(&c);
            }
        }
    }
}
