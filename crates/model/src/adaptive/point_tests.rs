#[test]
fn the_camera_finds_where_a_pixel_lands_on_any_plane() {
    let cam = crate::view3d::Camera {
        azimuth: crate::view3d::AZIMUTH,
        elevation: crate::view3d::ELEVATION,
        lens: None,
        target: [0., 0., 0.],
        scale: 0.1,
        width: 800,
        height: 600,
    };
    for (origin, normal) in [([0., 0., 0.], [0., 0., 1.]), ([0., 0., 0.], [0., 1., 0.]), ([250., 0., 0.], [1., 0., 0.])] {
        let p = cam.on((400., 300.), origin, normal).expect("the plane is in view");
        let off: f64 = (0..3).map(|i| (p[i] - origin[i]) * normal[i]).sum();
        assert!(off.abs() < 1e-6, "{p:?} is on the plane through {origin:?} square to {normal:?}");
        let (x, y, _) = cam.project(p);
        assert!((x - 400.).abs() < 1e-6 && (y - 300.).abs() < 1e-6, "and under the pixel");
    }
}
