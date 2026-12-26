use openarchistudio_core::engine::Session;
use openarchistudio_core::model::Element;
use openarchistudio_core::model::Model;
use openarchistudio_core::render::Prim;
use serde_json::json;

#[test]
fn document_is_vector_and_keeps_dimensions_and_placements_on_redefinition() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points":[[0,0],[3000,0]]}
        wall {"points":[[0,1500],[3000,1500]]}
        sheet {"name":"Paper","title_block":"none"}"#,
    )
    .unwrap();
    let walls: Vec<_> = s.model.elements.iter().filter_map(|(&k, e)| matches!(e, Element::Wall(_)).then_some(k)).collect();
    s.execute("camera", &json!({"view":"{3D}","sun":{"azimuth":90.,"altitude":32.}})).unwrap();
    let args = json!({"name":"Assembly","target":[1500,0,1000],"width":6000,"height":4500,"ids":[walls[0]],"scale":50});
    let reply = s.execute("document_3d", &args).unwrap();
    let id = reply["id"].as_u64().unwrap();
    let camera = s.execute("camera", &json!({"eye":[2000,-5000,3500],"target":[0,0,0]})).unwrap();
    s.execute("camera", &json!({"view":"{3D}","sun":{"azimuth":210.,"altitude":60.}})).unwrap();
    for view in [id, camera["view"].as_u64().unwrap()] {
        let sun = openarchistudio_core::graphics::graphics_of(&s.model, view).unwrap().sun;
        assert_eq!([sun.azimuth, sun.altitude], [90., 32.]);
    }
    let dim = s.execute("dimension_3d", &json!({"view":id,"refs":[{"at":[0,0,0]},{"at":[3000,0,0]}],"at":[0,-500,0]})).unwrap()["id"]
        .as_u64()
        .unwrap();
    s.execute("place", &json!({"sheet":"A101","view":"Assembly","at":[160,110],"hide_title":true})).unwrap();
    let page = s.model.sheet_numbered("A101").unwrap();
    let vp = s.model.on_sheet(page)[0];
    let first = openarchistudio_core::sheet::draw_view(&s.model, id, 50.).unwrap();
    assert!(first.owners.contains(&Some(walls[0])) && !first.owners.contains(&Some(walls[1])));
    assert!(first.owners.contains(&Some(dim)));
    let paper = openarchistudio_core::sheet::draw(&s.model, page).unwrap();
    assert!(paper.prims.iter().any(|p| matches!(p, Prim::Line { .. })));
    assert!(paper.prims.iter().any(|p| matches!(p, Prim::Fill { .. })));
    assert!(!paper.prims.iter().any(|p| matches!(p, Prim::Image { .. })));
    let copy = s.execute("duplicate_view", &json!({"view":id,"mode":"detailing","name":"Assembly 2"})).unwrap();
    assert_eq!(copy["annotations"], 1);
    let second = copy["id"].as_u64().unwrap();
    s.execute("graphics", &json!({"view":id,"sun":{"shadows":true,"azimuth":305.0,"altitude":50.0}})).unwrap();
    s.execute("graphics", &json!({"view":id,"sun":{"contours":true}})).unwrap();
    let again = s.execute("document_3d", &json!({"replace":id,"ids":[walls[1]],"azimuth":30,"elevation":40})).unwrap();
    assert_eq!(reply["source"], again["source"]);
    let (m, _) = Model::read(&s.model.to_json().unwrap()).unwrap();
    assert_eq!(m.on_sheet(page), vec![vp]);
    assert_eq!(m.view_named("Assembly"), Some(id));
    let next = openarchistudio_core::sheet::draw_view(&m, id, 50.).unwrap();
    assert!(next.owners.contains(&Some(walls[1])) && !next.owners.contains(&Some(walls[0])));
    assert!(next.owners.contains(&Some(dim)));
    let sun = openarchistudio_core::graphics::graphics_of(&m, id).unwrap().sun;
    assert!(sun.shadows && sun.contours && sun.azimuth == 305.);
    let other = openarchistudio_core::graphics::graphics_of(&m, second).unwrap().sun;
    assert!(!other.shadows && other.azimuth == 90. && other.altitude == 32.);
    let changed = s.execute("document_3d", &json!({"view":id,"replace":id,"sun":{"azimuth":210.}})).unwrap();
    assert_eq!(changed["sun"]["azimuth"], 210.);
    let own = openarchistudio_core::graphics::graphics_of(&s.model, id).unwrap().sun;
    assert!(own.shadows && own.contours && own.altitude == 50.);
    assert_eq!(openarchistudio_core::graphics::graphics_of(&s.model, second).unwrap().sun, other);
    assert!(s.execute("camera", &json!({"view":id,"sun":{"altitude":91.}})).is_err());
    assert_eq!(openarchistudio_core::graphics::graphics_of(&s.model, id).unwrap().sun, own);
    let copy = openarchistudio_core::sheet::draw_view(&m, second, 50.).unwrap();
    assert!(copy.owners.contains(&Some(walls[0])) && !copy.owners.contains(&Some(walls[1])) && !copy.owners.contains(&Some(dim)));
}
