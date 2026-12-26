//! What `titleblock` has beside its part in `openarchistudio-model`.

use crate::geom::P2;
use crate::model::Model;
use crate::render::Drawing;
use crate::render::Rgb;
pub use openarchistudio_model::titleblock::*;
use std::collections::BTreeMap;

/// Title block `tb` drawn on sheet drawing `d` with its bottom left corner at paper point `at`, mm, its fields filled in
/// from `values`.
pub fn draw(
    d: &mut Drawing,
    tb: &TitleBlock,
    at: P2,
    values: &BTreeMap<String, String>,
    images: &BTreeMap<String, crate::texture::Picture>,
) {
    let ink = |c: Option<[u8; 3]>| c.map_or(INK, |[r, g, b]| Rgb(r, g, b));
    // Its logos, under all else: a picture a pixel to a pixel at the drawing's density, its top left where its top left falls.
    for l in &tb.logos {
        let Some(picture) = images.get(&l.image) else { continue };
        let side = |mm: f64| (mm * d.view.scale).round().clamp(1.0, 8192.0) as u32;
        let (width, height) = (side(l.width), side(l.height));
        let (x, y) = d.view.px(P2(l.at.0 + at.0, l.at.1 + l.height + at.1));
        d.push(crate::render::Prim::Image {
            source: None,
            at: (x.round(), y.round()),
            width,
            height,
            rgba: picture.rgba(width, height),
            ink: false,
            angle: 0.0,
        });
    }
    for f in &tb.fills {
        // A ring inside an odd number of the others is a hole (a hatch's island): wound the other way, so it stays empty.
        let rings: Vec<Vec<(f32, f32)>> = f
            .rings
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let depth =
                    r.first().map_or(0, |p| f.rings.iter().enumerate().filter(|(j, o)| *j != i && crate::geom::contains(o, *p)).count());
                let ccw = crate::geom::area(r) >= 0.0;
                let mut r: Vec<P2> = if ccw == (depth % 2 == 0) { r.clone() } else { r.iter().rev().copied().collect() };
                r.dedup();
                r.iter().map(|p| d.view.px(*p + at)).collect()
            })
            .collect();
        // Filled by the non-zero rule, as lettering is, so the desktop's canvas leaves its holes empty too.
        let part = d.part;
        if rings.len() > 1 {
            d.part = crate::render::Part::Text;
        }
        d.push(crate::render::Prim::Fill { alpha: 255, rings, color: ink(f.color) });
        d.part = part;
    }
    for l in &tb.lines {
        let pts: Vec<P2> = l.points.iter().map(|p| *p + at).collect();
        d.line(&pts, l.pen, ink(l.color), l.closed);
    }
    for t in &tb.texts {
        let text = fill(&t.text, values);
        if text.trim().is_empty() {
            continue;
        }
        let layout = t.layout(&tb.font, &text);
        // Its top left: back along the baseline by its justification, up its capitals' height, turned with it.
        let start = match t.align {
            Align::Left => 0.0,
            Align::Center => -layout.width / 2.0,
            Align::Right => -layout.width,
        };
        let (s, c) = t.angle.to_radians().sin_cos();
        // A wrapped block is centred on its point; a single line stands on it as it always has.
        let up = if t.wrap.is_some() { layout.height / 2.0 } else { layout.size };
        let top_left = t.at + at + P2(start * c, start * s) + P2(-up * s, up * c);
        let frame = crate::render::frame_at(d, top_left, t.angle);
        crate::render::lettering(d, &layout, frame, ink(t.color));
    }
}

/// Title block `tb` on its own, filled in from `values`, as a sheet draws it: what a preview of it shows, `ROOM` mm clear
/// round it, at [`crate::sheet::DENSITY`] px a paper mm, in model `m`'s annotation pens.
pub fn preview(m: &Model, tb: &TitleBlock, values: &BTreeMap<String, String>) -> Drawing {
    const ROOM: f64 = 2.0;
    // Frame lines may extend past the block's anchor box, for example into a filing margin.
    let (mut low, mut high) = (P2(0.0, 0.0), P2(tb.width, tb.height));
    if tb.template_border {
        for point in tb.lines.iter().flat_map(|line| &line.points) {
            low = P2(low.0.min(point.0), low.1.min(point.1));
            high = P2(high.0.max(point.0), high.1.max(point.1));
        }
    }
    let extent = high - low;
    let density = crate::sheet::DENSITY * (MAX_SIZE / extent.0.max(extent.1)).min(1.0);
    let side = |mm: f64| ((mm + 2.0 * ROOM) * density).ceil() as u32;
    let center = (high + low) * 0.5;
    let view =
        crate::render::View { angle: 0.0, scale: density, cx: center.0, cy: center.1, width: side(extent.0), height: side(extent.1) };
    let mut d = Drawing::new(view);
    d.weights = m.line_weights().at(m.units.default_scale());
    draw(&mut d, tb, P2(0.0, 0.0), values, &m.images);
    d.weigh(|_| true);
    d
}
