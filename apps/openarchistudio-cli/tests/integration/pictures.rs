//! Exported pictures read back by another decoder than the one that wrote them.
use openarchistudio_core::engine::Session;
use serde_json::json;

#[test]
fn a_jpeg_xl_is_the_png_picture_to_the_pixel() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new();
    s.script(r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}"#).unwrap();
    for (colour, channels) in [("colour", 3), ("grey", 1)] {
        let mut write = |format: &str| {
            let path = dir.path().join(format!("{colour}.{format}"));
            let page = json!({"paper": "A4", "scale": "fit", "dpi": 72, "colour": colour});
            let said = s.execute("export", &json!({"format": format, "view": 100000, "path": path, "page": page})).unwrap();
            assert_eq!(said["failed"], json!([]), "{said}");
            std::fs::read(path).unwrap()
        };
        let png = tiny_skia::Pixmap::decode_png(&write("png")).unwrap();
        let image = jxl_oxide::JxlImage::builder().read(write("jxl").as_slice()).unwrap();
        assert_eq!((image.width(), image.height()), (png.width(), png.height()));
        let pixels = image.render_frame(0).unwrap().image_all_channels();
        assert_eq!(pixels.channels(), channels);
        let want: Vec<u8> = png.data().as_chunks::<4>().0.iter().flat_map(|p| p[..channels].to_vec()).collect();
        assert!(want.iter().any(|v| *v < 100), "the walls are drawn");
        let got: Vec<u8> = pixels.buf().iter().map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8).collect();
        assert!(got == want, "lossless: {} values differ", got.iter().zip(&want).filter(|(a, b)| a != b).count());
    }
}
