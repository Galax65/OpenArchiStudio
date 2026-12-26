use openarchistudio_core::engine::Session;
use openarchistudio_core::model::Element;
use openarchistudio_core::model::Model;
use openarchistudio_core::render::Prim;
use openarchistudio_core::render::Rgb;
use serde_json::json;

#[test]
fn drawing_inherits_its_view_until_overridden_and_restores_after_undo() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points":[[0,0],[8000,0]]}
        sheet {"name":"Paper","title_block":"none"}
        place {"sheet":"A101","view":"Level 1","at":[100,100],"hide_title":true}"#,
    )
    .unwrap();
    let view = s.model.view_named("Level 1").unwrap();
    let sheet = s.model.sheet_numbered("A101").unwrap();
    let vp = s.model.on_sheet(sheet)[0];
    let wall = s.model.elements.iter().find(|(_, e)| matches!(e, Element::Wall(_))).unwrap().0.to_owned();
    s.execute(
        "pen_sets",
        &json!({"view":view,"save_as":"Plan","number":222,"entry":{"rgb":[201,25,55],"mm":0.55,"description":"Outline"}}),
    )
    .unwrap();
    s.execute("pen_sets", &json!({"ids":[wall],"number":222})).unwrap();
    let has = |s: &Session, r, g, b, mm: f32| {
        openarchistudio_core::sheet::draw(&s.model, sheet)
            .unwrap()
            .prims
            .iter()
            .any(|p| matches!(p,Prim::Line{color,width,..} if *color==Rgb(r,g,b)&&(*width-mm*5.).abs()<0.001))
    };
    let plan = s.model.pen_set(view);
    assert_eq!(s.model.pen_set(vp), plan);
    assert!(has(&s, 201, 25, 55, 0.55));
    s.execute("pen_sets", &json!({"layout":true,"save_as":"Book"})).unwrap();
    assert!(has(&s, 201, 25, 55, 0.55));
    s.execute("pen_sets", &json!({"drawing":vp,"save_as":"Detail","number":222,"entry":{"rgb":[17,131,192],"mm":0.2}})).unwrap();
    assert!(has(&s, 17, 131, 192, 0.2));
    assert_eq!(s.model.pen_set(view), plan);
    let detail = s.model.pen_set(vp);
    let (m, _) = Model::read(&s.model.to_json().unwrap()).unwrap();
    assert_eq!(m.pen_sets, s.model.pen_sets);
    assert!(s.execute("pen_sets", &json!({"set":detail,"remove":true})).is_err());
    assert!(s.execute("pen_sets", &json!({"set":plan,"number":222,"entry":{"mm":-1}})).is_err());
    s.execute("undo", &json!({})).unwrap();
    assert!(has(&s, 201, 25, 55, 0.55));
    s.execute("redo", &json!({})).unwrap();
    assert!(has(&s, 17, 131, 192, 0.2));
}
