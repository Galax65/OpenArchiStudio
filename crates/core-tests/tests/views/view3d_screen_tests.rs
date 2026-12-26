use openarchistudio_core::engine::Session;
use openarchistudio_core::graphics::Look;
use openarchistudio_core::view3d::Camera;
use openarchistudio_core::view3d::Scene;

/// Every pixel's corner, edge and face found through the hierarchy is the one found among all of the scene, from far and from
/// within, in parallel and in perspective, on the house and on a tower.
#[test]
fn what_is_near_a_pixel_through_the_hierarchy_is_what_the_whole_scene_has_there() {
    let mut house = Session::new();
    house
        .script(
            r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
                   door {"at": [2000, 0]}
                   window {"at": [8000, 3000]}
                   floor {}
                   wall {"points": [[4000,0],[4000,6000]]}"#,
        )
        .unwrap();
    let tower = openarchistudio_core::sample::tower::small_tower(1).unwrap();
    let look = Look::default();
    let mut asked = 0;
    // The house at every 7th pixel; the tower, whose twins look through all of it at each, at every 31st.
    for (model, step) in [(&house.model, 7), (&std::sync::Arc::new(tower), 31)] {
        let scene = Scene::new(model);
        let fit = scene.fit(30.0, 25.0, 320, 200);
        let cams = [
            fit,
            Camera { lens: Some(35.0), ..fit },
            Camera { lens: Some(24.0), scale: fit.scale * 6.0, ..fit },
            Camera { azimuth: 200.0, elevation: -10.0, ..fit },
        ];
        for cam in cams {
            assert!(scene.near().is_some(), "a scene in tests has a hierarchy");
            for y in (0..200).step_by(step) {
                for x in (0..320).step_by(step) {
                    let at = (f64::from(x) + 0.3, f64::from(y) + 0.6);
                    assert_eq!(
                        scene.corner_near(&cam, at, 12.0, &look),
                        scene.corner_near_every(&cam, at, 12.0, &look),
                        "corner at {at:?}"
                    );
                    assert_eq!(scene.edge_near(&cam, at, 8.0, &look), scene.edge_near_every(&cam, at, 8.0, &look), "edge at {at:?}");
                    assert_eq!(scene.hit(&cam, at, &look), scene.hit_every(&cam, at, &look), "face at {at:?}");
                    asked += 1;
                }
            }
        }
    }
    assert!(asked > 1000);
}
