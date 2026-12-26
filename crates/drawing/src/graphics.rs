//! What `graphics` has beside its part in `openarchistudio-model`.

use crate::render::Drawing;
use crate::render::Part;
use crate::render::Prim;
use crate::render::Rgb;
pub use openarchistudio_model::graphics::*;

/// `d` with its primitives drawn as the view says: the colours, weights and dashes of each
/// element's lines in projection and cut, its fills, lighter in halftone.
pub fn dress(look: &Look, d: &mut Drawing) {
    if look.paint.is_empty() && look.sub_paint.is_empty() && !look.linked {
        return;
    }
    let paper = d.paper();
    let subs = &d.subs;
    for (i, (((prim, owner), part), pen)) in d.prims.iter_mut().zip(&d.owners).zip(&d.parts).zip(d.pens.iter_mut()).enumerate() {
        let sub = subs.get(i).copied().flatten();
        let of_sub = owner.zip(sub).and_then(|k| look.sub_paint.get(&k));
        let Some(over) = of_sub.or_else(|| owner.and_then(|id| look.over(id))) else { continue };
        let style = if *part == Part::Cut { &over.cut } else { &over.projection };
        for prim in prim.paint_mut() {
            match prim {
                Prim::Line { color, dash, .. } => {
                    if *part != Part::Pattern
                        && let Some([r, g, b]) = style.color
                    {
                        *color = Rgb(r, g, b);
                    }
                    if !matches!(part, Part::Text | Part::Pattern) {
                        if let Some(p) = style.weight {
                            *pen = Some(p);
                        }
                        if let Some(k) = style.dash {
                            *dash = k.pattern(paper);
                        }
                    }
                    if over.halftone {
                        *color = look.fade.apply(*color);
                    }
                }
                Prim::Fill { color, .. } => {
                    if *part == Part::LinePattern {
                        if let Some([r, g, b]) = style.color {
                            *color = Rgb(r, g, b);
                        }
                        if pen.is_some()
                            && let Some(p) = style.weight
                        {
                            *pen = Some(p);
                        }
                    } else if *part != Part::Pattern
                        && let Some([r, g, b]) = style.fill
                    {
                        *color = Rgb(r, g, b);
                    }
                    if over.halftone {
                        *color = look.fade.apply(*color);
                    }
                }
                Prim::Image { .. } | Prim::Text { .. } => {}
            }
        }
    }
}
