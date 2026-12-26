//! PDF for sheets and views, written with krilla (MIT/Apache, the PDF writer Typst uses): a page a drawing, its lines and
//! fills as paths, its pictures as images; or each page a picture of itself (`raster`). The lettering is our strokes, so a
//! page needs no fonts. A file may be an archive (PDF/A-1b, 2b, 2u, 3b, 4), which krilla checks as it writes: a file that
//! wouldn't be one is refused, not written.

use crate::geom::P2;
use crate::render::Drawing;
use crate::render::Prim;
use crate::render::Rgb;
use krilla::Document;
use krilla::SerializeSettings;
use krilla::configure::ConfigurationBuilder;
use krilla::geom::PathBuilder;
use krilla::geom::Point;
use krilla::geom::Rect;
use krilla::geom::Size;
use krilla::geom::Transform;
use krilla::image::BitsPerComponent;
use krilla::image::CustomImage;
use krilla::image::Image;
use krilla::image::ImageColorspace;
use krilla::metadata::DateTime;
use krilla::metadata::Metadata;
use krilla::outline::Outline;
use krilla::outline::OutlineNode;
use krilla::page::PageSettings;
use krilla::paint::Fill;
use krilla::paint::FillRule;
use krilla::paint::LineCap;
use krilla::paint::LineJoin;
use krilla::paint::Stroke;
use krilla::paint::StrokeDash;
use krilla::surface::Surface;
pub use openarchistudio_model::pdf::*;
use std::hash::Hash;
use std::hash::Hasher;
use std::sync::Arc;

/// Where a drawing lies on its page: `k` paper mm to the drawing's pixel, its pixel (0, 0) `at` mm from the paper's top left
/// corner, and drawn only inside `clip` (left, top, width, height, mm from the top left) when there is one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub k: f64,
    pub at: P2,
    pub clip: Option<[f64; 4]>,
}

/// A page made a picture: width and height in pixels and their RGBA, covering the whole paper.
pub type Picture = (u32, u32, Vec<u8>);

/// A page: a drawing on `paper` mm, where `place` puts it (none, at full size from the corner: a sheet on its own paper), and
/// its title in the file's bookmarks, if it has one. `marks` are hairlines on the paper (mm from its top left: a tiled page's
/// cut marks), and `picture`, when there is one, is printed in the drawing's place: the page made a picture.
pub struct Page<'a> {
    pub drawing: &'a Drawing,
    pub paper: P2,
    pub place: Option<Place>,
    pub title: Option<String>,
    pub marks: Vec<[P2; 2]>,
    pub picture: Option<Picture>,
}

impl<'a> Page<'a> {
    /// `drawing` at full size from the corner of `paper`, untitled.
    pub fn new(drawing: &'a Drawing, paper: P2) -> Page<'a> {
        Page { drawing, paper, place: None, title: None, marks: Vec::new(), picture: None }
    }
}

/// The creating application's default name.
pub const CREATOR: &str = "OpenArchiStudio";

/// The producing application's default name, including this build's version.
pub fn producer() -> String {
    format!("{CREATOR} {}", env!("CARGO_PKG_VERSION"))
}

/// Points to the mm.
const PT: f64 = 72.0 / 25.4;

/// A picture of RGB pixels and, when any isn't all there, their alpha: an image krilla writes as it is.
#[derive(Clone)]
struct Pixels {
    size: (u32, u32),
    rgb: Arc<Vec<u8>>,
    alpha: Option<Arc<Vec<u8>>>,
    profile: Option<Arc<Vec<u8>>>,
    hash: u64,
}

impl Hash for Pixels {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.hash.hash(state);
    }
}

impl CustomImage for Pixels {
    fn color_channel(&self) -> &[u8] {
        &self.rgb
    }
    fn alpha_channel(&self) -> Option<&[u8]> {
        self.alpha.as_deref().map(Vec::as_slice)
    }
    fn bits_per_component(&self) -> BitsPerComponent {
        BitsPerComponent::Eight
    }
    fn size(&self) -> (u32, u32) {
        self.size
    }
    fn icc_profile(&self) -> Option<&[u8]> {
        self.profile.as_deref().map(Vec::as_slice)
    }
    fn color_space(&self) -> ImageColorspace {
        ImageColorspace::Rgb
    }
}

/// RGBA pixels as an image: their alpha kept where any isn't opaque, unless `opaque` asks it laid on white (PDF/A-1 has
/// nothing see-through). None when the pixels aren't as many as the size says.
fn image(width: u32, height: u32, rgba: &[u8], opaque: bool, interpolate: bool, profile: Option<Vec<u8>>) -> Option<Image> {
    let n = (width as usize).checked_mul(height as usize)?;
    if width == 0 || height == 0 || rgba.len() != n.checked_mul(4)? {
        return None;
    }
    let pixels = rgba.as_chunks::<4>().0;
    let clear = pixels.iter().any(|[.., a]| *a < 255);
    let over_white = |c: u8, a: u8| ((u16::from(c) * u16::from(a) + 255 * (255 - u16::from(a))) / 255) as u8;
    let mut rgb: Vec<u8> = if clear && opaque {
        pixels.iter().flat_map(|[r, g, b, a]| [over_white(*r, *a), over_white(*g, *a), over_white(*b, *a)]).collect()
    } else {
        pixels.iter().flat_map(|[r, g, b, _]| [*r, *g, *b]).collect()
    };
    let alpha = (clear && !opaque).then(|| pixels.iter().map(|[.., a]| *a).collect::<Vec<u8>>());
    if let Some(mask) = &alpha {
        extend_under_mask(width as usize, &mut rgb, mask);
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (width, height, &rgb, &alpha, &profile, interpolate).hash(&mut h);
    let pixels =
        Pixels { size: (width, height), rgb: Arc::new(rgb), alpha: alpha.map(Arc::new), profile: profile.map(Arc::new), hash: h.finish() };
    Image::from_custom(pixels, interpolate).ok()
}

// PDF readers filter colour and the soft mask independently. A clear
// black texel next to white then shows as a grey fringe. Extend colour
// underneath zero alpha only. Two distance sweeps cover both directions
// without changing the source, the mask or any partly visible pixel.
fn extend_under_mask(width: usize, rgb: &mut [u8], alpha: &[u8]) {
    if !alpha.contains(&0) {
        return;
    }
    let mut distance: Vec<u8> = alpha.iter().map(|&a| if a == 0 { u8::MAX } else { 0 }).collect();
    let mut extend = |i: usize, from: usize| {
        let d = distance[from].saturating_add(1);
        if d < distance[i] {
            distance[i] = d;
            rgb.copy_within(3 * from..3 * from + 3, 3 * i);
        }
    };
    for (i, &a) in alpha.iter().enumerate() {
        if a != 0 {
            continue;
        }
        if i >= width {
            extend(i, i - width);
        }
        if i % width != 0 {
            extend(i, i - 1);
        }
    }
    for i in (0..alpha.len()).rev() {
        if alpha[i] != 0 {
            continue;
        }
        if i + width < alpha.len() {
            extend(i, i + width);
        }
        if (i + 1) % width != 0 {
            extend(i, i + 1);
        }
    }
}

fn colour(c: Rgb) -> krilla::color::rgb::Color {
    krilla::color::rgb::Color::new(c.0, c.1, c.2)
}

/// A path through `pts`, closed or not; none when it has no length to draw.
fn path(rings: &[&[(f32, f32)]], closed: bool) -> Option<krilla::geom::Path> {
    let mut pb = PathBuilder::new();
    for pts in rings {
        let mut points = pts.iter().filter(|(x, y)| x.is_finite() && y.is_finite());
        let Some((x, y)) = points.next() else { continue };
        pb.move_to(*x, *y);
        for (x, y) in points {
            pb.line_to(*x, *y);
        }
        if closed {
            pb.close();
        }
    }
    pb.finish()
}

/// Preserve the placed file in a vector PDF. In particular a JPEG must
/// never make a round trip through preview pixels or a second encoder.
fn placed_picture(surface: &mut Surface, src: &crate::render::PictureSource, clip: Size, opaque: bool) -> Option<()> {
    let [x, y, w, h] = src.rect;
    let size = Size::from_wh(w.abs(), h.abs())?;
    let image = if src.data.starts_with(&[0xff, 0xd8, 0xff]) {
        Image::from_jpeg(src.data.clone().into(), true).ok()?
    } else if !opaque && src.data.starts_with(b"\x89PNG\r\n\x1a\n") {
        // Keep the original depth and colour space for other PNGs.
        if src.data.get(24..26) == Some(&[8, 6]) {
            let (frame, rgba, profile) = crate::texture::png_frame(&src.data, true).ok()?;
            image(frame.width, frame.height, &rgba, false, true, profile)?
        } else {
            Image::from_png(src.data.clone().into(), true).ok()?
        }
    } else {
        return None;
    };
    let mut path = PathBuilder::new();
    path.push_rect(Rect::from_xywh(0., 0., clip.width(), clip.height())?);
    surface.push_clip_path(&path.finish()?, &FillRule::NonZero);
    surface.push_transform(&Transform::from_row(w.signum(), 0., 0., h.signum(), x, y));
    surface.draw_image(image, size);
    surface.pop();
    surface.pop();
    Some(())
}

/// Draws the drawing of a page on `surface`, in points from the paper's top left.
fn draw(surface: &mut Surface, d: &Drawing, place: Option<Place>, opaque: bool) {
    let Place { k, at, clip } = place.unwrap_or(Place { k: 1.0 / d.view.scale, at: P2(0.0, 0.0), clip: None });
    let mut pushed = 0;
    if let Some([l, t, w, h]) = clip {
        let rect = Rect::from_xywh((l * PT) as f32, (t * PT) as f32, (w * PT) as f32, (h * PT) as f32);
        let clip = rect.and_then(|r| {
            let mut pb = PathBuilder::new();
            pb.push_rect(r);
            pb.finish()
        });
        if let Some(clip) = clip {
            surface.push_clip_path(&clip, &FillRule::NonZero);
            pushed += 1;
        }
    }
    let s = (k * PT) as f32;
    surface.push_transform(&Transform::from_row(s, 0.0, 0.0, s, (at.0 * PT) as f32, (at.1 * PT) as f32));
    pushed += 1;
    for (i, p) in d.paint_prims() {
        match p {
            Prim::Text { .. } => continue,
            Prim::Fill { alpha, rings, color } => {
                let rings: Vec<&[(f32, f32)]> = rings.iter().map(Vec::as_slice).collect();
                let Some(path) = path(&rings, true) else { continue };
                surface.set_stroke(None);
                // PDF/A-1 has no transparency. Composite on paper as for RGBA images.
                let (ink, a) = if opaque && *alpha < 255 {
                    let mix = |x: u8| 255 - (((255 - u16::from(x)) * u16::from(*alpha) + 127) / 255) as u8;
                    (Rgb(mix(color.0), mix(color.1), mix(color.2)), 255)
                } else {
                    (*color, *alpha)
                };
                let opacity = krilla::num::NormalizedF32::new(f32::from(a) / 255.).unwrap_or(krilla::num::NormalizedF32::ONE);
                surface.set_fill(Some(Fill { paint: colour(ink).into(), opacity, rule: FillRule::NonZero }));
                surface.draw_path(&path);
            }
            Prim::Line { pts, width, color, dash, closed } => {
                let Some(path) = path(&[pts], *closed) else { continue };
                let dash = dash
                    .as_ref()
                    .filter(|d| !d.is_empty() && d.iter().all(|x| x.is_finite() && *x >= 0.0) && d.iter().sum::<f32>() > 0.0)
                    .map(|d| StrokeDash { array: d.clone(), offset: 0.0 });
                let join = if d.mitred(i) { LineJoin::Miter } else { LineJoin::Round };
                surface.set_fill(None);
                surface.set_stroke(Some(Stroke {
                    paint: colour(*color).into(),
                    width: if width.is_finite() { width.max(0.0) } else { 0.0 },
                    miter_limit: 10.0,
                    line_cap: LineCap::Round,
                    line_join: join,
                    dash,
                    ..Stroke::default()
                }));
                surface.draw_path(&path);
            }
            Prim::Image { at, width, height, rgba, angle, source, .. } => {
                let Some(size) = Size::from_wh(*width as f32, *height as f32) else {
                    continue;
                };
                surface.push_transform(&Transform::from_translate(at.0, at.1));
                if angle.is_finite() && *angle != 0.0 {
                    surface.push_transform(&Transform::from_rotate_at(angle.to_degrees(), *width as f32 / 2.0, *height as f32 / 2.0));
                }
                if source.as_deref().and_then(|src| placed_picture(surface, src, size, opaque)).is_none()
                    && let Some(img) = image(*width, *height, rgba, opaque, false, None)
                {
                    surface.draw_image(img, size);
                }
                if angle.is_finite() && *angle != 0.0 {
                    surface.pop();
                }
                surface.pop();
            }
        }
    }
    for _ in 0..pushed {
        surface.pop();
    }
}

/// Hairlines on the paper, mm from its top left.
fn marks(surface: &mut Surface, marks: &[[P2; 2]]) {
    let mut pb = PathBuilder::new();
    for [a, b] in marks {
        pb.move_to((a.0 * PT) as f32, (a.1 * PT) as f32);
        pb.line_to((b.0 * PT) as f32, (b.1 * PT) as f32);
    }
    let Some(path) = pb.finish() else { return };
    surface.set_fill(None);
    surface.set_stroke(Some(Stroke { paint: colour(Rgb(0, 0, 0)).into(), width: 0.0, ..Stroke::default() }));
    surface.draw_path(&path);
}

/// The pages, each a drawing of `paper` mm, as a PDF file.
pub fn pdf(pages: &[(&Drawing, P2)]) -> Vec<u8> {
    let pages: Vec<Page> = pages.iter().map(|(drawing, paper)| Page::new(drawing, *paper)).collect();
    // An ordinary PDF of pages that can be drawn is always written.
    document(&pages, &Settings::default()).unwrap_or_default()
}

/// A date krilla writes, of seconds since 1970.
fn date(secs: u64) -> Option<DateTime> {
    let s = crate::ifc::utc(secs);
    let n = |a: usize, b: usize| s.get(a..b).and_then(|x| x.parse::<u8>().ok());
    let year = s.get(0..4).and_then(|x| x.parse::<u16>().ok())?;
    Some(DateTime::new(year).month(n(5, 7)?).day(n(8, 10)?).hour(n(11, 13)?).minute(n(14, 16)?).second(n(17, 19)?))
}

/// The pages as a PDF file written as `settings` asks, with a bookmark for each that has a title. Fails when the file
/// can't be what is asked (an archive it wouldn't pass as), saying why.
pub fn document(pages: &[Page], settings: &Settings) -> Result<Vec<u8>, String> {
    document_with(pages, settings, true)
}

pub fn document_with(pages: &[Page], settings: &Settings, compress: bool) -> Result<Vec<u8>, String> {
    let mut configuration = ConfigurationBuilder::new();
    match settings.archive.krilla() {
        Some(a) => configuration = configuration.with_archival_validator(a),
        None => configuration = configuration.with_version(settings.version.krilla()),
    }
    let configuration = configuration.finish().map_err(|e| format!("the PDF can't be written so: {e:?}"))?;
    let mut doc = Document::new_with(SerializeSettings {
        compress_content_streams: compress,
        enable_tagging: false,
        configuration,
        ..SerializeSettings::default()
    });
    let opaque = settings.archive == Archive::A1b;
    let mut outline = Outline::new();
    for (index, page) in pages.iter().enumerate() {
        let (w, h) = ((page.paper.0 * PT) as f32, (page.paper.1 * PT) as f32);
        let Some(size) = PageSettings::from_wh(w, h) else {
            return Err(format!("a page of {:.1} × {:.1} mm can't be printed", page.paper.0, page.paper.1));
        };
        let mut p = doc.start_page_with(size);
        let mut surface = p.surface();
        match &page.picture {
            Some((pw, ph, rgba)) => {
                if let (Some(img), Some(size)) = (image(*pw, *ph, rgba, true, false, None), Size::from_wh(w, h)) {
                    surface.draw_image(img, size);
                }
            }
            None => {
                // Some imported masters have a print driver origin centred
                // on a whole number of typographical points. Preserve it for
                // actual-size publication, never for a user-defined placement.
                let place = page.place.or_else(|| {
                    page.drawing.rounded_print_origin.then(|| {
                        let delta = |mm: f64| ((mm * PT).round() - mm * PT) / (2. * PT);
                        Place { k: 1. / page.drawing.view.scale, at: P2(delta(page.paper.0), delta(page.paper.1)), clip: None }
                    })
                });
                draw(&mut surface, page.drawing, place, opaque)
            }
        }
        marks(&mut surface, &page.marks);
        surface.finish();
        p.finish();
        if let Some(title) = &page.title {
            let to = krilla::destination::XyzDestination::new(index, Point::from_xy(0.0, 0.0));
            outline.push_child(OutlineNode::new(title.chars().take(256).collect(), to));
        }
    }
    doc.set_outline(outline);
    let title = settings.title.clone().or_else(|| pages.iter().find_map(|p| p.title.clone()));
    let mut metadata = Metadata::new();
    let creator = settings.creator.as_deref().unwrap_or(CREATOR);
    if !creator.trim().is_empty() {
        metadata = metadata.creator(creator.to_string());
    }
    let producer = settings.producer.clone().unwrap_or_else(producer);
    if !producer.trim().is_empty() {
        metadata = metadata.producer(producer);
    }
    let given = |s: &Option<String>| s.as_ref().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    if let Some(t) = given(&title) {
        metadata = metadata.title(t);
    }
    if let Some(a) = given(&settings.author) {
        metadata = metadata.authors(vec![a]);
    }
    if let Some(s) = given(&settings.subject) {
        metadata = metadata.description(s);
    }
    let keywords: Vec<String> = settings.keywords.iter().map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).collect();
    if !keywords.is_empty() {
        metadata = metadata.keywords(keywords);
    }
    // An archive is dated (PDF/A-1 needs it): now, unless the settings say when.
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs());
    let created = settings.created.or_else(|| (settings.archive != Archive::None).then(now).flatten());
    if let Some(d) = created.and_then(date) {
        metadata = metadata.creation_date(d);
    }
    doc.set_metadata(metadata);
    doc.finish().map_err(|e| match e {
        krilla::error::KrillaError::Validation(errors) => {
            let why: Vec<String> = errors.iter().take(5).map(|(e, _)| format!("{e:?}")).collect();
            format!("the file wouldn't be {}: {}", settings.archive.label(), why.join("; "))
        }
        e => format!("the PDF couldn't be written: {e:?}"),
    })
}

/// A one-page file of `d` on `paper`, its content streams left as text: what the tests read.
#[cfg(any(test, feature = "oracles"))]
#[allow(clippy::unwrap_used)]
pub fn contents(d: &Drawing, paper: P2) -> (String, Vec<u8>) {
    let bytes = document_with(&[Page::new(d, paper)], &Settings::default(), false).unwrap();
    (String::from_utf8_lossy(&bytes).into_owned(), bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_with_clear_parts_keeps_its_mask_but_not_in_pdf_a_1() {
        let mut pixels = [0, 0, 0, 20, 40, 60, 0, 0, 0, 140, 180, 190, 0, 0, 0, 0, 0, 0];
        extend_under_mask(3, &mut pixels, &[0, 128, 0, 255, 0, 0]);
        assert_eq!(&pixels[3..9], &[20, 40, 60, 20, 40, 60]);
        assert_eq!(&pixels[9..12], &[140, 180, 190]);
        assert!(pixels.iter().all(|&x| x != 0));
        let mut d = Drawing::new(crate::render::View { angle: 0.0, scale: 1.0, cx: 0.0, cy: 0.0, width: 10, height: 10 });
        d.push(Prim::Image {
            at: (0.0, 0.0),
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 0, 0],
            ink: false,
            angle: 0.0,
            source: None,
        });
        let mask = |archive| {
            let bytes = document(&[Page::new(&d, P2(10.0, 10.0))], &Settings { archive, ..Settings::default() }).unwrap();
            bytes.windows(6).any(|w| w == b"/SMask")
        };
        assert!(mask(Archive::None));
        assert!(!mask(Archive::A1b));
    }
}
