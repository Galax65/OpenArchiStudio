//! What `underlay` has beside its part in `openarchistudio-model`.

use crate::geom::P2;
use crate::graphics;
use crate::model::Id;
use crate::model::Key;
use crate::model::Model;
use crate::render;
use crate::render::Drawing;
use crate::render::Part;
use crate::render::Prim;
use crate::render::Rgb;
use crate::render::View;
use crate::view3d::Image;
use crate::view3d::MAX_SIDE;
pub use openarchistudio_model::underlay::*;

/// An underlay as it is drawn: its lines and fills, in the target view's pixels, and the picture of what a section or an
/// elevation sees past its line, in its colour and clear elsewhere, with its top left corner.
pub struct Underlaid {
    pub drawing: Drawing,
    pub picture: Option<((f32, f32), Picture)>,
    /// Whether it is drawn over the view rather than under it.
    pub front: bool,
}

impl Underlaid {
    /// One drawing of both, the picture first: what a PNG of it shows.
    pub fn into_drawing(self) -> Drawing {
        let Underlaid { drawing, picture, .. } = self;
        let Some((at, image)) = picture else { return drawing };
        let mut d = Drawing::new(drawing.view);
        d.prims.push(Prim::Image { at, width: image.width, height: image.height, rgba: image.rgba, ink: true, angle: 0.0, source: None });
        d.owners.push(None);
        d.parts.push(Part::Projection);
        d.pens.push(None);
        d.prims.extend(drawing.prims);
        d.owners.extend(drawing.owners);
        d.parts.extend(drawing.parts);
        d.pens.extend(drawing.pens);
        d
    }

    /// Its lines, as segments in the target view's own coordinates, mm: what snapping finds on it.
    pub fn segments(&self) -> Vec<(P2, P2)> {
        segments(&self.drawing)
    }
}

/// The straight pieces of `d`'s lines, mm of its view: what a snap finds on an underlay. Hatching and lettering aren't snapped
/// to.
pub fn segments(d: &Drawing) -> Vec<(P2, P2)> {
    let mut out = Vec::new();
    for (prim, part) in d.prims.iter().zip(&d.parts) {
        let Prim::Line { pts, closed, .. } = prim else { continue };
        if !matches!(part, Part::Projection | Part::Cut) {
            continue;
        }
        let mm: Vec<P2> = pts.iter().map(|q| micron(d.view.mm(*q))).collect();
        out.extend(mm.windows(2).map(|w| (w[0], w[1])));
        if *closed
            && mm.len() > 2
            && let (Some(a), Some(b)) = (mm.last(), mm.first())
        {
            out.push((*a, *b));
        }
    }
    out.retain(|(a, b)| a.dist(*b) > 1e-6 && a.is_finite() && b.is_finite());
    out
}

/// View `target`'s underlay through `view`, as [`draw_cancellable`] draws it.
pub fn draw(m: &Model, target: impl Key, view: View) -> Option<Underlaid> {
    draw_cancellable(m, None, target, view, &|| false).flatten()
}

/// View `target`'s underlay through `view` (the target's own framing), none when it shows none; the outer none when
/// `cancelled`. A section's or an elevation's is drawn from `work`, when it is the model's (else from work made here).
pub fn draw_cancellable(
    m: &Model,
    work: Option<&render::SectionWork>,
    target: impl Key,
    view: View,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Option<Underlaid>> {
    let Some(u) = shown(m, target) else { return Some(None) };
    let Some(source) = m.elements.id(u.view) else { return Some(None) };
    let Some(through) = source_view(m, target, u, view) else { return Some(None) };
    let (raw, picture) = match kind(m, source) {
        Some(Kind::Plan) => (render::draw(m, source, through), None),
        Some(Kind::Section) => {
            // A section draws square to its own axes: drawn so, over a square that still covers the view once turned, then
            // turned.
            let turn = through.angle;
            let side = if turn == 0.0 {
                None
            } else {
                let (w, h) = (f64::from(view.width), f64::from(view.height));
                Some(((w * w + h * h).sqrt().ceil() as u32).clamp(1, MAX_SIDE))
            };
            let upright = match side {
                Some(s) => View { angle: 0.0, width: s, height: s, ..through },
                None => View { angle: 0.0, ..through },
            };
            let fresh;
            let work = match work {
                Some(w) => w,
                None => {
                    fresh = render::SectionWork::new_deferred_cancellable(m, cancelled)?;
                    &fresh
                }
            };
            let overlay = render::SectionOverlay::new_cancellable(m, work, source, upright, cancelled)?;
            let picture = render::section_picture_cancellable(m, work, source, upright, &[], cancelled);
            if cancelled() {
                return None;
            }
            let drawing = overlay.draw_cancellable(m, picture.as_ref(), cancelled)?;
            let shift =
                ((f64::from(view.width) - f64::from(upright.width)) / 2.0, (f64::from(view.height) - f64::from(upright.height)) / 2.0);
            let mid = (f64::from(upright.width) / 2.0, f64::from(upright.height) / 2.0);
            let to_view = |(x, y): (f32, f32)| {
                let (dx, dy) = (f64::from(x) - mid.0, f64::from(y) - mid.1);
                let (sin, cos) = turn.to_radians().sin_cos();
                let (rx, ry) = (dx * cos + dy * sin, -dx * sin + dy * cos);
                ((mid.0 + shift.0 + rx) as f32, (mid.1 + shift.1 + ry) as f32)
            };
            let mut d = Drawing::new(view);
            for (((prim, owner), part), pen) in drawing.prims.into_iter().zip(drawing.owners).zip(drawing.parts).zip(drawing.pens) {
                let mut prim = prim;
                if matches!(prim, Prim::Image { .. }) {
                    continue;
                }
                if let Prim::Text { frame, .. } = &mut prim {
                    frame.at = to_view(frame.at);
                    frame.angle -= turn.to_radians() as f32;
                }
                for p in prim.paint_mut() {
                    match p {
                        Prim::Fill { rings, .. } => rings.iter_mut().flatten().for_each(|p| *p = to_view(*p)),
                        Prim::Line { pts, .. } => pts.iter_mut().for_each(|p| *p = to_view(*p)),
                        _ => {}
                    }
                }
                d.prims.push(prim);
                d.owners.push(owner);
                d.parts.push(part);
                d.pens.push(pen);
            }
            let picture = picture.map(|p| {
                let tinted = tint(&p, u.rgb());
                if turn == 0.0 { ((0.0, 0.0), tinted) } else { turned(&tinted, turn, view) }
            });
            (d, picture)
        }
        None => return Some(None),
    };
    if cancelled() {
        return None;
    }
    let mut drawing = restyle(m, u, raw, view);
    drawing = cropped_to(m, target, drawing);
    Some(Some(Underlaid { drawing, picture, front: u.front }))
}

/// What of `raw` an underlay shows, in its colour, owned by nothing (so never picked), through `view`.
pub fn restyle(m: &Model, u: &Underlay, raw: Drawing, view: View) -> Drawing {
    let ink = u.rgb();
    let wash = |c: u8| (f64::from(c) + (255.0 - f64::from(c)) * WASH).round() as u8;
    let fill = Rgb(wash(ink.0), wash(ink.1), wash(ink.2));
    let annotation = |id: Option<Id>| {
        id.and_then(|id| m.elements.get(id)).is_some_and(|e| {
            let c = graphics::category_of(m, e);
            graphics::ANNOTATION.contains(&c) || matches!(c, "detailgroup" | "repeatingdetail" | "viewport")
        })
    };
    let mut d = Drawing::new(view);
    for ((prim, owner), part) in raw.prims.into_iter().zip(raw.owners).zip(raw.parts) {
        let text = part == Part::Text || matches!(prim, Prim::Text { .. });
        if u.hide_annotation && (text || annotation(owner)) {
            continue;
        }
        let pattern = part.is_pattern() || matches!(part, Part::LinePattern);
        let prim = match prim {
            Prim::Text { frame, layout, mut fallback } => {
                for p in &mut fallback {
                    if let Prim::Fill { color, .. } | Prim::Line { color, .. } = p {
                        *color = ink;
                    }
                }
                Prim::Text { frame, layout, fallback }
            }
            Prim::Fill { rings, alpha, .. } if text => Prim::Fill { rings, alpha, color: ink },
            Prim::Fill { rings, alpha, .. } if u.fills && pattern => Prim::Fill { rings, alpha, color: fill },
            Prim::Fill { rings, alpha, .. } if u.fills => Prim::Fill { rings, alpha, color: fill },
            Prim::Fill { .. } => continue,
            Prim::Line { .. } if pattern && !u.fills => continue,
            Prim::Line { pts, width, dash, closed, .. } => Prim::Line { pts, width, color: if pattern { fill } else { ink }, dash, closed },
            // A scan's picture: what it shows is the scan's, not the view's.
            Prim::Image { .. } => continue,
        };
        d.prims.push(prim);
        d.owners.push(None);
        d.parts.push(part);
        d.pens.push(None);
    }
    d
}

/// `d` cut to the crop region of view `target`, when it is cropped and squarely on screen: an underlay shows only what the
/// view does.
fn cropped_to(m: &Model, target: impl Key, d: Drawing) -> Drawing {
    let Some([lo, hi]) = (match kind(m, target) {
        Some(Kind::Plan) => m.shown_crop(target),
        Some(Kind::Section) => render::crop_region(m, target),
        None => None,
    }) else {
        return d;
    };
    if d.view.angle != 0.0 {
        return d;
    }
    let (a, b) = (d.view.px(lo), d.view.px(hi));
    let (plo, phi) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
    let mut out = Drawing::new(d.view);
    for (((prim, owner), part), pen) in d.prims.into_iter().zip(d.owners).zip(d.parts).zip(d.pens) {
        for piece in prim.cropped(plo, phi) {
            out.prims.push(piece);
            out.owners.push(owner);
            out.parts.push(part);
            out.pens.push(pen);
        }
    }
    out
}

/// A section's picture in one colour: its ink, as dark as each pixel was, and clear where it showed paper.
fn tint(p: &Image, ink: Rgb) -> Picture {
    let mut rgba = Vec::with_capacity(p.rgba.len());
    for px in p.rgba.as_chunks::<4>().0 {
        let dark = 255 - px[0].min(px[1]).min(px[2]);
        // What is all but paper is paper: the faint shading of surfaces would wash the whole picture over.
        let alpha = if dark < 24 { 0 } else { dark.saturating_add(dark / 2).max(96) };
        rgba.extend_from_slice(&[ink.0, ink.1, ink.2, alpha]);
    }
    Picture { width: p.width, height: p.height, rgba }
}
