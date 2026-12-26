//! PDF: each source's drawing laid on pages by the page setup, all in one file when the job combines them, with a bookmark
//! for each source.

use super::super::Content;
use super::super::Ctx;
use super::super::Family;
use super::super::Format;
use super::super::Options;
use super::super::Out;
use super::super::Prepared;
use super::super::Takes;
use super::styled;
use crate::export::page::Layout;
use crate::export::page::Tile;
use crate::geom::P2;
use crate::pdf::Page;
use crate::pdf::document;

pub struct Pdf;

/// Where to cut a page of a drawing tiled across several: on each edge of its printable area that meets another page, a
/// hairline in the margin at both ends of that edge, clear of the paper's edge and of the drawing. None without a margin to
/// put them in.
pub(crate) fn cut_marks(layout: &Layout, tile: &Tile) -> Vec<[P2; 2]> {
    let (m, P2(w, h)) = (layout.margin, layout.paper);
    if m < 2.0 {
        return Vec::new();
    }
    // From a fifth of the margin off the paper's edge to a fifth of it short of the drawing.
    let (near, far) = (m * 0.2, m * 0.8);
    let mut marks = Vec::new();
    let across = |x: f64, marks: &mut Vec<[P2; 2]>| {
        marks.push([P2(x, near), P2(x, far)]);
        marks.push([P2(x, h - far), P2(x, h - near)]);
    };
    let down = |y: f64, marks: &mut Vec<[P2; 2]>| {
        marks.push([P2(near, y), P2(far, y)]);
        marks.push([P2(w - far, y), P2(w - near, y)]);
    };
    if tile.col > 0 {
        across(m, &mut marks);
    }
    if tile.col + 1 < layout.cols {
        across(w - m, &mut marks);
    }
    if tile.row > 0 {
        down(m, &mut marks);
    }
    if tile.row + 1 < layout.rows {
        down(h - m, &mut marks);
    }
    marks
}

impl Format for Pdf {
    fn id(&self) -> &'static str {
        "pdf"
    }
    fn label(&self) -> &'static str {
        "PDF"
    }
    fn extension(&self) -> &'static str {
        "pdf"
    }
    fn family(&self) -> Family {
        Family::Document
    }
    fn takes(&self) -> &'static [Takes] {
        &[Takes::Drawing]
    }
    fn combines(&self) -> bool {
        true
    }
    fn paged(&self) -> bool {
        true
    }

    fn write(&self, items: &[Prepared], options: &Options, ctx: &Ctx) -> Result<Vec<Out>, String> {
        // Each source's drawing in the page setup's colours, and how it lies on its pages.
        let mut laid = Vec::new();
        for item in items {
            if (ctx.cancelled)() {
                return Err("stopped".to_string());
            }
            let Content::Drawing(paged) = &item.content else {
                return Err(format!("{} has no drawing to print", item.title));
            };
            let layout = paged.layout(&options.page)?;
            let restyled = styled(&paged.drawing, &options.page);
            laid.push((item, paged, layout, restyled));
        }
        // Pages made pictures, when asked: each source's at the setup's resolution, in its layout's order.
        let mut pictures = Vec::new();
        for (_, paged, ..) in &laid {
            pictures.push(if options.pdf.raster { Some(super::picture::pages(paged, &options.page, ctx)?) } else { None });
        }
        let mut pages = Vec::new();
        for ((item, paged, layout, restyled), pictures) in laid.iter().zip(pictures) {
            let drawing = restyled.as_ref().unwrap_or(&paged.drawing);
            let mut pictures = pictures.map(Vec::into_iter);
            for (i, tile) in layout.pages.iter().enumerate() {
                // A source's bookmark is on its first page; a source of many pages has one on each, numbered.
                let title = match layout.pages.len() {
                    1 => Some(item.title.clone()),
                    _ => Some(format!("{} ({})", item.title, i + 1)),
                };
                let marks = if options.pdf.cut_marks { cut_marks(layout, tile) } else { Vec::new() };
                let picture = pictures.as_mut().and_then(Iterator::next);
                // An unchanged sheet has a master print origin. An explicit placement,
                // region, rescale or tile instead belongs to the export page setup.
                let setup = &options.page;
                let natural = drawing.rounded_print_origin
                    && setup.paper.is_none()
                    && setup.size.is_none()
                    && setup.region.is_none()
                    && matches!(setup.scale, crate::export::page::Scale::Original)
                    && layout.margin == 0.
                    && layout.cols == 1
                    && layout.rows == 1
                    && paged.own == Some(layout.paper);
                let place = (!natural).then(|| paged.place(layout, tile));
                pages.push(Page { drawing, paper: layout.paper, place, title, marks, picture });
            }
        }
        // No bookmarks for a single page: there is nothing to go to.
        if pages.len() == 1 {
            pages.iter_mut().for_each(|p| p.title = None);
        }
        let mut settings = options.pdf.clone();
        if settings.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
            settings.title = items.first().map(|i| i.title.clone());
        }
        // Undated unless an archive standard asks for a date (`pdf::document` gives it one), so the same project prints the same bytes.
        Ok(vec![Out { suffix: None, bytes: document(&pages, &settings)? }])
    }
}
