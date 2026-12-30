//! An edit's patch drawn over the mesh the card holds (`Mesh::patched`, `Over`): the picture of the mesh made whole, whose elements
//! the card's numbers name, and the mesh under it left where it is.

use super::*;
use openarchistudio_core::engine::Session;
use openarchistudio_core::graphics::Look;
use openarchistudio_core::view3d::{AZIMUTH, CapSource, ELEVATION, Patched, Scene};
use serde_json::{Value, json};

const GROUND: Rgb = Rgb(247, 247, 245);

#[test]
fn png_alpha_controls_shading_and_picking_through_a_mapped_face() {
    use openarchistudio_core::texture::Picture;

    let mut s = Session::new();
    let pixels = [0u8, 0, 0, 0, 128, 0, 0, 128, 255, 0, 0, 255];
    let png = openarchistudio_core::render::rgba_png(3, 1, &pixels).unwrap();
    let picture = Picture::import("Stripes", &png).unwrap();
    let image = picture.id();
    s.execute("material", &json!({"name":"Blue","color":[0,0,255]})).unwrap();
    s.model_mut().images.insert(image.clone(), picture);
    s.execute("material", &json!({"name":"Screen","texture":{"kind":"image","image":image,"size":[600,200],"use_alpha":true}})).unwrap();
    // Two separate objects. The upper one is a single UV-mapped surface.
    let mut place = |name: &str, form: Value| {
        s.execute("object", &json!({"name":name,"types":{"T":{}},"forms":[form]})).unwrap();
        s.execute("component", &json!({"object":name,"at":[0,0]})).unwrap()["id"].as_u64().unwrap()
    };
    let behind = place("Backing", json!({"profile":[[-400,-200],[400,-200],[400,200],[-400,200]],"from":0,"to":10,"material":"Blue"}));
    let screen = place(
        "Screen",
        json!({
            "material":"Screen","allow_surface":true,
            "polyhedron":{"points":[[-300,-100,100],[300,-100,100],[300,100,100],[-300,100,100]],"faces":[[[0,1,2]],[[0,2,3]]]},
            "texture_map":{"uv":[[0,0],[1,0],[1,1],[0,1]],"corner_indices":[0,1,2,0,2,3]}
        }),
    );
    let cam = Camera { width: 193, height: 193, azimuth: 0., elevation: 90., target: [0., 0., 100.], scale: 0.25, lens: None };
    // Sample the material itself. A foreground outline can cover a sample independently of the texel.
    s.execute("graphic_display_options", &json!({"view":"{3D}","edges":false})).unwrap();
    let mut gpu = headless();
    for transparency in [0, 50] {
        s.execute("material", &json!({"name":"Screen","transparency":transparency})).unwrap();
        let look = Look::of_3d(&s.model);
        let scene = Scene::new(&s.model);
        let mesh = Arc::new(Mesh::new(&scene, &look).unwrap());
        let cpu = scene.render_in(&cam, &[], &look);
        let card = gpu.as_mut().map(|gpu| shown(gpu, &mesh, &cam, &[], None));
        let mut colors = [(0, 0); 3];
        for (color, (u, id)) in colors.iter_mut().zip([(-200., behind), (0., screen), (200., screen)]) {
            let (x, y, _) = cam.project([u, 0., 100.]);
            assert_eq!(cpu.pick(x, y), Some(id));
            assert_eq!(mesh.pick(&cam, &[], x, y).map(|p| p.id), Some(id));
            let Rgb(r, g, b) = cpu.color(x, y);
            if let Some(card) = &card {
                let (rgba, _) = card[y as usize * cam.width as usize + x as usize];
                assert!([r, g, b].into_iter().zip(rgba).all(|(a, b)| a.abs_diff(b) <= 3), "cpu {r} {g} {b}, gpu {rgba:?}");
            }
            *color = (r, b);
        }
        let [(r0, b0), (r1, b1), (r2, b2)] = colors;
        assert_eq!(r0, 0);
        assert!(r0 < r1 && r1 < r2 && b0 > b1 && b1 > b2, "{colors:?}");
        assert_eq!(b2 == 0, transparency == 0);
    }
}

#[test]
fn solar_depth_is_reused_and_respects_the_cut_and_face_policy() {
    let Some(mut gpu) = headless() else { return };
    let cam = Camera { width: 129, height: 129, azimuth: 0., elevation: 90., target: [0.; 3], scale: 0.15, lens: None };
    let mut draw = |cast: &str, receive: bool| {
        let mut m = openarchistudio_core::model::Model::new("Solar");
        m.objects.insert(
            "Test".into(),
            serde_json::from_value(json!({
                "types":{"T":{}},
                "forms":[
                    {"profile":[[-300,-300],[300,-300],[300,300],[-300,300]],"from":-20,"to":0,
                        "shadow":{"cast":"off","receive":receive}},
                    {"profile":[[115,-85],[285,-85],[285,85],[115,85]],"from":180,"to":200,"shadow":{"cast":cast,"receive":true}}
                ]
            }))
            .unwrap(),
        );
        let level = m.guid(m.levels()[0].0);
        m.insert(openarchistudio_core::model::Element::Component(
            serde_json::from_value(json!({"object":"Test","variant":"T","level":level,"at":[0,0]})).unwrap(),
        ));
        let mut look = Look::default();
        look.sun.shadows = true;
        look.sun.azimuth = 0.;
        look.sun.altitude = 45.;
        let mesh = Arc::new(Mesh::new(&Scene::new(&m), &look).unwrap());
        let mut pixel = |cut| {
            assert!(gpu.draw_cut(&mesh, &cam, &[], GROUND, cut).unwrap());
            gpu.read_back().unwrap().rgba[(64 * 129 + 64) * 4]
        };
        let base = pixel(None);
        assert_eq!(base, pixel(None));
        let cut = pixel(Some(([-500.; 3], [500., 500., 80.])));
        (base, cut)
    };
    let (lit, _) = draw("off", true);
    let (shadow, cut) = draw("on", true);
    assert!(shadow < lit && cut == lit, "shadow {shadow}, lit {lit}, cut {cut}");
    assert_eq!(draw("on", false).0, lit);
}

/// What a pixel shows: its colour, and the element there.
type Pixel = ([u8; 4], Option<Id>);

/// What a picture shows at each pixel.
fn shown(gpu: &mut Gpu, mesh: &Arc<Mesh>, cam: &Camera, tints: &[(Id, Rgb)], caps: Option<&Arc<Caps>>) -> Vec<Pixel> {
    for _ in 0..200 {
        if gpu.draw_capped(mesh, cam, tints, GROUND, mesh.section_box, caps).unwrap() {
            break;
        }
    }
    let owners: Vec<Option<Id>> = mesh.every_owner().map(|(o, gone)| (!gone).then_some(o.id)).collect();
    let picture = gpu.read_back().unwrap();
    let id = |n: u32| (n > 0).then(|| owners[n as usize - 1].expect("an element gone is drawn"));
    picture.rgba.as_chunks::<4>().0.iter().zip(&picture.ids).map(|(c, [_, owner])| (*c, id(*owner))).collect()
}

fn of(s: &Session, category: &str) -> Vec<Id> {
    s.model.elements.iter().filter(|(_, e)| e.category() == category).map(|(id, _)| *id).collect()
}

/// A house of layered, textured and see-through things, and columns far from it, so an edit reaches few of the elements.
fn house() -> Session {
    let mut s = Session::new();
    s.script(openarchistudio_core::sample::SAMPLE).unwrap();
    for i in 0..300 {
        s.execute("column", &json!({"at": [40000 + i % 20 * 3000, 40000 + i / 20 * 3000]})).unwrap();
    }
    s
}

/// Runs `edits` one after another, each drawn as a patch over the mesh of the model before them all and as the mesh made whole.
fn drawn_as_whole(s: &mut Session, edits: &[(&str, Value)], gpu: &mut Gpu) {
    let base_look = Look::of_3d(&s.model);
    let base_model = Arc::clone(&s.model);
    let base = Arc::new(Scene::for_look(&s.model, &base_look));
    let base_mesh = Arc::new(Mesh::new(&base, &base_look).unwrap());
    let cams = |look: &Look| {
        let mut close = base.fit_in(AZIMUTH + 120.0, ELEVATION, 480, 360, look);
        close.scale *= 5.0;
        close.target = [6000.0, 4000.0, 1500.0];
        [close, Camera { lens: Some(35.0), azimuth: AZIMUTH, ..close }]
    };
    let before: Vec<_> = cams(&base_look).iter().map(|cam| shown(gpu, &base_mesh, cam, &[], None)).collect();
    let held = gpu.mesh.as_ref().unwrap().vertices.buffers.clone();
    for (n, (cmd, p)) in edits.iter().enumerate() {
        s.execute(cmd, p).unwrap_or_else(|e| panic!("{cmd} {p}: {e}"));
        let look = Look::of_3d(&s.model);
        let Patched::Some(patch) = base.patched(&base_model, &s.model, &|m| Look::of_3d(m), &|| false) else {
            panic!("{cmd} {p}: not a patch");
        };
        let patched = Arc::new(Mesh::patched(&base_mesh, &patch, &look, &|| false).unwrap().unwrap());
        let whole = Arc::new(Mesh::new(&Scene::for_look(&s.model, &look), &look).unwrap());
        if *cmd == "material" {
            // The desktop worker folds a large patch into a single scene
            // after editing pauses. It must not restore old texture slots.
            let settled = patch.update(&s.model, &s.model);
            let mesh = Mesh::new(&settled, &look).unwrap();
            assert_eq!(mesh.skins, whole.skins);
            assert!(mesh.texels == whole.texels, "different pixels after the patch was folded in");
        }
        let caps = look.section_box().map(|_| Arc::new(CapSource::new(&s.model).caps_in(&s.model, None, &look)));
        let picked = patch.spans.first().map(|s| s.id).or_else(|| s.model.elements.keys().next().copied()).unwrap();
        let tints = if n % 2 == 1 { vec![(picked, Rgb(58, 120, 224))] } else { Vec::new() };
        for cam in cams(&look) {
            let one = shown(gpu, &patched, &cam, &tints, caps.as_ref());
            let mut other = headless().unwrap();
            let two = shown(&mut other, &whole, &cam, &tints, caps.as_ref());
            let differ = |f: &dyn Fn(&Pixel, &Pixel) -> bool| one.iter().zip(&two).filter(|(a, b)| f(a, b)).count();
            let far = |a: &[u8; 4], b: &[u8; 4]| a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 2);
            let (colours, elements) = (differ(&|a, b| far(&a.0, &b.0)), differ(&|a, b| a.1 != b.1));
            // Two elements' faces in one place, whichever is drawn first, and a depth a hair's breadth otherwise at an edge.
            assert!(colours * 200 < one.len(), "{cmd} {p}: {colours} pixels of {} differ", one.len());
            assert!(elements * 200 < one.len(), "{cmd} {p}: {elements} pixels of {} show another element", one.len());
            assert!(one.iter().filter(|(_, id)| id.is_some()).count() > one.len() / 50, "{cmd} {p}: hardly anything is drawn");
        }
        let up = gpu.mesh.as_ref().unwrap();
        assert!(Arc::ptr_eq(&up.mesh, &base_mesh) && up.vertices.buffers == held, "{cmd} {p}: the mesh under it was sent again");
    }
    // The mesh under the patches alone again, as it was.
    for (cam, before) in cams(&base_look).iter().zip(before) {
        assert!(shown(gpu, &base_mesh, cam, &[], None) == before, "the mesh without its patch draws as before it");
    }
}

#[test]
fn an_edit_drawn_as_a_patch_is_the_picture_of_the_mesh_made_whole() {
    let Some(mut gpu) = headless() else { return };
    let mut s = house();
    let (walls, doors, tables) = (of(&s, "wall"), of(&s, "door"), of(&s, "component"));
    drawn_as_whole(
        &mut s,
        &[
            ("move", json!({"ids": [walls[1]], "by": [0, 700]})),
            ("move", json!({"ids": [tables[0]], "by": [900, 300]})),
            ("delete", json!({"ids": [doors[0]]})),
            ("wall", json!({"points": [[3000, 500], [3000, 5000]]})),
            ("modify", json!({"id": walls[0], "height": 4200})),
            ("graphics", json!({"view": "{3D}", "elements": {walls[2].to_string(): {"transparency": 50}}})),
            ("copy", json!({"ids": [tables[0]], "by": [1200, 800]})),
        ],
        &mut gpu,
    );
}

#[test]
fn an_edit_in_a_section_box_is_drawn_as_a_patch_with_its_caps() {
    let Some(mut gpu) = headless() else { return };
    let mut s = house();
    let (lo, hi) = Scene::new(&s.model).bounds().unwrap();
    s.execute("section_box", &json!({"min": [lo[0] - 100.0, 1500.0, lo[2] - 100.0], "max": [hi[0], hi[1], 1700.0]})).unwrap();
    let walls = of(&s, "wall");
    drawn_as_whole(
        &mut s,
        &[("move", json!({"ids": [walls[1]], "by": [0, 700]})), ("modify", json!({"id": walls[0], "height": 4200}))],
        &mut gpu,
    );
}

/// A texture laid on the object, one laid in the model and a material the mesh under the patch has none of: each looked up where
/// it is, whichever mesh has it.
#[test]
fn a_patch_s_textures_are_those_of_the_mesh_made_whole() {
    let Some(mut gpu) = headless() else { return };
    let mut s = house();
    s.execute("material", &json!({"name":"Pattern", "texture":{"kind":"brick","size":[800,500],"offset":[32,18],"angle":21}})).unwrap();
    s.execute("material", &json!({"name":"Unused", "texture":{"kind":"brick","size":[600,300],"offset":[0,0],"angle":0}})).unwrap();
    for (name, material, map) in [("Panel", "Pattern", true), ("Stand", "Pattern", false), ("Other", "Unused", false)] {
        let mut form = json!({"material": material, "profile": [[0,0],[1800,0],[1800,300],[0,300]], "to": 2400});
        if map {
            form["texture_map"] = json!({"projection": "box", "points": [[12,5,0],[12,6,0],[11,5,0],[12,5,1]]});
        }
        s.execute("object", &json!({"name": name, "types": {"A": {}}, "forms": [form]})).unwrap();
    }
    let mut put = |object: &str, at: [i32; 2]| {
        s.execute("component", &json!({"object": object, "at": at, "angle": 23})).unwrap()["id"].as_u64().unwrap()
    };
    let (panel, stand) = (put("Panel", [4000, 1000]), put("Stand", [7000, 1000]));
    drawn_as_whole(
        &mut s,
        &[
            ("material", json!({"name":"Pattern","texture":{"kind":"brick","size":[300,200],"offset":[2,3],"angle":30}})),
            ("material", json!({"name":"Pattern","color":[30,90,120],"transparency":25})),
            ("move", json!({"ids": [panel], "by": [500, 700]})),
            ("move", json!({"ids": [stand], "by": [0, 900]})),
            ("component", json!({"object": "Other", "at": [5500, 3000]})),
        ],
        &mut gpu,
    );
}
