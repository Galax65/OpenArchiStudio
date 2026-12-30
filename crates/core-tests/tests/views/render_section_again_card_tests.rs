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

#[test]
fn section_options_show_holes_for_both_reduced_modes_even_without_plan_contours() {
    use openarchistudio_core::graphics::graphics_mut;
    use openarchistudio_core::ids::Guid;
    use openarchistudio_core::model_options::{Aperture, Combination, Construction, Showing};

    let mut s = Session::new();
    let wall = s.execute("wall", &json!({"points":[[0,0],[7200,0]]})).unwrap()["ids"][0].as_u64().unwrap();
    let door = s.execute("door", &json!({"wall":wall, "offset":1800})).unwrap()["id"].as_u64().unwrap();
    let window = s.execute("window", &json!({"wall":wall, "offset":5100, "sill":900})).unwrap()["id"].as_u64().unwrap();
    let near = json!({"start":[0,-2000],"end":[7200,-2000]});
    let cut = s.execute("section", &near).unwrap()["id"].as_u64().unwrap();
    let facade = s.execute("elevation", &near).unwrap()["id"].as_u64().unwrap();
    let frame = View { width: 720, height: 440, cx: 3600., cy: 1500., scale: 0.08, angle: 0. };
    let m = s.model_mut();
    let alike = |showing, outline| Aperture { showing, outline, markers: false };
    let setup =
        |doors, windows| Combination { construction: Construction { doors, windows, ..Default::default() }, ..Combination::default() };
    let reduced = Guid::new();
    let flipped = Guid::new();
    let half = Guid::new();
    m.model_options.sets.insert(reduced, setup(alike(Showing::Opening, false), alike(Showing::Hidden, true)));
    m.model_options.sets.insert(flipped, setup(alike(Showing::Hidden, false), alike(Showing::Opening, true)));
    m.model_options.sets.insert(half, setup(alike(Showing::Full, false), alike(Showing::Hidden, true)));
    for id in [cut, facade] {
        let set = |m: &mut openarchistudio_core::model::Model, combo| {
            graphics_mut(m.elements.get_mut(id).unwrap()).unwrap().model_options_id = combo;
        };
        let full = section_picture(m, id, frame, &[]).unwrap();
        assert!(full.shows().contains(&door) && full.shows().contains(&window));
        set(m, Some(reduced));
        let work = SectionWork::new_deferred(m);
        let holes = section_picture_with(m, &work, id, frame, &[]).unwrap();
        let owners = holes.shows();
        assert!(owners.contains(&wall) && !owners.contains(&door) && !owners.contains(&window));
        let (cam, _) = section_camera(m, id, frame).unwrap();
        for (x, host) in [(1800., door), (5100., window)] {
            let (px, py, _) = cam.project([x, 0., 1400.]);
            assert_eq!(holes.pick(px, py), None);
            assert!(section_pick_all(m, &work, id, frame, (px, py)).iter().all(|p| p.id != host));
        }
        let (x, y, _) = cam.project([3600., 0., 1400.]);
        assert_eq!(holes.pick(x, y), Some(wall));
        set(m, Some(flipped));
        assert!(section_picture(m, id, frame, &[]).unwrap().rgba == holes.rgba);
        set(m, Some(half));
        let partial = section_picture(m, id, frame, &[]).unwrap().shows();
        assert!(partial.contains(&door) && !partial.contains(&window));
    }
}

#[test]
fn section_options_bind_the_library_on_paper_and_drop_stale_work() {
    use openarchistudio_core::graphics::graphics_mut;
    use openarchistudio_core::ids::Guid;
    use openarchistudio_core::model::{Element, Model};
    use openarchistudio_core::model_options::{Combination, Field, Library};
    let mut s = Session::new();
    let cut = s.execute("section", &json!({"start":[0,-1000],"end":[4000,-1000]})).unwrap()["id"].as_u64().unwrap();
    let sheet = s.execute("sheet", &json!({"title_block":"none"})).unwrap()["id"].as_u64().unwrap();
    s.execute("place", &json!({"sheet":sheet,"view":cut,"crop":[[0,0],[4000,3000]],"at":[100,90],"scale":50,"hide_title":true})).unwrap();
    let m = s.model_mut();
    let level = m.guid(m.levels()[0].0);
    let part = serde_json::from_value(json!({
        "types":{"Base":{}},
        "parameters":[{"name":"Panel","kind":"number","formula":"1"}],
        "view_bindings":{"Panel":{"library":"screen","field":"Visible","plan":false,"kind":"yesno"}},
        "forms":[{"profile":[[0,0],[800,0],[800,200],[0,200]],"from":0,"to":1000,"visible":"Panel"}]
    }))
    .unwrap();
    m.objects.insert("Sample".into(), part);
    let piece = m.insert(Element::Component(
        serde_json::from_value(json!({
            "object":"Sample","variant":"Base","level":level,"at":[1500,100]
        }))
        .unwrap(),
    ));
    let (saved, working) = (Guid::new(), Guid::new());
    for (id, on) in [(saved, true), (working, false)] {
        let field = Field { name: "Visible".into(), kind: "yesno".into(), values: vec![json!(on)], ..Field::default() };
        let library = Library { guid: "screen".into(), fields: vec![field], ..Library::default() };
        m.model_options.sets.insert(id, Combination { libraries: vec![library], ..Combination::default() });
    }
    m.model_options.model = Some(working);
    graphics_mut(m.elements.get_mut(cut).unwrap()).unwrap().model_options_id = Some(saved);
    let frame = View { width: 400, height: 300, cx: 2000., cy: 1500., scale: 0.1, angle: 0. };
    let work = SectionWork::new_deferred(m);
    let (pic, last) = section_picture_kept_cancellable(m, &work, (cut, frame), &[], None, &|| false).unwrap();
    assert!(pic.shows().contains(&piece));
    let printed = |m: &Model| {
        openarchistudio_core::sheet::draw(m, sheet)
            .unwrap()
            .prims
            .into_iter()
            .find_map(|p| match p {
                Prim::Image { rgba, ink: false, .. } => Some(rgba),
                _ => None,
            })
            .unwrap()
    };
    let original = printed(m);
    let mut other = m.clone();
    other.model_options.sets.get_mut(&saved).unwrap().libraries[0].fields[0].values[0] = json!(false);
    let (hidden, _) = section_picture_kept_cancellable(&other, &work, (cut, frame), &[], Some(last), &|| false).unwrap();
    assert!(!hidden.shows().contains(&piece));
    assert!(original != printed(&other));
    assert_eq!(m.model_options.model, Some(working));
    assert!(section_picture_with(m, &work, cut, frame, &[]).unwrap().shows().contains(&piece));
}
