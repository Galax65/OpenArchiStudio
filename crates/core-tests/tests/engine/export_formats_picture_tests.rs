use openarchistudio_core::engine::Session;
use openarchistudio_core::export::Ctx;
use openarchistudio_core::export::Format as _;
use openarchistudio_core::export::Options;
use openarchistudio_core::export::Prepared;
use openarchistudio_core::export::Takes;
use openarchistudio_core::export::formats::picture::*;
use openarchistudio_core::export::page::Colour;
use openarchistudio_core::export::page::PageSetup;
use openarchistudio_core::export::page::Scale;
use openarchistudio_core::export::prepare;
use std::sync::Arc;

fn plan() -> (Session, Prepared) {
    let mut s = Session::new();
    s.script(r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}"#).unwrap();
    let m: Arc<_> = s.model.clone();
    let p = prepare(&m, &m, Some(100000), Takes::Drawing).unwrap();
    (s, p)
}

fn decode(bytes: &[u8]) -> tiny_skia::Pixmap {
    tiny_skia::Pixmap::decode_png(bytes).unwrap()
}

#[test]
fn a_plan_on_a4_at_100_dpi_is_a_picture_of_that_size_with_its_walls_on_it() {
    let (_s, p) = plan();
    let options = Options {
        page: PageSetup { paper: Some("A4".into()), scale: Scale::Fit, dpi: Some(100), ..PageSetup::default() },
        ..Options::default()
    };
    let out = Png.write(&[p], &options, &Ctx::quiet()).unwrap();
    assert_eq!(out.len(), 1);
    let pm = decode(&out[0].bytes);
    // A4 landscape at 100 dpi: 1169 × 827.
    assert_eq!((pm.width(), pm.height()), (1169, 827));
    let dark = pm.pixels().iter().filter(|c| c.red() < 100).count();
    assert!(dark > 1000, "the walls are drawn: {dark} dark pixels");
}

#[test]
fn a_plan_tiled_on_two_pages_is_two_numbered_pictures() {
    let (_s, p) = plan();
    // 8 m at 1:20 is 400 mm and more: two A3 pages across at least.
    let options = Options {
        page: PageSetup { paper: Some("A3".into()), scale: Scale::Custom(20.0), dpi: Some(36), ..PageSetup::default() },
        ..Options::default()
    };
    let out = Png.write(&[p], &options, &Ctx::quiet()).unwrap();
    assert!(out.len() >= 2);
    assert_eq!(out[0].suffix.as_deref(), Some("1"));
}

#[test]
fn grey_prints_no_colour() {
    let (_s, p) = plan();
    let options = Options {
        page: PageSetup { scale: Scale::Fit, paper: Some("A5".into()), colour: Colour::Grey, dpi: Some(50), ..PageSetup::default() },
        ..Options::default()
    };
    // A5 isn't a size this knows: say so, not print.
    assert!(Png.write(&[p], &options, &Ctx::quiet()).unwrap_err().contains("A5"));
    let (_s, p) = plan();
    let options = Options { page: PageSetup { paper: Some("A4".into()), ..options.page }, ..Options::default() };
    let pm = decode(&Png.write(&[p], &options, &Ctx::quiet()).unwrap()[0].bytes);
    assert!(pm.pixels().iter().all(|c| c.red() == c.green() && c.green() == c.blue()));
}

/// The plan on A4 at 72 dpi, in `colour`.
fn a4(colour: Colour) -> Options {
    Options {
        page: PageSetup { paper: Some("A4".into()), scale: Scale::Fit, dpi: Some(72), colour, ..PageSetup::default() },
        ..Options::default()
    }
}

#[test]
fn a_jpeg_is_the_png_picture_at_its_dpi_and_grey_in_one_channel() {
    use zune_jpeg::JpegDecoder;
    use zune_jpeg::zune_core::bytestream::ZCursor;
    let png = decode(&Png.write(&[plan().1], &a4(Colour::Colour), &Ctx::quiet()).unwrap()[0].bytes);
    let out = Jpeg.write(&[plan().1], &a4(Colour::Colour), &Ctx::quiet()).unwrap();
    let b = &out[0].bytes;
    // JFIF, its density 72 dots an inch.
    assert_eq!(&b[..3], &[0xFF, 0xD8, 0xFF]);
    assert_eq!(&b[6..11], b"JFIF\0");
    assert_eq!((b[13], u16::from_be_bytes([b[14], b[15]])), (1, 72));
    let mut d = JpegDecoder::new(ZCursor::new(b.as_slice()));
    let rgb = d.decode().unwrap();
    assert_eq!(d.dimensions(), Some((png.width() as usize, png.height() as usize)));
    // The same picture, near enough for a lossy one: on average a few levels off.
    let off: u64 =
        rgb.iter().zip(png.data().as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]])).map(|(a, b)| u64::from(a.abs_diff(b))).sum();
    assert!(off / (rgb.len() as u64) < 6, "{} levels off on average", off / rgb.len() as u64);
    // Lower quality, smaller; grey, a channel.
    let rough = Options { quality: Some(20), ..a4(Colour::Colour) };
    assert!(Jpeg.write(&[plan().1], &rough, &Ctx::quiet()).unwrap()[0].bytes.len() < b.len());
    let grey = Jpeg.write(&[plan().1], &a4(Colour::Grey), &Ctx::quiet()).unwrap();
    let mut d = JpegDecoder::new(ZCursor::new(grey[0].bytes.as_slice()));
    d.decode_headers().unwrap();
    assert_eq!(d.input_colorspace().map(|c| c.num_components()), Some(1));
}

#[test]
fn an_svg_is_the_drawing_as_lines() {
    let (_s, p) = plan();
    let out = Svg.write(&[p], &Options::default(), &Ctx::quiet()).unwrap();
    let text = String::from_utf8(out[0].bytes.clone()).unwrap();
    assert!(text.starts_with("<svg") || text.starts_with("<?xml"));
}

#[test]
fn a_cancelled_export_stops() {
    let (_s, p) = plan();
    let ctx = Ctx { cancelled: &|| true, progress: &|_, _, _| {} };
    assert!(Png.write(&[p], &Options::default(), &ctx).is_err());
}
