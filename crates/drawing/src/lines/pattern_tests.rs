use crate::render;
use crate::render::Rgb;

#[test]
fn graphic_segments_render_as_pixels_and_keep_their_paper_size() {
    use super::{LinePattern, Segment};
    use crate::render::{Drawing, View};
    let pattern = LinePattern::paper(vec![
        Segment::Space(2.0),
        Segment::Dash(6.0),
        Segment::DotLength(2.0),
        Segment::Offset { length: 8.0, count: 3, distance: 1.0 },
        Segment::Wave { length: 8.0, frequency: 2.0, amplitude: 1.0 },
        Segment::Zigzag { length: 8.0, frequency: 2.0, amplitude: 1.0 },
        Segment::Text { length: 16.0, size: 3.0, text: "Gas 42".into() },
    ]);
    let mut d = Drawing::new(View { angle: 0.0, scale: 1.0, cx: 0.0, cy: 0.0, width: 620, height: 200 });
    d.prims = pattern.draw(&[(10.0, 100.0), (610.0, 100.0)], 10.0, 4.0, Rgb(0, 0, 0));
    let png = render::png(&d).unwrap();
    let image = tiny_skia::Pixmap::decode_png(&png).unwrap();
    let black = |x: u32, y: u32| image.pixel(x, y).unwrap().red() < 50;
    assert!(!black(20, 100), "gap is blank");
    assert!(black(40, 100), "straight segment");
    assert!(black(100, 100) && !black(104, 100), "dot is the pen diameter, centered in its segment");
    assert!(black(130, 90) && black(130, 100) && black(130, 110), "three offsets centered on the axis");
    assert!(black(200, 110) && black(220, 90), "wave peaks reach the amplitude");
    assert!(black(280, 110) && black(300, 90), "zigzag peaks reach the amplitude");
    assert!((350..490).any(|x| (82..116).any(|y| black(x, y))), "font outlines produce pixels");
    if let Ok(folder) = std::env::var("OPENARCHISTUDIO_PATTERN_PREVIEW") {
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(format!("{folder}/segments.png"), png).unwrap();
        d.prims = pattern.draw(
            &(0..=240)
                .map(|i| {
                    let a = i as f32 / 240.0 * std::f32::consts::PI;
                    (310.0 - 260.0 * a.cos(), 165.0 - 130.0 * a.sin())
                })
                .collect::<Vec<_>>(),
            10.0,
            3.0,
            Rgb(0, 0, 0),
        );
        std::fs::write(format!("{folder}/curved.png"), render::png(&d).unwrap()).unwrap();
    }
}
