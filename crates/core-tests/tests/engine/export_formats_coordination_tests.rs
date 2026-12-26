use openarchistudio_core::engine::Session;
use openarchistudio_core::export::Ctx;
use openarchistudio_core::export::Format as _;
use openarchistudio_core::export::Options;
use openarchistudio_core::export::Takes;
use openarchistudio_core::export::formats::coordination::*;
use openarchistudio_core::export::prepare;
use serde_json::json;

fn topic(s: &Session, view: Option<&str>, selected: Vec<openarchistudio_core::ids::Guid>) -> std::collections::BTreeMap<String, String> {
    let m = openarchistudio_core::link::seen(&s.model);
    let id = view.and_then(|v| m.view_named(v));
    let p = prepare(&s.model, &m, id, Takes::Model).unwrap();
    let out = Bcf.write(&[p], &Options { selected, ..Options::default() }, &Ctx::quiet()).unwrap();
    openarchistudio_core::xlsx::unzip(&out[0].bytes)
}

#[test]
fn a_3d_view_is_a_topic_with_its_viewpoint_and_snapshot() {
    let mut s = Session::new();
    s.script(r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}"#).unwrap();
    let wall = s.model.guid(100002);
    let parts = topic(&s, None, vec![wall]);
    let names: Vec<&String> = parts.keys().collect();
    assert_eq!(names.len(), 4, "{names:?}");
    assert!(parts["bcf.version"].contains("VersionId=\"2.1\""));
    let folder = names.iter().find(|n| n.ends_with("/markup.bcf")).unwrap().trim_end_matches("/markup.bcf").to_string();
    assert_eq!(folder.len(), 36, "a UUID: {folder}");
    let markup = &parts[&format!("{folder}/markup.bcf")];
    assert!(markup.contains(&format!("<Topic Guid=\"{folder}\"")) && markup.contains("{3D}"), "{markup}");
    let vp = &parts[&format!("{folder}/viewpoint.bcfv")];
    // The default 3D view is parallel: an orthogonal camera, looking down from the south-west.
    assert!(vp.contains("<OrthogonalCamera>") && vp.contains("<ViewToWorldScale>"), "{vp}");
    // The wall selected by its IFC GlobalId, as the IFC export writes it.
    let ifc = openarchistudio_core::ifc::export(&s.model);
    let gid = openarchistudio_core::ifc::compress(wall.as_u128());
    assert!(ifc.contains(&gid) && vp.contains(&format!("<Selection><Component IfcGuid=\"{gid}\"/></Selection>")), "{vp}");
    assert!(parts.contains_key(&format!("{folder}/snapshot.png")));
    // The same view again: the same topic.
    assert!(topic(&s, None, Vec::new()).contains_key(&format!("{folder}/markup.bcf")));
}

#[test]
fn a_camera_views_topic_is_seen_through_its_lens_with_what_it_hides_hidden() {
    let mut s = Session::new();
    s.script(r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}"#).unwrap();
    s.execute("camera", &json!({"eye": [-6000, -8000, 1700], "target": [4000, 3000, 1500], "name": "Corner"})).unwrap();
    s.execute("graphics", &json!({"view": "Corner", "hide_elements": [100002]})).unwrap();
    let parts = topic(&s, Some("Corner"), Vec::new());
    let vp = parts.iter().find(|(n, _)| n.ends_with("viewpoint.bcfv")).map(|(_, v)| v.clone()).unwrap();
    assert!(vp.contains("<PerspectiveCamera>") && vp.contains("<FieldOfView>"), "{vp}");
    // The wall it hides, an exception to what it shows; nothing selected.
    let gid = openarchistudio_core::ifc::compress(s.model.guid(100002).as_u128());
    assert!(vp.contains(&format!("<Exceptions><Component IfcGuid=\"{gid}\"/></Exceptions>")), "{vp}");
    assert!(!vp.contains("<Selection>"));
    // The eye where the camera stands, in metres.
    assert!(vp.contains("<CameraViewPoint><X>-6.000000</X><Y>-8.000000</Y><Z>1.700000</Z></CameraViewPoint>"), "{vp}");
}
