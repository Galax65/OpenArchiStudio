use openarchistudio_core::engine::Session;
use openarchistudio_core::graphics::Look;
use openarchistudio_core::render::*;
use openarchistudio_core::view3d;
use serde_json::json;

/// A section's scene turned to look along the model's x axis, through the card's camera, draws the section's picture; and
/// the card's box keeps of the turned model what the section's clip keeps of the model.
#[test]
fn a_section_s_scene_turned_to_look_along_x_draws_its_picture_and_its_box_keeps_what_its_clip_does() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
               door {"at": [2000, 0]}
               window {"at": [8000, 3000]}
               floor {}
               component {"object":"Desk","variant":"1400 x 700","at":[4000,3000],"offset":300}"#,
    )
    .unwrap();
    let section =
        s.execute("section", &json!({"start": [-1000, 2500], "end": [9000, 3500], "depth": 4000})).unwrap()["id"].as_u64().unwrap();
    let elevation = s.execute("elevation", &json!({"facing": "south"})).unwrap()["id"].as_u64().unwrap();
    let m = &s.model;
    let work = SectionWork::new(m);
    let mut checked = 0;
    for id in [section, elevation] {
        let fit = section_fit(m, id, 480, 320);
        for view in [fit, View { scale: fit.scale * 2.5, cx: fit.cx + 900.0, ..fit }] {
            let SceneKept { scene, cam, clip, look, .. } =
                section_scene_kept(m, &work, (id, view), Look::of(m, id), None, &|| false).unwrap();
            let picture = scene.picture_cancellable(&cam, Some(&clip), &[], &look, &|| false);
            let (turned_cam, (lo, hi)) = view3d::card_view(&cam, &clip, cam.target);
            let points: Vec<view3d::P3> = scene.tris_list().iter().flat_map(|t| t.p).collect();
            let turned = scene.turned(cam.target, -cam.azimuth);
            let again = turned.picture_cancellable(&turned_cam, Some(&clip), &[], &look, &|| false);
            let differ = picture.rgba.chunks(4).zip(again.rgba.chunks(4)).filter(|(a, b)| a != b).count();
            assert!(differ * 2000 <= picture.rgba.len() / 4, "{differ} pixels differ in {id}'s picture turned");
            // Every corner of the scene, the clip asked of its pixel and depth, the box of the corner turned.
            for (p, q) in points.iter().zip(turned.tris_list().iter().flat_map(|t| t.p)) {
                let (x, y, z) = cam.project(*p);
                let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
                let edge = near(z, clip.near)
                    || clip.far.is_some_and(|f| near(z, clip.near - f))
                    || [clip.x.0, clip.x.1].iter().any(|v| near(x, *v))
                    || [clip.y.0, clip.y.1].iter().any(|v| near(y, *v));
                if edge {
                    continue;
                }
                let kept = !(z > clip.near
                    || clip.far.is_some_and(|f| z < clip.near - f)
                    || x < clip.x.0
                    || x > clip.x.1
                    || y < clip.y.0
                    || y > clip.y.1);
                let boxed = (0..3).all(|k| q[k] >= lo[k] && q[k] <= hi[k]);
                assert_eq!(kept, boxed, "{p:?} at ({x}, {y}, {z}) turned to {q:?}: the box {lo:?}..{hi:?}");
                let (tx, ty, tz) = turned_cam.project(q);
                assert!((tx - x).abs() < 1e-6 && (ty - y).abs() < 1e-6 && (tz - z).abs() < 1e-6, "{p:?} is seen elsewhere turned");
                checked += 1;
            }
        }
    }
    assert!(checked > 1000);
}
