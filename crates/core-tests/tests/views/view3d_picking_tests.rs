use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::graphics::Look;
use openarchistudio_core::model::Element;
use openarchistudio_core::model::Model;
use openarchistudio_core::render::SectionWork;
use openarchistudio_core::render::View;
use openarchistudio_core::render::section_pick_all;
use openarchistudio_core::view3d::{Camera, Detail, Scene};
use serde_json::json;

#[test]
fn a_perspective_section_box_admits_only_the_owners_at_the_projected_world_point() {
    let mut s = Session::new();
    let mut wall = |x| s.execute("wall", &json!({"points":[[x,-1600],[x,1600]]})).unwrap()["ids"][0].as_u64().unwrap();
    let near = wall(900);
    let far = wall(300);
    let clipped = wall(1500);
    let scene = Scene::new(&s.model);
    let cam = Camera::at([2000., 0., 1450.], [0., 0., 1450.], 50., 400, 320);
    let look = Look::default().with_section_box(Some(([-100., -500., 1000.], [1150., 500., 2000.])));
    let (x, y, _) = cam.project([900., 110., 1480.]);
    let ids: Vec<_> = scene.pick_all(&cam, (x, y), &look, None, &[], 4., &Detail::default()).into_iter().map(|c| c.id).collect();
    assert_eq!(ids, [near, far], "wall {clipped} is outside the displayed box");
}

#[test]
fn scope_box_marks_are_not_picked_in_wireframe() {
    let mut scene = Scene::bare(Vec::new());
    scene.boxes = vec![(84, vec![[[-200., 0., 0.], [200., 0., 0.]]])];
    let cam = Camera { azimuth: -90., elevation: 0., scale: 0.5, target: [0.; 3], width: 400, height: 320, lens: None };
    let visible = Look::default();
    let image = scene.render_in(&cam, &[], &visible);
    let at = (0..cam.width).map(|x| (f64::from(x), 160.)).find(|&(x, y)| image.pick(x, y) == Some(84)).unwrap();
    let hits = |look: &Look| scene.pick_all(&cam, at, look, None, &[], 4., &Detail::default());
    assert!(hits(&visible).iter().any(|c| c.id == 84));
    let mut session = Session::new();
    session.execute("visual_style", &json!({"style": "wireframe"})).unwrap();
    assert!(hits(&Look::of_3d(&session.model)).is_empty());
}

#[test]
fn a_section_ray_orders_the_walls_in_range_and_skips_hidden_and_clipped_owners() {
    let mut s = Session::new();
    let wall = |s: &mut Session, y| s.execute("wall", &json!({"points":[[0,y],[5000,y]]})).unwrap()["ids"][0].as_u64().unwrap();
    // Create the distant wall first, to distinguish depth order from element order.
    let far = wall(&mut s, 1400);
    let near = wall(&mut s, 200);
    let beyond = wall(&mut s, 4200);
    let before = wall(&mut s, -1500);
    let section = s.execute("section", &json!({"start":[0,-400],"end":[5000,-400],"depth":3200})).unwrap()["id"].as_u64().unwrap();
    let view = View { width: 400, height: 320, cx: 2500., cy: 1400., scale: 0.1, angle: 0. };
    let (x, y) = view.px(P2(2500., 1400.));
    let query = |m: &Model, work: &SectionWork| {
        section_pick_all(m, work, section, view, (x.into(), y.into())).into_iter().map(|c| c.id).collect::<Vec<_>>()
    };
    let work = SectionWork::new_deferred(&s.model);
    assert_eq!(query(&s.model, &work), [near, far], "walls {before} and {beyond} lie outside the cut range");
    let m = s.model_mut();
    let guid = m.guid(near);
    let Some(Element::Section(sec)) = m.elements.get_mut(section) else { panic!("section") };
    sec.graphics.elements.entry(guid).or_default().hidden = true;
    assert_eq!(query(m, &SectionWork::new_deferred(m)), [far]);
}
