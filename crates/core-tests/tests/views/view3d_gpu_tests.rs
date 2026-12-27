use openarchistudio_core::engine::Session;
use openarchistudio_core::graphics::Look;
use openarchistudio_core::ids::Id;
use openarchistudio_core::render::Rgb;
use openarchistudio_core::view3d::AZIMUTH;
use openarchistudio_core::view3d::Camera;
use openarchistudio_core::view3d::ELEVATION;
use openarchistudio_core::view3d::LevelMarks;
use openarchistudio_core::view3d::P3;
use openarchistudio_core::view3d::Scene;
use openarchistudio_core::view3d::add;
use openarchistudio_core::view3d::dot;
use openarchistudio_core::view3d::gpu::*;
use openarchistudio_core::view3d::sub;
use serde_json::json;
use std::sync::Arc;

fn sample() -> Session {
    let mut s = Session::new();
    s.script(openarchistudio_core::sample::SAMPLE).unwrap();
    s
}

/// That `a` and `b` are the same mesh, to the bit: what the card draws, what picks and what stands in.
fn same_mesh(a: &Mesh, b: &Mesh, what: &str) {
    assert_eq!((a.origin, a.radius, a.clear_from), (b.origin, b.radius, b.clear_from), "{what}: origin, radius, clear_from");
    assert!(a.vertices == b.vertices, "{what}: vertices");
    assert!(a.shape_vertices == b.shape_vertices, "{what}: shape vertices");
    assert!(a.shapes == b.shapes && a.instances == b.instances, "{what}: shapes and copies");
    assert!(a.instance_planes == b.instance_planes, "{what}: copies' planes");
    assert!(a.owners == b.owners, "{what}: owners");
    assert!(a.skins == b.skins && a.texels == b.texels, "{what}: textures");
    assert!(a.groups == b.groups && a.cube == b.cube && a.cube_planes == b.cube_planes, "{what}: groups");
    assert!(a.dots == b.dots && a.wires == b.wires, "{what}: dots and wires");
    assert!(a.group_spheres == b.group_spheres && a.copy_spheres == b.copy_spheres, "{what}: spheres");
    let picks = |m: &Mesh| m.tris.iter().map(|t| (t.p, t.hit(), t.clear, t.key)).collect::<Vec<_>>();
    assert!(picks(a) == picks(b), "{what}: what picks");
    let copies = |m: &Mesh| m.copies.iter().map(|c| (c.place.owner, c.place.at, c.shape, c.key)).collect::<Vec<_>>();
    assert!(copies(a) == copies(b), "{what}: copies picked");
    let locals = |m: &Mesh| m.locals.iter().map(|l| (l.tris.clone(), l.faces.clone(), l.keys.clone(), l.clear.clone())).collect::<Vec<_>>();
    assert!(locals(a) == locals(b), "{what}: shapes picked");
}

/// The mesh made on the render threads is the one made on one, in every style and through a view that hides and paints.
#[test]
fn a_mesh_made_on_many_threads_is_the_one_made_on_one() {
    let mut s = Session::new();
    s.execute("tower", &json!({"storeys": 2, "plate": "small"})).unwrap();
    let scene = Scene::new(&s.model);
    assert!(scene.tris.len() >= 65_536, "big enough for the threads: {}", scene.tris.len());
    let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
    let steps = [
        ("shaded", json!({})),
        ("walls see-through", json!({"view": "{3D}", "categories": {"walls": {"transparency": 50}}})),
        ("doors hidden", json!({"view": "{3D}", "hide": ["doors"]})),
        ("hidden line", json!({"style": "hidden_line"})),
        ("wireframe", json!({"style": "wireframe"})),
    ];
    for (what, p) in steps {
        match what {
            "shaded" => {}
            "hidden line" | "wireframe" => {
                s.execute("visual_style", &p).unwrap();
            }
            _ => {
                s.execute("graphics", &p).unwrap();
            }
        }
        let look = Look::of_3d(&s.model);
        let one = Mesh::build_on(&scene, &look, &|| false, true, None).unwrap().unwrap();
        let many = Mesh::build_on(&scene, &look, &|| false, true, Some(&pool)).unwrap().unwrap();
        same_mesh(&one, &many, what);
        assert!(Mesh::build_on(&scene, &look, &|| true, true, Some(&pool)).unwrap().is_none(), "{what}: abandoned");
    }
}

#[test]
fn mesh_picking_uses_the_caps_in_the_drawn_snapshot_at_their_depth() {
    let mut s = Session::new();
    for (name, profile, cut) in [
        ("Enclosing prism", json!([[-500, -500], [500, -500], [500, 500], [-500, 500]]), true),
        ("Inner prism", json!([[150, 0], [350, 0], [350, 50], [150, 50]]), false),
    ] {
        s.execute("object", &json!({"name":name,"types":{"A":{}},"options":{"cut_in_views":cut},"forms":[{"profile":profile,"to":1000}]}))
            .unwrap();
    }
    let mut place = |object| s.execute("component", &json!({"object":object,"variant":"A","at":[0,0]})).unwrap()["id"].as_u64().unwrap();
    let enclosing = place("Enclosing prism");
    let inner = place("Inner prism");
    let cut = Some(([-400., -300., 100.], [400., 300., 900.]));
    let look = Look::of_3d(&s.model).with_section_box(cut);
    let mesh = Mesh::new(&Scene::new(&s.model), &look).unwrap();
    let mut cam = Camera::at([0., -3000., 500.], [0., 0., 500.], 50., 400, 300);
    cam.lens = None;
    cam.scale = 0.3;
    let owner = |x: f64, caps: Option<&CapPicker>| {
        let (u, v, _) = cam.project([x, 0., 500.]);
        mesh.pick_capped(&cam, &[], cut, caps, (u, v)).map(|hit| hit.id)
    };
    assert_eq!(owner(0., None), None, "the uncapped mesh has no retained surface there");
    let caps = openarchistudio_core::view3d::caps::CapSource::new(&s.model).caps_in(&s.model, None, &look);
    for (cap_y, covering) in [(300., inner), (-300., enclosing)] {
        let mut face = caps.clone();
        face.tris.retain(|t| t.p.iter().all(|p| (p[1] - cap_y).abs() < 1e-6));
        let pick = CapPicker::new(Arc::new(face), &|| false).unwrap();
        assert_eq!(owner(0., Some(&pick)), Some(enclosing));
        assert_eq!(owner(250., Some(&pick)), Some(covering), "the nearer of the cap and mesh is picked");
        let (u, v, _) = cam.project([0., 0., 500.]);
        let surface = mesh.surface_capped(&cam, &[], cut, Some(&pick), (u, v)).unwrap();
        assert!((surface.at[1] - cap_y).abs() < 1e-6, "the cap lies on the drawn box face");
    }
}

#[test]
fn cancelled_mesh_and_picking_builds_publish_nothing_and_can_retry() {
    let s = sample();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let calls = std::sync::atomic::AtomicI32::new(0);
    let cancel = || calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1 > 2;
    assert!(Mesh::new_cancellable(&scene, &look, &cancel).unwrap().is_none());
    let mesh = Mesh::new(&scene, &look).unwrap();
    calls.store(0, std::sync::atomic::Ordering::Relaxed);
    assert!(!mesh.prepare_picking_cancellable(&cancel));
    assert!(mesh.bvh.get().is_none());
    assert!(mesh.prepare_picking_cancellable(&|| false));
    assert!(mesh.bvh.get().is_some());
}

/// Whether picking `s`'s 3D view through its mesh finds what the processor's picture shows, at every third pixel.
fn picks_as_the_picture(s: &Session) {
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    picks_through(s, scene.fit_in(AZIMUTH, ELEVATION, 640, 480, &look));
}

/// Whether picking `s`'s 3D view through its mesh, seen through `cam`, finds what the processor's picture shows.
fn picks_through(s: &Session, cam: Camera) {
    picks_tinted(s, cam, &[(s.model.levels().first().unwrap().0, Rgb(0, 120, 215))]);
}

/// [`picks_through`] with `tints`.
fn picks_tinted(s: &Session, cam: Camera, tints: &[(Id, Rgb)]) {
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let mesh = Mesh::new(&scene, &look).unwrap();
    let image = scene.render_in(&cam, tints, &look);
    let (mut agree, mut total) = (0, 0);
    for y in (0..480).step_by(3) {
        for x in (0..640).step_by(3) {
            let (x, y) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let cpu = image.pick(x, y).map(|id| Hit { id, face: image.face(x, y).unwrap_or("") });
            total += 1;
            // Where a level's mark is picked, the CPU has no face either.
            agree += usize::from(mesh.pick(&cam, tints, x, y) == cpu);
        }
    }
    assert_eq!(agree, total, "only {agree} of {total} pixels pick what the picture shows");
}

#[test]
fn picking_the_mesh_finds_what_the_cpu_picture_shows() {
    picks_as_the_picture(&sample());
}

#[test]
fn picking_the_mesh_in_perspective_finds_what_the_cpu_picture_shows_from_afar_and_from_within() {
    let s = sample();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let flat = scene.fit_in(AZIMUTH, ELEVATION, 640, 480, &look);
    let cam = scene.fit_from(Camera { lens: Some(openarchistudio_core::view3d::LENS), ..flat }, &look);
    picks_through(&s, cam);
    // The eye inside the house, 1.6 m up, through a wide lens: what is behind it is cut away alike.
    picks_through(&s, openarchistudio_core::view3d::inside(&s.model, cam));
}

#[test]
fn the_surface_under_a_pixel_is_the_same_through_the_mesh_as_the_picture_and_an_orbit_or_a_zoom_about_it_keeps_it_there() {
    let s = sample();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let mesh = Mesh::new(&scene, &look).unwrap();
    let flat = scene.fit_in(AZIMUTH, ELEVATION, 640, 480, &look);
    let near = |a: P3, b: P3, d: f64| (0..3).all(|i| (a[i] - b[i]).abs() <= d);
    for cam in [flat, scene.fit_from(Camera { lens: Some(openarchistudio_core::view3d::LENS), ..flat }, &look)] {
        let image = scene.render_in(&cam, &[], &look);
        let (mut found, mut levels) = (0, 0);
        for y in (0..480).step_by(5) {
            for x in (0..640).step_by(5) {
                let at = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                match (scene.surface_in(&image, &cam, at), mesh.surface(&cam, &[], at.0, at.1)) {
                    (Some(a), Some(b)) => {
                        assert_eq!(a.id, b.id, "at {at:?}");
                        assert!(near(a.at, b.at, 1e-3) && near(a.normal, b.normal, 1e-9), "{a:?} {b:?}");
                        found += 1;
                        levels += usize::from(s.model.level(a.id).is_some());
                        // The point is on the line of sight through the pixel, and its normal faces the camera.
                        let shown = |c: Camera| {
                            let (px, py, _) = c.project(a.at);
                            (px - at.0).abs() < 1e-6 && (py - at.1).abs() < 1e-6
                        };
                        assert!(shown(cam) && dot(a.normal, cam.toward(a.at)) > 0.0, "{a:?} at {at:?}");
                        assert!(shown(cam.orbit_about(30.0, -10.0, a.at)), "orbited about it, it stays at {at:?}");
                        assert!(shown(cam.zoom_about(1.7, a.at)) && shown(cam.zoom_about(0.4, a.at)), "zoomed toward it");
                    }
                    (None, None) => {}
                    other => panic!("at {at:?} the picture and the mesh differ: {other:?}"),
                }
            }
        }
        assert!(found > 500 && levels > 0, "{found} surfaces, {levels} on a level's plane");
    }
}

#[test]
fn a_stair_s_headroom_is_on_the_card_only_where_the_view_shows_it() {
    let mut s = Session::new();
    s.execute("stair", &json!({"start": [0, 0], "angle": 0, "width": 1000, "type": "Monolithic 150mm"})).unwrap();
    let count = |s: &Session| Mesh::new(&Scene::new(&s.model), &Look::of_3d(&s.model)).unwrap().triangles();
    let hidden = count(&s);
    s.execute("graphics", &json!({"view": "{3D}", "categories": {"stairheadroom": {"shown": true}}})).unwrap();
    assert!(count(&s) > hidden, "shown, its blocks are drawn too");
}

#[test]
fn picking_through_what_the_view_sees_through_finds_what_the_cpu_picture_shows() {
    let mut s = sample();
    s.execute("graphics", &json!({"view": "{3D}", "categories": {"walls": {"transparency": 50}}})).unwrap();
    let mesh = Mesh::new(&Scene::new(&s.model), &Look::of_3d(&s.model)).unwrap();
    assert!(mesh.clear_from > 0 && mesh.clear_from < mesh.vertices.len(), "opaque first, then the walls");
    let wall = mesh.owners.iter().find(|o| s.model.elements.get(o.id).is_some_and(|e| e.category() == "wall")).unwrap();
    assert_eq!(wall.transparency, 50);
    picks_as_the_picture(&s);
    // Everything seen through: nothing opaque to stand in front of.
    s.execute("graphics", &json!({"view": "{3D}", "categories": {"floors": {"transparency": 80}, "roofs": {"transparency": 30}}})).unwrap();
    picks_as_the_picture(&s);
}

/// Each copy of each shape, placed, against the flat mesh's own triangles of that element: the same count, owner, plane,
/// colour and texture, the corners within a hundredth of a millimetre and the normals within a 16-bit fraction.
fn copies_hold_the_flat_triangles(mesh: &Mesh, flat: &Mesh) {
    assert_eq!(mesh.triangles(), flat.triangles());
    assert_eq!(mesh.owners, flat.owners, "the owners numbered alike");
    assert!(flat.shapes.is_empty() && flat.instances.is_empty());
    for shape in &mesh.shapes {
        let local = &mesh.shape_vertices[shape.vertices.clone()];
        for inst in &mesh.instances[shape.instances.clone()] {
            // The flat mesh's opaque ones first, then those seen through: the shape's order.
            let own: Vec<&Vertex> = flat.vertices.iter().filter(|v| v.owner == inst.owner).collect();
            let clear = flat.vertices.iter().filter(|v| inst.clear_owner != 0 && v.owner == inst.clear_owner);
            let own: Vec<&Vertex> = own.into_iter().chain(clear).collect();
            assert_eq!(own.len(), local.len());
            let [a, b, c] = inst.axes;
            let turn = |v: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| v[0] * a[i] + v[1] * b[i] + v[2] * c[i]) };
            let w = |v: [f32; 3]| 1.0 / (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]);
            let normal = |n: [f32; 3]| {
                let v = turn([n[0] * w(a), n[1] * w(b), n[2] * w(c)]);
                let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                v.map(|x| x / l)
            };
            for (k, (l, f)) in local.iter().zip(own).enumerate() {
                let p = turn(l.position);
                let plane = mesh.instance_planes[inst.planes as usize + k / 3];
                assert!((0..3).all(|i| (p[i] + inst.at[i] - f.position[i]).abs() < 0.01), "{k}: {p:?} {:?}", f.position);
                assert!((0..3).all(|i| (normal(l.normal)[i] - f.normal[i]).abs() < 1e-4 && (normal(l.face)[i] - f.face[i]).abs() < 1e-4));
                assert_eq!((l.color, l.tex, plane), (f.color, f.tex, f.plane));
            }
        }
    }
}

#[test]
fn the_sample_s_chairs_are_one_shape_placed_again_and_again() {
    let s = sample();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let (mesh, flat) = (Mesh::new(&scene, &look).unwrap(), Mesh::flat(&scene, &look).unwrap());
    assert!(mesh.shapes.iter().any(|sh| sh.instances.len() >= 4), "{:?}", mesh.shapes);
    let components = s.model.elements.values().filter(|e| matches!(e, openarchistudio_core::model::Element::Component(_))).count();
    assert_eq!(mesh.instances.len(), components, "every component a copy");
    assert!(mesh.vertices.len() < flat.vertices.len());
    copies_hold_the_flat_triangles(&mesh, &flat);
}

/// The sample with three lamps: a frame, and a lens seen through.
fn with_lamps() -> Session {
    let mut s = sample();
    s.execute("material", &json!({"name": "Lens", "color": [250, 250, 230], "transparency": 60})).unwrap();
    s.execute(
        "object",
        &json!({"name": "Lamp", "types": {"A": {}}, "forms": [
                {"profile": [[0,0],[600,0],[600,600],[0,600]], "from": 2400, "to": 2500, "material": "Concrete"},
                {"profile": [[50,50],[550,50],[550,550],[50,550]], "from": 2300, "to": 2400, "material": "Lens"}]}),
    )
    .unwrap();
    for (x, angle) in [(2000, 0), (5000, 30), (8000, 90)] {
        s.execute("component", &json!({"object": "Lamp", "at": [x, 3000], "angle": angle})).unwrap();
    }
    s
}

#[test]
fn shared_shape_vertices_follow_the_result_of_instance_parameters_through_an_edit() {
    let mut s = Session::new();
    s.execute("material", &json!({"name": "Housing", "color": [80, 90, 100]})).unwrap();
    s.execute("material", &json!({"name": "Lens", "color": [250, 250, 230], "transparency": 60})).unwrap();
    s.execute(
        "object",
        &json!({"name": "Bollard", "parameters": [{"name": "Height", "instance": true, "value": 700}],
            "types": {"A": {}}, "forms": [
                {"profile": [[0,0],[400,0],[400,400],[0,400]], "to": "max(750, Height)", "material": "Housing"},
                {"profile": [[50,50],[350,50],[350,350],[50,350]], "from": "max(750, Height)",
                 "to": "max(750, Height) + 100", "material": "Lens"}]}),
    )
    .unwrap();
    s.execute("component", &json!({"object": "Bollard", "at": [0, 0], "values": {"Height": 650}})).unwrap();
    let second = s.execute("component", &json!({"object": "Bollard", "at": [1200, 0], "angle": 90, "values": {"Height": 720}})).unwrap();

    let build = |s: &Session| {
        let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
        assert_eq!(scene.shapes.len(), 2, "the two inputs have separate local shapes");
        let mesh = Mesh::new(&scene, &look).unwrap();
        assert_eq!(mesh.shapes.len(), 2);
        assert_eq!(mesh.instances.len(), 2);
        assert_ne!(mesh.instances[0].at, mesh.instances[1].at);
        assert_ne!(mesh.instances[0].axes, mesh.instances[1].axes);
        assert_ne!(mesh.instances[0].planes, mesh.instances[1].planes);
        for shape in &mesh.shapes {
            assert!(shape.vertices.start < shape.clear_from && shape.clear_from < shape.vertices.end);
        }
        copies_hold_the_flat_triangles(&mesh, &Mesh::flat(&scene, &look).unwrap());
        mesh
    };
    let before = build(&s);
    let per_shape = before.shapes[0].vertices.len();
    assert_eq!(before.shapes[0].vertices, before.shapes[1].vertices);
    assert_eq!(before.shapes[0].clear_from, before.shapes[1].clear_from);
    assert_eq!(before.shape_vertices.len() - before.cube.len(), per_shape);
    picks_as_the_picture(&s);

    s.execute("modify", &json!({"id": second["id"], "params": {"Height": 1050}})).unwrap();
    let after = build(&s);
    assert_ne!(after.shapes[0].vertices, after.shapes[1].vertices);
    assert_eq!(after.shape_vertices.len() - after.cube.len(), 2 * per_shape);
    assert_eq!(after.triangles(), before.triangles());
    s.execute("undo", &json!({})).unwrap();
    same_mesh(&build(&s), &before, "undo restores sharing without moving either copy");
}

#[test]
fn a_copy_seen_through_in_part_is_a_copy_with_two_owners() {
    let s = with_lamps();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let (mesh, flat) = (Mesh::new(&scene, &look).unwrap(), Mesh::flat(&scene, &look).unwrap());
    let lamps: Vec<&Instance> = mesh.instances.iter().filter(|i| i.clear_owner != 0).collect();
    assert_eq!(lamps.len(), 3);
    let shape = mesh.shapes.iter().find(|sh| sh.instances.len() == 3 && sh.clear_from < sh.vertices.end).unwrap();
    assert!(shape.clear_from > shape.vertices.start, "the frame first, then the lens");
    assert!(lamps.iter().all(|l| mesh.owners[l.clear_owner as usize - 1].transparency == 60));
    copies_hold_the_flat_triangles(&mesh, &flat);
    picks_as_the_picture(&s);
}

#[test]
fn a_painted_or_hidden_copy_is_drawn_of_its_own() {
    let mut s = sample();
    let chairs: Vec<Id> = s
        .model
        .elements
        .iter()
        .filter(|(_, e)| matches!(e, openarchistudio_core::model::Element::Component(c) if c.object == "Chair"))
        .map(|(id, _)| *id)
        .collect();
    s.execute("material", &json!({"name": "Test paint", "color": [90, 120, 150]})).unwrap();
    s.execute("paint", &json!({"id": chairs[1], "face": "all", "material": "Test paint"})).unwrap();
    s.execute("graphics", &json!({"view": "{3D}", "elements": {chairs[2].to_string(): {"transparency": 40}}})).unwrap();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let (mesh, flat) = (Mesh::new(&scene, &look).unwrap(), Mesh::flat(&scene, &look).unwrap());
    let copy_of = |id: Id| mesh.instances.iter().any(|i| mesh.owners[i.owner as usize - 1].id == id);
    assert!(copy_of(chairs[0]) && !copy_of(chairs[1]), "the painted chair is its own");
    assert!(!copy_of(chairs[2]), "and the one seen through, which its shape isn't");
    copies_hold_the_flat_triangles(&mesh, &flat);
    picks_as_the_picture(&s);
}

/// The sample with round runs of two materials: level, sloped, upright and at an angle in plan.
pub(crate) fn with_runs() -> Session {
    let mut s = sample();
    for (command, points, offset, end) in [
        ("pipe", [[1000, 1000], [7000, 1000]], 2600, 2600),
        ("pipe", [[1000, 2000], [6000, 5000]], 2700, 2200),
        ("pipe", [[3000, 3000], [3000, 3000]], 0, 2800),
        ("conduit", [[1000, 4000], [8000, 4000]], 2900, 2900),
        ("conduit", [[2000, 6000], [2000, 1000]], 2800, 2500),
    ] {
        s.execute(command, &json!({"points": points, "offset": offset, "end_offset": end})).unwrap();
    }
    s
}

#[test]
fn round_runs_are_one_tube_placed_stretched_and_turned() {
    let s = with_runs();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let (mesh, flat) = (Mesh::new(&scene, &look).unwrap(), Mesh::flat(&scene, &look).unwrap());
    let copy_of = |id: Id| mesh.instances.iter().any(|i| mesh.owners[i.owner as usize - 1].id == id);
    let runs: Vec<Id> = s.model.elements.iter().filter(|(_, e)| matches!(e.category(), "pipe" | "conduit")).map(|(id, _)| *id).collect();
    assert_eq!(runs.len(), 5);
    assert!(runs.iter().all(|id| copy_of(*id)), "every round run a copy");
    let tube = 3 * 4 * openarchistudio_core::runs::SIDES;
    assert!(mesh.shapes.iter().any(|sh| sh.vertices.len() == tube && sh.instances.len() == 5), "one tube: {:?}", mesh.shapes);
    copies_hold_the_flat_triangles(&mesh, &flat);
    picks_as_the_picture(&s);
}

/// The sample with two curtain walls of one pattern, one square to the axes and one at an angle.
pub(crate) fn with_curtain_walls() -> Session {
    let mut s = sample();
    let curtain = json!({"columns": {"segments": [1500]}, "rows": {"segments": [1000]}});
    s.execute("type", &json!({"category": "wall", "name": "Facade", "curtain": curtain})).unwrap();
    s.execute("wall", &json!({"points": [[0, -9000], [15000, -9000]], "type": "Facade"})).unwrap();
    s.execute("wall", &json!({"points": [[0, -12000], [12000, -21000]], "type": "Facade"})).unwrap();
    s
}

#[test]
fn a_curtain_wall_s_like_parts_are_shapes_placed_again_and_again() {
    let s = with_curtain_walls();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let (mesh, flat) = (Mesh::new(&scene, &look).unwrap(), Mesh::flat(&scene, &look).unwrap());
    let walls: Vec<(Id, usize)> = s
        .model
        .elements
        .iter()
        .filter_map(|(id, e)| match e {
            openarchistudio_core::model::Element::Wall(w) if openarchistudio_core::curtain::pattern(&s.model, w).is_some() => {
                Some((*id, openarchistudio_core::curtain::layout(&s.model, w).pieces().len()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(walls.len(), 2);
    for (id, parts) in &walls {
        assert!(*parts > 50, "{parts} pieces");
        let copies = mesh.instances.iter().filter(|i| mesh.owners[i.owner as usize - 1].id == *id).count();
        assert_eq!(copies, *parts, "every piece of wall {id} a copy");
    }
    // The two walls' whole panels and mullions are one set of shapes, whichever way each wall runs.
    let parts: usize = walls.iter().map(|(_, n)| n).sum();
    let shapes: usize = mesh.shapes.iter().filter(|sh| sh.instances.len() > 1).map(|sh| sh.instances.len()).sum();
    assert!(shapes >= parts, "{shapes} copies of {parts} parts in shapes shared");
    assert!(mesh.shapes.len() < parts / 4, "{} shapes for {parts} parts", mesh.shapes.len());
    assert_eq!(mesh.triangles(), flat.triangles());
    assert_eq!(mesh.owners, flat.owners, "the owners numbered alike");
    assert!(mesh.vertices.len() < flat.vertices.len());
    picks_as_the_picture(&s);
}

#[test]
fn a_curtain_wall_s_mitred_bars_are_its_own_triangles_and_the_rest_copies() {
    let mut s = sample();
    let edge = json!({"type": "50 x 150", "join": "mitre"});
    let curtain = json!({
        "columns": {"segments": [1500]},
        "rows": {"segments": [1000]},
        "borders": {"left": edge, "right": edge, "bottom": edge, "top": edge},
    });
    s.execute("type", &json!({"category": "wall", "name": "Mitred", "curtain": curtain})).unwrap();
    s.execute("wall", &json!({"points": [[0, -9000], [15000, -9000]], "type": "Mitred"})).unwrap();
    let (id, w) = s
        .model
        .elements
        .iter()
        .find_map(|(id, e)| match e {
            openarchistudio_core::model::Element::Wall(w) if openarchistudio_core::curtain::pattern(&s.model, w).is_some() => {
                Some((*id, w))
            }
            _ => None,
        })
        .unwrap();
    let l = openarchistudio_core::curtain::layout(&s.model, w);
    let mitred = l.parts.iter().filter(|p| l.shapes[p.shape as usize].face.is_some()).count();
    assert!(mitred > 0, "the wall's corners are mitred");
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let (mesh, flat) = (Mesh::new(&scene, &look).unwrap(), Mesh::flat(&scene, &look).unwrap());
    let copies = mesh.instances.iter().filter(|i| mesh.owners[i.owner as usize - 1].id == id).count();
    assert_eq!(copies, l.pieces().len() - mitred);
    assert_eq!(mesh.triangles(), flat.triangles());
    picks_as_the_picture(&s);
}

#[test]
fn a_big_curtain_wall_holds_its_shapes_once_on_the_card() {
    let mut s = Session::new();
    let curtain = json!({"columns": {"segments": [1500]}, "rows": {"segments": [1000]}});
    s.execute("type", &json!({"category": "wall", "name": "Facade", "curtain": curtain})).unwrap();
    s.execute("wall", &json!({"points": [[0, 0], [100000, 0]], "height": 100000, "type": "Facade"})).unwrap();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let (mesh, flat) = (Mesh::new(&scene, &look).unwrap(), Mesh::flat(&scene, &look).unwrap());
    println!(
        "{} triangles: flat {} vertices, shared {} + {} of shapes, {} copies of {} shapes",
        mesh.triangles(),
        flat.vertices.len(),
        mesh.vertices.len(),
        mesh.shape_vertices.len(),
        mesh.instances.len(),
        mesh.shapes.len(),
    );
    assert_eq!(mesh.triangles(), flat.triangles());
    assert!((mesh.vertices.len() + mesh.shape_vertices.len()) * 100 < flat.vertices.len());
}

#[test]
fn a_curtain_wall_s_glass_is_seen_through_as_a_copy() {
    let mut s = with_curtain_walls();
    s.execute("material", &json!({"name": "Clear", "color": [180, 220, 240], "transparency": 70})).unwrap();
    s.execute("type", &json!({"category": "curtainpanel", "name": "Glazed", "material": "Clear"})).unwrap();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let (mesh, flat) = (Mesh::new(&scene, &look).unwrap(), Mesh::flat(&scene, &look).unwrap());
    let glass: Vec<&Instance> = mesh.instances.iter().filter(|i| i.clear_owner != 0).collect();
    assert!(glass.len() > 50, "{} panels seen through", glass.len());
    assert!(glass.iter().all(|g| mesh.owners[g.clear_owner as usize - 1].transparency == 70));
    assert_eq!(mesh.triangles(), flat.triangles());
    picks_as_the_picture(&s);
}

/// How many of the project's curtain panels and mullions there are.
fn curtain_counts(s: &Session) -> (usize, usize) {
    let mut counts = (0, 0);
    for w in s.model.elements.values().filter_map(|e| if let openarchistudio_core::model::Element::Wall(w) = e { Some(w) } else { None }) {
        if openarchistudio_core::curtain::pattern(&s.model, w).is_some() {
            let l = openarchistudio_core::curtain::layout(&s.model, w);
            for piece in l.pieces() {
                match l.shapes[l.parts[piece.first].shape as usize].kind {
                    openarchistudio_core::curtain::PartKind::Panel => counts.0 += 1,
                    openarchistudio_core::curtain::PartKind::Mullion => counts.1 += 1,
                }
            }
        }
    }
    counts
}

#[test]
fn a_view_hides_a_curtain_wall_s_panels_and_mullions_apart() {
    let mut s = with_curtain_walls();
    let (panels, mullions) = curtain_counts(&s);
    assert!(panels > 50 && mullions > 50);
    let drawn = |s: &Session| {
        let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
        let (mesh, flat) = (Mesh::new(&scene, &look).unwrap(), Mesh::flat(&scene, &look).unwrap());
        assert_eq!(mesh.triangles(), flat.triangles());
        assert_eq!(mesh.triangles(), scene.shown(&look));
        picks_as_the_picture(s);
        mesh.triangles()
    };
    let hide = |s: &mut Session, panels: bool, mullions: bool| {
        let categories = json!({"curtainpanel": {"hidden": panels}, "mullion": {"hidden": mullions}});
        s.execute("graphics", &json!({"view": "{3D}", "categories": categories})).unwrap();
    };
    let all = drawn(&s);
    hide(&mut s, false, true);
    assert_eq!(drawn(&s), all - mullions * 12, "the mullions gone");
    hide(&mut s, true, false);
    assert_eq!(drawn(&s), all - panels * 12, "the panels gone");
    hide(&mut s, true, true);
    assert_eq!(drawn(&s), all - (panels + mullions) * 12, "both");
    // Under Walls: hiding them hides the parts, whatever the parts' rows say.
    hide(&mut s, false, false);
    s.execute("graphics", &json!({"view": "{3D}", "categories": {"wall": {"hidden": true}}})).unwrap();
    let plain = drawn(&s);
    assert!(plain < all - (panels + mullions) * 12, "{plain} of {all}");
}

#[test]
fn a_view_paints_a_curtain_wall_s_mullions_apart_from_its_panels_on_the_card_and_in_a_file() {
    let mut s = with_curtain_walls();
    let (panels, mullions) = curtain_counts(&s);
    let red = json!({"projection": {"fill": [200, 0, 0], "color": [0, 0, 200]}});
    let categories = json!({"mullion": red, "curtainpanel": {"transparency": 90}});
    s.execute("graphics", &json!({"view": "{3D}", "categories": categories})).unwrap();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let facets: Vec<_> = scene.facets(&look).collect();
    assert_eq!(facets.iter().filter(|f| f.color == Rgb(200, 0, 0)).count(), mullions * 12);
    assert!(facets.iter().filter(|f| f.clearness == 90).count() >= panels * 12);
    let (mesh, flat) = (Mesh::new(&scene, &look).unwrap(), Mesh::flat(&scene, &look).unwrap());
    assert_eq!(mesh.triangles(), flat.triangles());
    // A copy all seen through also holds an owner for what is opaque of it, of which it has none.
    assert!(flat.owners.iter().all(|o| mesh.owners.contains(o)), "every owner there");
    assert!(mesh.owners.iter().any(|o| o.edge == Rgb(0, 0, 200)), "the mullions' edges in their own colour");
    assert!(mesh.instances.iter().filter(|i| i.clear_owner != 0).count() >= panels, "the panels seen through, still copies");
    assert!(mesh.instances.len() >= panels + mullions, "painting them apart leaves them shapes");
    picks_as_the_picture(&s);
}

#[test]
fn each_part_of_a_curtain_wall_has_its_own_faces_so_the_joints_show() {
    // No mullions: the panels stand edge to edge in one plane.
    let mut s = Session::new();
    let curtain = json!({"columns": {"segments": [1500]}, "rows": {"segments": [3000]}, "mullion": null});
    s.execute("type", &json!({"category": "wall", "name": "Bare", "curtain": curtain})).unwrap();
    s.execute("wall", &json!({"points": [[0, 0], [6000, 0]], "height": 3000, "type": "Bare"})).unwrap();
    let scene = Scene::new(&s.model);
    assert_eq!(scene.tris.len(), 4 * 12, "four panels");
    // In each box each face's two triangles are one plane, and no two boxes share one.
    for (k, a) in scene.planes.chunks(12).enumerate() {
        for pair in a.chunks(2) {
            assert_eq!(pair[0], pair[1], "a face's two triangles");
        }
        for b in scene.planes.chunks(12).skip(k + 1) {
            assert!(a.iter().all(|p| !b.contains(p)), "{a:?} {b:?}");
        }
    }
    // So a mitre and a butt of one material look different from the front.
    let front = |join: &str| {
        let mut s = Session::new();
        let edge = json!({"type": "50 x 150", "join": join});
        let curtain = json!({
            "columns": {"segments": [1500]},
            "rows": {"segments": [1000]},
            "borders": {"left": edge, "right": edge, "bottom": edge, "top": edge},
        });
        s.execute("type", &json!({"category": "wall", "name": "Edged", "curtain": curtain})).unwrap();
        s.execute("wall", &json!({"points": [[0, 0], [3000, 0]], "height": 2000, "type": "Edged"})).unwrap();
        let scene = Scene::new(&s.model);
        let cam = scene.fit_in(-90.0, 0.0, 800, 600, &Look::default());
        scene.render_in(&cam, &[], &Look::of_3d(&s.model)).rgba
    };
    assert_ne!(front("mitre"), front("butt"));
}

/// Where a card puts `d` (from the mesh's origin) in clip space, in f64: as `to_clip` in the shader.
fn clip_of(mesh: &Mesh, cam: &Camera, d: P3) -> [f64; 4] {
    let view = mesh.view(cam);
    let f = |v: [f32; 3]| v.map(f64::from);
    let d = sub(d, f(view.target));
    let (x, y, z) = (dot(d, f(view.right)), dot(d, f(view.up)), dot(d, f(view.back)));
    let across = view.perspective.map_or(f64::from(view.scale), |p| f64::from(p.focal));
    let (sx, sy) = (2.0 * across / f64::from(cam.width), 2.0 * across / f64::from(cam.height));
    match view.perspective {
        Some(p) => {
            let ahead = f64::from(p.eye) - z;
            [x * sx, y * sy, f64::from(p.a) * ahead + f64::from(p.b), ahead]
        }
        None => [x * sx, y * sy, 0.5 + z * 0.5 / f64::from(view.depth), 1.0],
    }
}

/// Whether every one of `points` lies past the same side of the clip volume, so none of what they bound reaches a pixel.
fn all_outside(clips: &[[f64; 4]]) -> bool {
    let sides: [fn(&[f64; 4]) -> bool; 6] =
        [|c| c[0] > c[3], |c| c[0] < -c[3], |c| c[1] > c[3], |c| c[1] < -c[3], |c| c[2] < 0.0, |c| c[2] > c[3]];
    sides.iter().any(|side| clips.iter().all(side))
}

#[test]
fn groups_hold_what_is_drawn_in_order_and_a_view_leaves_out_only_what_it_cannot_see() {
    let s = with_runs();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let mesh = Mesh::new(&scene, &look).unwrap();
    let within = |g: &Group, p: P3| (0..3).all(|i| g.lo[i] - 1e-6 <= p[i] && p[i] <= g.hi[i] + 1e-6);
    // The triangles drawn of their own: whole triangles, in the order drawn, never across where those seen through start.
    let mut at = 0;
    for g in &mesh.groups {
        assert_eq!(g.range.start, at);
        assert!(g.range.end > at && g.range.len() % 3 == 0, "{:?}", g.range);
        assert!(!(g.range.start < mesh.clear_from && mesh.clear_from < g.range.end), "{:?} across {}", g.range, mesh.clear_from);
        assert!(mesh.vertices[g.range.clone()].iter().all(|v| within(g, v.position.map(f64::from))));
        at = g.range.end;
    }
    assert_eq!(at, mesh.vertices.len());
    assert!(mesh.groups.len() > 1, "{} groups", mesh.groups.len());
    // What a view leaves out lies wholly past one side of what it sees; seen whole, nothing is left out.
    let fitted = scene.fit_in(AZIMUTH, ELEVATION, 800, 600, &look);
    let near = Camera { scale: fitted.scale * 8.0, target: add(fitted.target, [-3000.0, -2000.0, 0.0]), ..fitted };
    let inside = openarchistudio_core::view3d::inside(&s.model, Camera { lens: Some(35.0), ..fitted });
    let expanded = |ranges: &[std::ops::Range<usize>]| ranges.iter().flat_map(Clone::clone).collect::<std::collections::BTreeSet<_>>();
    for (name, cam) in
        [("fitted", fitted), ("near", near), ("inside", inside), ("fitted in perspective", Camera { lens: Some(35.0), ..fitted })]
    {
        let seen = mesh.visible(&cam);
        let (own, copies) = (expanded(&seen.vertices), expanded(&seen.instances));
        for w in seen.vertices.windows(2).chain(seen.instances.windows(2)) {
            assert!(w[0].end < w[1].start, "{name}: {w:?} in order and apart");
        }
        for t in mesh.vertices.chunks(3).enumerate().filter(|(k, _)| !own.contains(&(k * 3))) {
            let clips: Vec<_> = t.1.iter().map(|v| clip_of(&mesh, &cam, v.position.map(f64::from))).collect();
            assert!(all_outside(&clips), "{name}: triangle {} left out but seen: {clips:?}", t.0);
            assert!((0..3).all(|c| !own.contains(&(t.0 * 3 + c))), "{name}: a triangle split");
        }
        for (k, c) in mesh.instances.iter().enumerate().filter(|(k, _)| !copies.contains(k)) {
            let shape = mesh.shapes.iter().find(|sh| sh.instances.contains(&k)).unwrap();
            let clips: Vec<_> = mesh.shape_vertices[shape.vertices.clone()]
                .iter()
                .map(|v| {
                    let p: P3 = std::array::from_fn(|i| {
                        f64::from(c.at[i]) + (0..3).map(|a| f64::from(v.position[a]) * f64::from(c.axes[a][i])).sum::<f64>()
                    });
                    clip_of(&mesh, &cam, p)
                })
                .collect();
            assert!(all_outside(&clips), "{name}: copy {k} left out but seen");
        }
        let left_out = mesh.vertices.len() - own.len() + mesh.instances.len() - copies.len();
        match name {
            "fitted" | "fitted in perspective" => assert_eq!(left_out, 0, "{name}: all of it is in view"),
            _ => assert!(left_out > 0, "{name}: something is out of view"),
        }
    }
}

#[test]
fn nearest_first_draws_the_nearest_within_a_budget_and_a_box_for_each_of_the_rest() {
    let s = with_runs();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let mesh = Mesh::new(&scene, &look).unwrap();
    let fitted = scene.fit_in(AZIMUTH, ELEVATION, 800, 600, &look);
    let expanded = |ranges: &[std::ops::Range<usize>]| ranges.iter().flat_map(Clone::clone).collect::<std::collections::BTreeSet<_>>();
    let tris_of = |k: usize| mesh.shapes.iter().find(|sh| sh.instances.contains(&k)).map_or(0, |sh| sh.vertices.len() / 3);
    // The cube a box is drawn from: twelve triangles, opaque, with planes of its own.
    assert_eq!(mesh.cube.len(), 36);
    for cam in [fitted, Camera { lens: Some(35.0), ..fitted }] {
        let seen = mesh.visible(&cam);
        let all = mesh.cost(&seen);
        assert_eq!(
            all,
            seen.vertices.iter().map(|r| r.len() / 3).sum::<usize>()
                + seen.instances.iter().flat_map(Clone::clone).map(tris_of).sum::<usize>()
        );
        // Within the budget, all of it as it is.
        let whole = mesh.nearest_first(&cam, &seen, all);
        assert_eq!((whole.seen.clone(), whole.stand_ins.len()), (seen.clone(), 0));
        // Past it, the nearest within it and a box for each group or copy left over, nearer ones never boxed before farther ones drawn.
        let near = mesh.nearest_first(&cam, &seen, all / 3);
        assert!(mesh.cost(&near.seen) <= all / 3 && mesh.cost(&near.seen) > 0, "{} of {all}", mesh.cost(&near.seen));
        let (drawn_own, drawn_copies) = (expanded(&near.seen.vertices), expanded(&near.seen.instances));
        let (seen_own, seen_copies) = (expanded(&seen.vertices), expanded(&seen.instances));
        assert!(drawn_own.is_subset(&seen_own) && drawn_copies.is_subset(&seen_copies));
        let left_groups: Vec<&Group> =
            mesh.groups.iter().filter(|g| seen_own.contains(&g.range.start) && !drawn_own.contains(&g.range.start)).collect();
        let left_copies: Vec<usize> = seen_copies.difference(&drawn_copies).copied().collect();
        assert_eq!(near.stand_ins.len(), left_groups.len() + left_copies.len());
        let far = |k: usize, copy: bool| mesh.nearness(&cam, if copy { mesh.copy_spheres[k] } else { mesh.group_spheres[k] });
        let group_of = |start: usize| mesh.groups.iter().position(|g| g.range.start == start).unwrap();
        let drawn_far = drawn_own.iter().filter(|v| mesh.groups.iter().any(|g| g.range.start == **v)).map(|v| far(group_of(*v), false));
        let drawn_far = drawn_far.chain(drawn_copies.iter().map(|k| far(*k, true))).fold(f64::MIN, f64::max);
        let boxed_near = left_groups.iter().map(|g| far(group_of(g.range.start), false));
        let boxed_near = boxed_near.chain(left_copies.iter().map(|k| far(*k, true))).fold(f64::MAX, f64::min);
        assert!(drawn_far <= boxed_near, "drawn as far as {drawn_far}, boxed from {boxed_near}");
        assert!(!near.stand_ins.is_empty());
        let placed = |c: &Instance, p: [f32; 3]| -> P3 {
            std::array::from_fn(|i| f64::from(c.at[i]) + (0..3).map(|a| f64::from(p[a]) * f64::from(c.axes[a][i])).sum::<f64>())
        };
        let inside = |b: &Instance, p: P3| {
            // The box's own coordinates of `p`: within 0 to 1 along each of its axes.
            let d = sub(p, b.at.map(f64::from));
            (0..3).all(|a| {
                let axis = b.axes[a].map(f64::from);
                let t = dot(d, axis) / dot(axis, axis);
                (-1e-3..=1.0 + 1e-3).contains(&t)
            })
        };
        for (b, g) in near.stand_ins.iter().zip(&left_groups) {
            assert_eq!(b.planes, mesh.cube_planes);
            assert!(mesh.vertices[g.range.clone()].iter().all(|v| inside(b, v.position.map(f64::from))), "a group outside its box");
        }
        for (b, &k) in near.stand_ins[left_groups.len()..].iter().zip(&left_copies) {
            let (c, shape) = (&mesh.instances[k], mesh.shapes.iter().find(|sh| sh.instances.contains(&k)).unwrap());
            assert_eq!(b.owner, c.owner);
            assert!(
                mesh.shape_vertices[shape.vertices.clone()].iter().all(|v| inside(b, placed(c, v.position))),
                "copy {k} outside its box"
            );
        }
    }
}

/// The sample house with a section box through it: from its least corner to `(x, y, z)` of the way across what it holds.
fn cut_through(s: &mut Session, [x, y, z]: [f64; 3]) -> (P3, P3) {
    s.execute("section_box", &json!({"on": true})).unwrap();
    let (lo, hi) = Look::of_3d(&s.model).section_box().unwrap();
    let to = [lo[0] + (hi[0] - lo[0]) * x, lo[1] + (hi[1] - lo[1]) * y, lo[2] + (hi[2] - lo[2]) * z];
    s.execute("section_box", &json!({"min": lo, "max": to})).unwrap();
    Look::of_3d(&s.model).section_box().unwrap()
}

#[test]
fn picking_the_mesh_through_a_section_box_finds_what_the_cpu_picture_shows() {
    let mut s = sample();
    cut_through(&mut s, [0.6, 0.7, 0.45]);
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let flat = scene.fit_in(AZIMUTH, ELEVATION, 640, 480, &look);
    picks_through(&s, flat);
    let cam = scene.fit_from(Camera { lens: Some(openarchistudio_core::view3d::LENS), ..flat }, &look);
    picks_through(&s, cam);
    picks_through(&s, openarchistudio_core::view3d::inside(&s.model, cam));
}

#[test]
fn a_section_box_leaves_out_of_a_frame_only_what_lies_wholly_outside_it() {
    let mut s = sample();
    let whole = {
        let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
        let mesh = Mesh::new(&scene, &look).unwrap();
        mesh.cost(&mesh.visible(&scene.fit_in(AZIMUTH, ELEVATION, 640, 480, &look)))
    };
    let (lo, hi) = cut_through(&mut s, [0.3, 0.3, 0.3]);
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let mesh = Mesh::new(&scene, &look).unwrap();
    let seen = mesh.visible(&scene.fit_in(AZIMUTH, ELEVATION, 640, 480, &look));
    assert!(mesh.cost(&seen) < whole, "{} triangles drawn, of {whole}", mesh.cost(&seen));
    // Any triangle with a corner in the box is drawn.
    for (n, t) in mesh.vertices.as_chunks::<3>().0.iter().enumerate() {
        let inside = t.iter().any(|v| (0..3).all(|i| (lo[i]..=hi[i]).contains(&(f64::from(v.position[i]) + mesh.origin[i]))));
        assert!(!inside || seen.vertices.iter().any(|r| r.contains(&(n * 3))), "triangle {n} is in the box and left out");
    }
}

#[test]
fn a_mesh_picks_through_any_box_it_is_asked_as_a_mesh_made_for_that_box_does() {
    let mut s = sample();
    let (whole, whole_look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let kept = Mesh::new(&whole, &whole_look).unwrap();
    let cam = whole.fit_in(AZIMUTH, ELEVATION, 640, 480, &whole_look);
    let cut = cut_through(&mut s, [0.6, 0.7, 0.45]);
    let own = Mesh::new(&Scene::new(&s.model), &Look::of_3d(&s.model)).unwrap();
    let mut differ_from_uncut = 0;
    for y in (0..480).step_by(4) {
        for x in (0..640).step_by(4) {
            let (x, y) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let asked = kept.pick_cut(&cam, &[], Some(cut), x, y);
            assert_eq!(asked, own.pick(&cam, &[], x, y), "at {x}, {y}");
            differ_from_uncut += usize::from(asked != kept.pick(&cam, &[], x, y));
        }
    }
    assert!(differ_from_uncut > 100, "the box changes what is picked: {differ_from_uncut}");
}

#[test]
fn a_section_box_leaves_out_a_level_past_it_and_a_box_being_dragged_asks_of_the_same_mesh() {
    let mut s = sample();
    let (lo, hi) = cut_through(&mut s, [0.6, 0.7, 0.45]);
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let mesh = Mesh::new(&scene, &look).unwrap();
    let cam = scene.fit_in(AZIMUTH, ELEVATION, 640, 480, &look);
    let within = |(lo, hi): (P3, P3)| -> Vec<Id> {
        scene.levels.iter().filter(|(.., c)| (lo[2]..=hi[2]).contains(&c[0][2])).map(|(id, ..)| *id).collect()
    };
    let ids = |marks: Vec<LevelMarks>| marks.iter().map(|m| m.id).collect::<Vec<Id>>();
    let kept = ids(mesh.marks(&cam, &[]));
    assert!(!kept.is_empty() && kept.len() < scene.levels.len(), "{} of {} levels", kept.len(), scene.levels.len());
    assert_eq!(kept, within((lo, hi)));
    let off = (
        lo,
        [
            hi[0],
            hi[1],
            kept.iter().filter_map(|k| scene.levels.iter().find(|(id, ..)| id == k)).map(|(.., c)| c[0][2]).fold(f64::MAX, f64::min) - 1.0,
        ],
    );
    assert!(ids(mesh.marks_cut(&cam, &[], Some(off))).len() < kept.len(), "a box dragged below a level leaves it out");
}

#[test]
fn picking_the_mesh_in_hidden_line_finds_what_the_cpu_picture_shows_glass_and_all() {
    let mut s = sample();
    s.execute("visual_style", &json!({"style": "hidden_line"})).unwrap();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let flat = scene.fit_in(AZIMUTH, ELEVATION, 640, 480, &look);
    picks_through(&s, flat);
    picks_through(&s, scene.fit_from(Camera { lens: Some(openarchistudio_core::view3d::LENS), ..flat }, &look));
    // A section's hidden line is opaque, glass too: nothing is drawn seen through.
    let mesh = Mesh::new(&scene, &look).unwrap();
    assert!(mesh.lines);
    assert_eq!(mesh.clear_from, mesh.vertices.len());
    assert!(mesh.owners.iter().all(|o| o.transparency == 0));
    assert!(mesh.shapes.iter().all(|s| s.clear_from == s.vertices.end));
    assert!(mesh.vertices.iter().all(|v| v.tex == 0), "no texture on a paper face");
    cut_through(&mut s, [0.6, 0.7, 0.45]);
    picks_through(&s, flat);
}

#[test]
fn picking_the_mesh_in_wireframe_finds_what_the_cpu_picture_shows_within_two_pixels_of_a_line() {
    let mut s = sample();
    s.execute("visual_style", &json!({"style": "wireframe"})).unwrap();
    let wall = *s.model.elements.iter().find(|(_, e)| e.category() == "wall").unwrap().0;
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let flat = scene.fit_in(AZIMUTH, ELEVATION, 640, 480, &look);
    let cam = scene.fit_from(Camera { lens: Some(openarchistudio_core::view3d::LENS), ..flat }, &look);
    picks_tinted(&s, flat, &[]);
    // What is tinted is drawn over the rest, so it is what a pixel near both picks.
    picks_tinted(&s, flat, &[(wall, Rgb(255, 160, 0))]);
    picks_tinted(&s, cam, &[]);
    picks_tinted(&s, openarchistudio_core::view3d::inside(&s.model, cam), &[]);
    // Nothing but lines is on the card, and no level's mark.
    let mesh = Mesh::new(&scene, &look).unwrap();
    assert!(mesh.wireframe && mesh.lines);
    assert!(mesh.triangles() == 0 && !mesh.wires.is_empty());
    assert!(mesh.marks(&flat, &[]).is_empty());
    cut_through(&mut s, [0.6, 0.7, 0.45]);
    picks_tinted(&s, flat, &[]);
    // What the view hides has no lines to pick.
    s.execute("graphics", &json!({"view": "{3D}", "categories": {"walls": {"hidden": true}}})).unwrap();
    picks_tinted(&s, flat, &[]);
}

/// A scan of a red face 4 m across standing in the sample house, as a surveyor's points come in: `test` names its file.
fn scanned(s: &mut Session, test: &str) -> Id {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!("{test}.xyz"));
    let text: String =
        (0..=200).flat_map(|i| (0..=150).map(move |k| format!("{} 0 {} 220 30 30\n", f64::from(i) * 0.02, f64::from(k) * 0.02))).collect();
    std::fs::write(&path, text).unwrap();
    let out = s.execute("point_cloud", &json!({"path": path, "at": [4000, 3000]})).unwrap();
    s.model.elements.iter().rev().find(|(_, e)| e.category() == "pointcloud").map(|(id, _)| *id).unwrap_or_else(|| panic!("{out}"))
}

#[test]
fn picking_the_mesh_with_a_scan_finds_what_the_cpu_picture_shows() {
    let mut s = sample();
    let scan = scanned(&mut s, "picking");
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let flat = scene.fit_in(AZIMUTH, ELEVATION, 640, 480, &look);
    let cam = scene.fit_from(Camera { lens: Some(openarchistudio_core::view3d::LENS), ..flat }, &look);
    picks_through(&s, flat);
    picks_tinted(&s, flat, &[(scan, Rgb(0, 120, 215))]);
    picks_through(&s, cam);
    picks_through(&s, openarchistudio_core::view3d::inside(&s.model, cam));
    // The points are on the card, and the box round the view holds them.
    let mesh = Mesh::new(&scene, &look).unwrap();
    assert_eq!(mesh.dots.len(), 201 * 151);
    let (lo, hi) = scene.scans[0].corners.iter().fold(([f64::MAX; 3], [f64::MIN; 3]), |(lo, hi), p| {
        (std::array::from_fn(|i| lo[i].min(p[i])), std::array::from_fn(|i| hi[i].max(p[i])))
    });
    let far = (0..3).map(|i| (lo[i] - mesh.origin[i]).abs().max((hi[i] - mesh.origin[i]).abs())).fold(0.0, f64::max);
    assert!(far <= mesh.radius + 1.0, "{far} from the middle, of {}", mesh.radius);
    // Hidden line: paper faces, the points in their colours.
    s.execute("visual_style", &json!({"style": "hidden_line"})).unwrap();
    picks_through(&s, flat);
    s.execute("visual_style", &json!({"style": "shaded"})).unwrap();
    // Seen through, in front of the points and behind them.
    s.execute("graphics", &json!({"view": "{3D}", "categories": {"walls": {"transparency": 50}}})).unwrap();
    picks_through(&s, flat);
    // Cut to a box, a point being kept or not whole.
    cut_through(&mut s, [0.6, 0.7, 0.45]);
    picks_through(&s, flat);
}

#[test]
fn the_mesh_reaches_a_scan_far_past_the_model_so_a_card_s_depth_holds_it() {
    let mut s = Session::new();
    s.execute("wall", &json!({"points": [[0, 0], [3000, 0]]})).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("far.xyz");
    // Far above: a level's plane reaches a scan across, not up.
    std::fs::write(&path, "0 0 300\n1 0 300\n0 1 300\n0 0 301\n").unwrap();
    s.execute("point_cloud", &json!({"path": path, "origin": "file"})).unwrap();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let mesh = Mesh::new(&scene, &look).unwrap();
    assert_eq!(mesh.dots.len(), 4);
    for d in &mesh.dots {
        let off = sub(d.at, mesh.origin);
        assert!(dot(off, off).sqrt() <= mesh.radius + 1.0, "{off:?} from the middle, of {}", mesh.radius);
    }
}

#[test]
fn a_scan_alone_picks_its_points_and_what_the_view_hides_has_none() {
    let mut s = Session::new();
    let scan = scanned(&mut s, "alone");
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let cam = scene.fit_in(AZIMUTH, ELEVATION, 640, 480, &look);
    picks_tinted(&s, cam, &[]);
    let mesh = Mesh::new(&scene, &look).unwrap();
    let image = scene.render_in(&cam, &[], &look);
    let on = (0..480)
        .flat_map(|y| (0..640).map(move |x| (f64::from(x) + 0.5, f64::from(y) + 0.5)))
        .find(|&(x, y)| image.pick(x, y) == Some(scan))
        .unwrap();
    assert_eq!(mesh.pick(&cam, &[], on.0, on.1).map(|h| h.id), Some(scan));
    s.execute("graphics", &json!({"view": "{3D}", "categories": {"pointcloud": {"hidden": true}}})).unwrap();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    assert!(Mesh::new(&scene, &look).unwrap().dots.is_empty());
}

#[test]
fn a_wireframe_abandoned_while_its_edges_are_found_makes_no_mesh() {
    let mut s = sample();
    s.execute("visual_style", &json!({"style": "wireframe"})).unwrap();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let asked = std::sync::atomic::AtomicI32::new(0);
    let later = || asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1 > 1;
    assert!(Mesh::new_cancellable(&scene, &look, &later).unwrap().is_none());
    // What was abandoned isn't kept as the answer.
    assert!(!Mesh::new(&scene, &look).unwrap().wires.is_empty());
}

#[test]
fn what_a_card_does_not_hold_stands_in_however_near_it_is() {
    let s = sample();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let mesh = Mesh::new(&scene, &look).unwrap();
    let cam = scene.fit_in(AZIMUTH, ELEVATION, 640, 480, &look);
    let seen = mesh.visible(&cam);
    let all = mesh.cost(&seen);
    assert!(mesh.groups.len() >= 2, "{} groups", mesh.groups.len());
    // The first group alone is held: with room for everything, it is all that is drawn of the triangles of their own.
    let first = mesh.groups[0].range.clone();
    let held = |r: &std::ops::Range<usize>| r.start >= first.start && r.end <= first.end;
    let near = mesh.nearest_first_held(&cam, &seen, all, &held);
    let drawn: usize = near.seen.vertices.iter().map(|r| r.len()).sum();
    assert_eq!(drawn, first.len());
    let own_left = mesh.groups.len() - 1;
    assert!(near.stand_ins.len() >= own_left, "{} boxes", near.stand_ins.len());
    // With all held it is as ever.
    let every = mesh.nearest_first_held(&cam, &seen, all, &|_| true);
    assert_eq!(every.seen, seen);
    assert!(every.stand_ins.is_empty());
}

#[test]
fn a_mesh_holds_a_tower_however_many_triangles_it_has() {
    let m = openarchistudio_core::sample::tower::drawn(
        openarchistudio_core::sample::tower::Plate::REFERENCE,
        2,
        openarchistudio_core::sample::tower::Drawings::default(),
    )
    .unwrap();
    let scene = Scene::new(&m);
    let mesh = Mesh::new(&scene, &Look::of_3d(&m)).unwrap();
    assert!(mesh.triangles() > 1_600_000, "{} triangles, more than it was once given", mesh.triangles());
}

#[test]
fn a_mesh_draws_every_style_and_what_is_seen_through() {
    let mut s = sample();
    for style in ["wireframe", "hidden_line", "shaded"] {
        s.execute("visual_style", &json!({"style": style})).unwrap();
        assert!(Mesh::new(&Scene::new(&s.model), &Look::of_3d(&s.model)).is_ok(), "{style}");
    }
    s.execute("graphics", &json!({"view": "{3D}", "categories": {"walls": {"transparency": 50}}})).unwrap();
    assert!(Mesh::new(&Scene::new(&s.model), &Look::of_3d(&s.model)).is_ok(), "the card draws what is seen through");
}

#[test]
fn vertices_are_near_the_origin_whatever_the_model_is_far_from_it() {
    let s = sample();
    let (scene, look) = (Scene::new(&s.model), Look::of_3d(&s.model));
    let mesh = Mesh::new(&scene, &look).unwrap();
    assert_eq!(mesh.vertices.len() % 3, 0);
    let reach = mesh.radius as f32 * 1.001 + 1.0;
    assert!(mesh.vertices.iter().all(|v| v.position.iter().all(|c| c.abs() <= reach)));
    assert!(mesh.vertices.iter().all(|v| v.owner >= 1 && v.owner as usize <= mesh.owners.len() && v.plane >= 1));
    // Only the glass of the windows is seen through, and it is drawn last.
    let clear: Vec<_> = mesh.owners.iter().filter(|o| o.transparency > 0).collect();
    assert!(!clear.is_empty() && clear.iter().all(|o| s.model.elements.get(o.id).is_some_and(|e| e.category() == "window")));
    assert!(mesh.clear_from < mesh.vertices.len());
}

#[test]
fn a_glass_layer_is_an_owner_of_its_own_with_the_materials_transparency() {
    let mut s = Session::new();
    s.script(
            r#"type {"category": "wall", "name": "Curtain", "layers": [{"material": "Glass", "thickness": 50}, {"material": "Concrete block", "thickness": 100}]}
               wall {"points": [[0,0],[8000,0]], "type": "Curtain"}"#,
        )
        .unwrap();
    let mesh = Mesh::new(&Scene::new(&s.model), &Look::of_3d(&s.model)).unwrap();
    let mut alphas: Vec<u8> = mesh.owners.iter().map(|o| o.transparency).collect();
    alphas.sort_unstable();
    assert_eq!(alphas, vec![0, openarchistudio_core::model::GLASS_TRANSPARENCY], "one wall, drawn in two parts");
    assert!(mesh.clear_from > 0 && mesh.clear_from < mesh.vertices.len(), "the opaque layer first, then the glass");
}
