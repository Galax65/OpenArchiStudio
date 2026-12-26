use openarchistudio_core::project_file::*;

#[test]
fn a_model_written_on_every_core_is_the_json_serde_writes_of_it() {
    let mut s = openarchistudio_core::engine::Session::new();
    s.script(openarchistudio_core::sample::SAMPLE).unwrap();
    let m = &s.model;
    let mut bare = (**m).clone();
    bare.elements = openarchistudio_core::ids::Elements::new();
    assert_eq!(json(&bare, &m.elements).unwrap(), serde_json::to_string(&**m).unwrap());
    // A key named as the top's, inside a value or a string, isn't the top's.
    assert_eq!(top_level_key(r#"{"a":{"elements":1},"b":"\"elements\":2","elements":{}}"#, "elements"), Some(52));
}
