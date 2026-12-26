//! Pictures and drawings of a view or a sheet: PNG, JPEG and JPEG XL, a picture a page at the page setup's resolution; SVG, the
//! drawing as lines.
//!
//! JPEG is lossy, at the options' quality (90 if none); JPEG XL is lossless (zune-jpegxl: the only lossy JPEG XL encoder in Rust
//! is AGPL). A page in grey or black and white is written as one channel of grey.

use super::super::Content;
use super::super::Ctx;
use super::super::Family;
use super::super::Format;
use super::super::Options;
use super::super::Out;
use super::super::Paged;
use super::super::Prepared;
use super::super::Takes;
use super::super::page;
use super::styled;
use crate::render;

/// The one drawing a picture format writes.
fn drawing(items: &[Prepared]) -> Result<(&Prepared, &Paged), String> {
    match items {
        [item] => match &item.content {
            Content::Drawing(paged) => Ok((item, paged)),
            _ => Err(format!("{} has no drawing to make a picture of", item.title)),
        },
        _ => Err("a picture is of one view or sheet".to_string()),
    }
}

/// Each page of `paged` laid by `setup`, as RGBA pixels at its resolution: width, height and pixels.
pub(crate) fn pages(paged: &Paged, setup: &page::PageSetup, ctx: &Ctx) -> Result<Vec<(u32, u32, Vec<u8>)>, String> {
    let layout = paged.layout(setup)?;
    let restyled = styled(&paged.drawing, setup);
    let drawing = restyled.as_ref().unwrap_or(&paged.drawing);
    let px = f64::from(setup.dpi()) / 25.4;
    let (width, height) = ((layout.paper.0 * px).round().max(1.0) as u32, (layout.paper.1 * px).round().max(1.0) as u32);
    let mut out = Vec::new();
    for tile in &layout.pages {
        if (ctx.cancelled)() {
            return Err("stopped".to_string());
        }
        let place = paged.place(&layout, tile);
        let clip = place.clip.map(|[l, t, w, h]| [(l * px) as f32, (t * px) as f32, (w * px) as f32, (h * px) as f32]);
        let rgba =
            render::raster(drawing, width, height, (place.k * px) as f32, ((place.at.0 * px) as f32, (place.at.1 * px) as f32), clip)?;
        out.push((width, height, rgba));
    }
    Ok(out)
}

/// Pages' pictures as files, numbered when there are several.
fn numbered(pictures: Vec<Vec<u8>>) -> Vec<Out> {
    let many = pictures.len() > 1;
    pictures.into_iter().enumerate().map(|(i, bytes)| Out { suffix: many.then(|| (i + 1).to_string()), bytes }).collect()
}

pub struct Png;

impl Format for Png {
    fn id(&self) -> &'static str {
        "png"
    }
    fn label(&self) -> &'static str {
        "PNG"
    }
    fn extension(&self) -> &'static str {
        "png"
    }
    fn family(&self) -> Family {
        Family::Raster
    }
    fn takes(&self) -> &'static [Takes] {
        &[Takes::Drawing]
    }
    fn paged(&self) -> bool {
        true
    }

    fn write(&self, items: &[Prepared], options: &Options, ctx: &Ctx) -> Result<Vec<Out>, String> {
        let (_, paged) = drawing(items)?;
        let mut files = Vec::new();
        for (width, height, rgba) in pages(paged, &options.page, ctx)? {
            let size = tiny_skia::IntSize::from_wh(width, height).ok_or("the picture's size is out of range")?;
            let pixmap = tiny_skia::Pixmap::from_vec(rgba, size).ok_or("the picture's pixels don't fit its size")?;
            files.push(pixmap.encode_png().map_err(|e| e.to_string())?);
        }
        Ok(numbered(files))
    }
}

/// A page's pixels as the channels a picture in `colour` needs: grey alone for grey and black and white, else red, green and
/// blue. The page is opaque (painted on white paper), so its alpha is dropped as it is.
fn channels(rgba: &[u8], colour: page::Colour) -> (Vec<u8>, bool) {
    match colour {
        page::Colour::Colour => (rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect(), false),
        page::Colour::Grey | page::Colour::Black => (rgba.as_chunks::<4>().0.iter().map(|p| p[0]).collect(), true),
    }
}

pub struct Jpeg;

/// The widest and tallest picture JPEG holds, pixels.
const JPEG_MAX: u32 = 65_535;

impl Format for Jpeg {
    fn id(&self) -> &'static str {
        "jpeg"
    }
    fn label(&self) -> &'static str {
        "JPEG"
    }
    fn extension(&self) -> &'static str {
        "jpg"
    }
    fn family(&self) -> Family {
        Family::Raster
    }
    fn takes(&self) -> &'static [Takes] {
        &[Takes::Drawing]
    }
    fn paged(&self) -> bool {
        true
    }

    fn write(&self, items: &[Prepared], options: &Options, ctx: &Ctx) -> Result<Vec<Out>, String> {
        let (_, paged) = drawing(items)?;
        let dpi = u16::try_from(options.page.dpi()).unwrap_or(u16::MAX);
        let mut files = Vec::new();
        for (width, height, rgba) in pages(paged, &options.page, ctx)? {
            let (Ok(w), Ok(h)) = (u16::try_from(width), u16::try_from(height)) else {
                return Err(format!("a JPEG is at most {JPEG_MAX} px a side, not {width} × {height}; lower its resolution"));
            };
            let (pixels, grey) = channels(&rgba, options.page.colour);
            let mut out = Vec::new();
            let mut encoder = jpeg_encoder::Encoder::new(&mut out, options.quality.unwrap_or(90).clamp(1, 100));
            encoder.set_density(jpeg_encoder::PixelDensity::dpi(dpi));
            let kind = if grey { jpeg_encoder::ColorType::Luma } else { jpeg_encoder::ColorType::Rgb };
            encoder.encode(&pixels, w, h, kind).map_err(|e| format!("JPEG: {e}"))?;
            files.push(out);
        }
        Ok(numbered(files))
    }
}

pub struct Jxl;

impl Format for Jxl {
    fn id(&self) -> &'static str {
        "jxl"
    }
    fn label(&self) -> &'static str {
        "JPEG XL"
    }
    fn extension(&self) -> &'static str {
        "jxl"
    }
    fn family(&self) -> Family {
        Family::Raster
    }
    fn takes(&self) -> &'static [Takes] {
        &[Takes::Drawing]
    }
    fn paged(&self) -> bool {
        true
    }

    fn write(&self, items: &[Prepared], options: &Options, ctx: &Ctx) -> Result<Vec<Out>, String> {
        use zune_core::{bit_depth::BitDepth, colorspace::ColorSpace, options::EncoderOptions};
        let (_, paged) = drawing(items)?;
        let mut files = Vec::new();
        for (width, height, rgba) in pages(paged, &options.page, ctx)? {
            let (pixels, grey) = channels(&rgba, options.page.colour);
            let space = if grey { ColorSpace::Luma } else { ColorSpace::RGB };
            let settings = EncoderOptions::new(width as usize, height as usize, space, BitDepth::Eight);
            let mut out = Vec::new();
            zune_jpegxl::JxlSimpleEncoder::new(&pixels, settings).encode(&mut out).map_err(|e| format!("JPEG XL: {e:?}"))?;
            files.push(out);
        }
        Ok(numbered(files))
    }
}

pub struct Svg;

impl Format for Svg {
    fn id(&self) -> &'static str {
        "svg"
    }
    fn label(&self) -> &'static str {
        "SVG"
    }
    fn extension(&self) -> &'static str {
        "svg"
    }
    fn family(&self) -> Family {
        Family::Vector
    }
    fn takes(&self) -> &'static [Takes] {
        &[Takes::Drawing]
    }

    fn write(&self, items: &[Prepared], options: &Options, _: &Ctx) -> Result<Vec<Out>, String> {
        let (_, paged) = drawing(items)?;
        let restyled = styled(&paged.drawing, &options.page);
        Ok(vec![Out { suffix: None, bytes: render::svg(restyled.as_ref().unwrap_or(&paged.drawing)).into_bytes() }])
    }
}
