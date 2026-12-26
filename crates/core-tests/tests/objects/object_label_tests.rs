//! A label's parts (`Label::parts`), as Revit's Edit Label lists them: each a parameter of the object with words before and
//! after its value, a sample the Object Editor shows when it has none, and a break that starts the next part on a line of its
//! own. Drawn from its parts, its `value` kept as the `{Parameter}` text an older build letters, checked, kept in a file,
//! followed by a parameter's rename, and made from an older object's `{Parameter}` text.

use serde_json::{Value, json};

use openarchistudio_core::engine::Session;
use openarchistudio_core::object::{Label, LabelPart, ObjectDefinition};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A Generic Annotation object `Tag`, its parameters a text `Drawn By` (`drawn`) and a length `Width` of 100, its one symbol
/// a label of `parts`.
fn object(drawn: &str, parts: Value) -> Value {
    json!({"name": "Tag", "category": "annotation", "types": {"Standard": {}},
           "parameters": [{"name": "Drawn By", "kind": "text", "value": drawn}, {"name": "Width", "value": 100}],
           "symbols": [{"text": {"at": [0, 0], "height": 2.5, "value": "", "parts": parts}}]})
}

/// What its one label letters for its type's values.
fn lettered(f: &ObjectDefinition) -> String {
    let values = f.values("Standard", &Default::default()).unwrap();
    let marks = openarchistudio_core::object::annotation::marks_indexed(f, &values).unwrap();
    match marks.into_iter().map(|(_, m)| m).next() {
        Some(openarchistudio_core::object::annotation::PaperMark::Label { text, .. }) => text,
        other => panic!("no label: {other:?}"),
    }
}

fn tag(s: &Session) -> &ObjectDefinition {
    &s.model.objects["Tag"]
}

#[test]
fn a_label_letters_its_parts_each_with_its_prefix_and_suffix_a_break_starting_a_line() {
    let mut s = Session::new();
    let parts = json!([{"parameter": "Drawn By", "prefix": "by "}, {"parameter": "Width", "prefix": "W=", "suffix": " mm", "break": true},
                       {"parameter": "Width", "suffix": "!"}]);
    run(&mut s, "object", object("AB", parts));
    assert_eq!(lettered(tag(&s)), "by AB W=100 mm\n100!", "a space between parts on a line, the break after its part");
    // Its value is the `{Parameter}` text an older build letters the same.
    let l = tag(&s).symbols[0].text.as_ref().unwrap();
    assert_eq!(l.value, "by {Drawn By} W={Width} mm\n{Width}!");
}

#[test]
fn a_part_with_no_value_is_left_out_and_the_object_editor_shows_its_sample_else_its_parameters_name() {
    let mut s = Session::new();
    let parts = json!([{"parameter": "Drawn By", "prefix": "by ", "sample": "XY"}, {"parameter": "Width", "suffix": " mm"}]);
    run(&mut s, "object", object("", parts));
    assert_eq!(lettered(tag(&s)), "100 mm", "nothing drawn of a part whose parameter says nothing, its prefix too");
    let mut sampled = tag(&s).clone();
    sampled.samples = true;
    assert_eq!(lettered(&sampled), "by XY Width mm", "in the Object Editor, as Revit's: its sample, else its parameter's name");
    // Samples are the editor's alone: never in a file.
    assert!(!serde_json::to_string(&sampled).unwrap().contains("samples"));
}

#[test]
fn a_label_of_no_parameter_says_label_in_the_object_editor_so_it_can_be_seen_and_picked() {
    let mut s = Session::new();
    run(&mut s, "object", object("AB", json!([])));
    assert_eq!(lettered(tag(&s)), "", "in a project, nothing");
    let mut sampled = tag(&s).clone();
    sampled.samples = true;
    assert_eq!(lettered(&sampled), "<Label>");
}

#[test]
fn a_labels_parts_are_checked() {
    let mut s = Session::new();
    let e = s.execute("object", &object("AB", json!([{"parameter": "Drawn"}]))).unwrap_err();
    assert!(e.contains("Drawn") && e.contains("Drawn By"), "a parameter the object hasn't, with those it has: {e}");
    let e = s.execute("object", &object("AB", json!([{"parameter": "Width", "prefix": "{x"}]))).unwrap_err();
    assert!(e.contains("brace"), "{e}");
    let e = s.execute("object", &object("AB", json!([{"parameter": "Width", "suffix": "a\u{7}"}]))).unwrap_err();
    assert!(e.contains("suffix"), "{e}");
    let many: Vec<Value> = (0..33).map(|_| json!({"parameter": "Width"})).collect();
    let e = s.execute("object", &object("AB", json!(many))).unwrap_err();
    assert!(e.contains("32"), "{e}");
    let e = s.execute("object", &object("AB", json!([{"parameter": "Width", "prefx": "x"}]))).unwrap_err();
    assert!(e.contains("prefx"), "a misspelled field: {e}");
    assert!(!s.model.objects.contains_key("Tag"));
}

#[test]
fn a_labels_parts_are_kept_in_a_file_and_follow_a_parameters_rename() {
    let mut s = Session::new();
    run(
        &mut s,
        "object",
        object("AB", json!([{"parameter": "Drawn By", "prefix": "by ", "sample": "XY", "break": true}, {"parameter": "Width"}])),
    );
    let back = openarchistudio_core::model::Model::read(&s.model.to_json().unwrap()).unwrap().0;
    assert_eq!(back.objects["Tag"].symbols[0].text, tag(&s).symbols[0].text);
    let mut f = tag(&s).clone();
    f.rename_parameter("Drawn By", "Author");
    let l = f.symbols[0].text.as_ref().unwrap();
    assert_eq!(l.parts[0].parameter, "Author");
    assert_eq!(l.value, "by {Author}\n{Width}");
}

#[test]
fn an_older_objects_parameter_text_is_read_as_parts_where_it_says_the_same() {
    let parts = Label::parts_of("by {Drawn By} W={Width} mm\n{Width}!").unwrap();
    assert_eq!(
        parts,
        vec![
            LabelPart { parameter: "Drawn By".into(), prefix: "by ".into(), ..LabelPart::default() },
            LabelPart { parameter: "Width".into(), prefix: "W=".into(), suffix: " mm".into(), line_break: true, ..LabelPart::default() },
            LabelPart { parameter: "Width".into(), suffix: "!".into(), ..LabelPart::default() },
        ]
    );
    assert_eq!(Label::parts_of("{Width}").unwrap(), vec![LabelPart { parameter: "Width".into(), ..LabelPart::default() }]);
    // Words between two parts: the first's suffix up to the space (or the line's end), the rest the next one's prefix.
    assert_eq!(
        Label::parts_of("{A} and {B}").unwrap(),
        vec![
            LabelPart { parameter: "A".into(), ..LabelPart::default() },
            LabelPart { parameter: "B".into(), prefix: "and ".into(), ..LabelPart::default() }
        ]
    );
    // What parts can't say the same is left a text: no parameter, two run together, a blank line between two.
    assert_eq!(Label::parts_of("plain words"), None);
    assert_eq!(Label::parts_of("{A}{B}"), None);
    assert_eq!(Label::parts_of("{A}\n\n{B}"), None);
}
