//! Round-trip native shared object parameters through the same commands as the editors.

use std::path::PathBuf;

use serde_json::{Value, json};

use openarchistudio_core::engine::Session;
use openarchistudio_core::object::{Category, Group, Kind, Under};
use openarchistudio_core::shared_parameters::{self, SharedFile};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn err(s: &mut Session, id: &str, p: Value) -> String {
    match s.execute(id, &p) {
        Ok(r) => panic!("{id} {p} should have been refused, and did {r}"),
        Err(e) => e,
    }
}

/// A folder of the test's own, emptied first.
fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("openarchistudio-shared-params-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap_or_else(|e| panic!("{e}"));
    d
}

const FIRE: &str = "6f1c2a3b-4d5e-4f60-8a71-92b3c4d5e6f7";
const MAKER: &str = "0a1b2c3d-4e5f-4a6b-9c7d-8e9fa0b1c2d3";
const SPAN: &str = "11112222-3333-4444-8555-666677778888";
const AREA: &str = "21112222-3333-4444-8555-666677778888";
const DOCS: &str = "31112222-3333-4444-8555-666677778888";
const LOAD: &str = "41112222-3333-4444-8555-666677778888";
const HANDLE: &str = "51112222-3333-4444-8555-666677778888";
const COST: &str = "61112222-3333-4444-8555-666677778888";

/// A cabinet object with a width, as the object parameter tests make one, and a shelf with nothing shared.
fn objects(s: &mut Session) {
    run(
        s,
        "object",
        json!({"name": "Cabinet", "parameters": [{"name": "Width", "value": 600}], "types": {"Small": {"Width": 500}},
               "forms": [{"profile": [[0, 0], ["Width", 0], ["Width", 400], [0, 400]], "to": 900}]}),
    );
    run(s, "object", json!({"name": "Shelf", "parameters": [{"name": "Depth", "value": 300}], "types": {"A": {}}}));
}

/// A file made by commands: two groups, a parameter of every kind OpenArchiStudio has.
fn made(s: &mut Session, path: &PathBuf) {
    run(s, "shared_parameters", json!({"action": "create", "path": path}));
    run(s, "shared_parameters", json!({"action": "add_group", "path": path, "group": "Identity"}));
    run(s, "shared_parameters", json!({"action": "add_group", "path": path, "group": "Dimensions"}));
    let add = |s: &mut Session, group: &str, name: &str, kind: &str, guid: &str, extra: Value| {
        let mut p = json!({"action": "add", "path": path, "group": group, "name": name, "kind": kind});
        if !guid.is_empty() {
            p["guid"] = json!(guid);
        }
        if let (Some(p), Value::Object(extra)) = (p.as_object_mut(), extra) {
            p.extend(extra);
        }
        run(s, "shared_parameters", p)
    };
    add(s, "Identity", "Fire Rating", "text", FIRE, json!({"description": "Resistance to fire, in minutes — EI 60"}));
    add(s, "Identity", "Maker", "text", MAKER, json!({"visible": false, "modifiable": false}));
    add(s, "Dimensions", "Clear Span", "length", SPAN, json!({}));
    add(s, "Dimensions", "Net Area", "area", AREA, json!({}));
    add(s, "Identity", "Datasheet", "url", DOCS, json!({}));
    add(s, "Identity", "Load Class", "integer", LOAD, json!({}));
    add(s, "Identity", "Handle", "variant", HANDLE, json!({"of": "furniture"}));
    for (name, kind) in [("Cost Factor", "number"), ("Tilt", "angle"), ("Bulk", "volume"), ("Fixed", "yesno"), ("Finish", "material")] {
        add(s, "Dimensions", name, kind, "", json!({}));
    }
}

#[test]
fn a_file_written_by_commands_reads_back_as_it_was_written() {
    let d = dir("round-trip");
    let path = d.join("shared.oasshared");
    let mut s = Session::new();
    let steps = s.history().len();
    made(&mut s, &path);
    assert_eq!(s.history().len(), steps, "a file of the user's own is no undo step of the project's");
    let listed = run(&mut s, "shared_parameters", json!({"path": path}));
    let groups: Vec<&str> = listed["groups"].as_array().into_iter().flatten().filter_map(|g| g["name"].as_str()).collect();
    assert_eq!(groups, ["Identity", "Dimensions"], "{listed}");
    let identity = &listed["groups"][0]["parameters"];
    let fire = identity.as_array().and_then(|ps| ps.iter().find(|p| p["name"] == "Fire Rating")).cloned().unwrap_or_default();
    assert_eq!(fire["guid"], json!(FIRE));
    assert_eq!(fire["kind"], json!("text"));
    assert_eq!(fire["description"], json!("Resistance to fire, in minutes — EI 60"));
    assert_eq!((fire["visible"].clone(), fire["modifiable"].clone()), (json!(true), json!(true)));
    let maker = identity.as_array().and_then(|ps| ps.iter().find(|p| p["name"] == "Maker")).cloned().unwrap_or_default();
    assert_eq!((maker["visible"].clone(), maker["modifiable"].clone()), (json!(false), json!(false)), "{maker}");
    let handle = identity.as_array().and_then(|ps| ps.iter().find(|p| p["name"] == "Handle")).cloned().unwrap_or_default();
    assert_eq!((handle["kind"].clone(), handle["of"].clone()), (json!("variant"), json!("furniture")), "{handle}");
    // Each one made without a GUID was given a new one of its own.
    let all: Vec<&Value> = listed["groups"].as_array().into_iter().flatten().flat_map(|g| g["parameters"].as_array()).flatten().collect();
    assert_eq!(all.len(), 12);
    let mut guids: Vec<&str> = all.iter().filter_map(|p| p["guid"].as_str()).collect();
    guids.sort_unstable();
    guids.dedup();
    assert_eq!(guids.len(), 12, "{listed}");
    assert!(guids.iter().all(|g| openarchistudio_core::ids::Guid::parse(g).is_some_and(|g| g.pending().is_none())));
    // The file is Revit's layout: a BOM, the META, GROUP and PARAM headers, tab-separated rows, lines ended as Windows ends them.
    let file = SharedFile::read(&path).unwrap();
    assert_eq!(file.parameters.len(), 12);
    let handle = file.parameters.iter().find(|p| p.name == "Handle").unwrap();
    assert_eq!(handle.of, Some(Category::Furniture));
    let copy = d.join("copy.oasshared");
    file.write(&copy).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), std::fs::read(copy).unwrap());
    let _ = std::fs::remove_dir_all(d);
}

fn change_parameter(source: &std::path::Path, dest: &std::path::Path, name: &str, field: &str, value: Value) {
    let mut file: Value = serde_json::from_slice(&std::fs::read(source).unwrap()).unwrap();
    let parameter = file["parameters"].as_array_mut().unwrap().iter_mut().find(|q| q["name"] == name).unwrap();
    parameter[field] = value;
    std::fs::write(dest, file.to_string()).unwrap();
}

#[test]
fn the_commands_refuse_what_they_cant_do_and_leave_the_file_as_it_was() {
    let d = dir("refusals");
    let path = d.join("shared.oasshared");
    let mut s = Session::new();
    objects(&mut s);
    made(&mut s, &path);
    let before = std::fs::read(&path).unwrap_or_default();
    let unknown = d.join("unknown.oasshared");
    change_parameter(&path, &unknown, "Maker", "kind", json!("unknown"));
    let garbage = d.join("garbage.oasshared");
    std::fs::write(&garbage, "not a shared parameters file").unwrap_or_else(|e| panic!("{e}"));
    let big = d.join("big.oasshared");
    std::fs::write(&big, vec![b'#'; shared_parameters::MAX_FILE as usize + 1]).unwrap_or_else(|e| panic!("{e}"));
    let twice = d.join("twice.oasshared");
    change_parameter(&path, &twice, "Maker", "name", json!("Fire Rating"));
    let sp = |p: Value| ("shared_parameters", p);
    for ((cmd, p), said) in [
        (sp(json!({})), "`path`"),
        (sp(json!({"path": d.join("none.oasshared")})), "none.oasshared"),
        (sp(json!({"path": big})), "too large"),
        (sp(json!({"path": garbage})), "garbage.oasshared"),
        (sp(json!({"path": path, "action": "explode"})), "explode"),
        (sp(json!({"path": path, "wat": 1})), "`wat`"),
        (sp(json!({"path": path, "action": "create"})), "replace"),
        (sp(json!({"path": path, "action": "add_group", "group": "Identity"})), "Identity"),
        (sp(json!({"path": path, "action": "add_group", "group": " "})), "group"),
        (sp(json!({"path": path, "action": "add_group", "group": "a\tb"})), "group"),
        (sp(json!({"path": garbage, "action": "add_group", "group": "New"})), "garbage.oasshared"),
        (sp(json!({"path": path, "action": "add", "group": "Nowhere", "name": "X", "kind": "text"})), "add_group"),
        (sp(json!({"path": path, "action": "add", "group": "Identity", "name": "Fire Rating", "kind": "text"})), "Fire Rating"),
        (sp(json!({"path": path, "action": "add", "group": "Identity", "name": "Other", "kind": "text", "guid": FIRE})), FIRE),
        (sp(json!({"path": path, "action": "add", "group": "Identity", "name": "Other", "kind": "text", "guid": "x"})), "GUID"),
        (sp(json!({"path": path, "action": "add", "group": "Identity", "name": "Other", "kind": "money"})), "money"),
        (sp(json!({"path": path, "action": "add", "group": "Identity", "name": "Other"})), "kind"),
        (sp(json!({"path": path, "action": "add", "group": "Identity", "name": "Other", "kind": "variant"})), "`of`"),
        (sp(json!({"path": path, "action": "add", "group": "Identity", "name": "Other", "kind": "text", "of": "furniture"})), "`of`"),
        (sp(json!({"path": path, "action": "add", "group": "Identity", "name": "1 Bad-Name", "kind": "text"})), "1 Bad-Name"),
        (
            sp(json!({"path": path, "action": "add", "group": "Identity", "name": "Other", "kind": "text", "description": "a\nb"})),
            "description",
        ),
        (sp(json!({"path": path, "action": "add", "group": "Identity", "name": "Other", "kind": "text", "visible": "no"})), "visible"),
        (sp(json!({"path": path, "action": "load", "object": "Cabinet"})), "`name` or `guid`"),
        (sp(json!({"path": path, "action": "load", "object": "Cabinet", "name": "Nothing"})), "Nothing"),
        (sp(json!({"path": path, "action": "load", "object": "Cabinet", "guid": COST})), COST),
        (sp(json!({"path": path, "action": "load", "name": "Fire Rating"})), "`object`"),
        (sp(json!({"path": path, "action": "load", "object": "Nowhere", "name": "Fire Rating"})), "Nowhere"),
        (sp(json!({"path": path, "action": "load", "object": "Cabinet", "name": "Fire Rating", "under": "two\nlines"})), "under"),
        (sp(json!({"path": path, "action": "load", "object": "Cabinet", "name": "Fire Rating", "instance": "x"})), "instance"),
        (sp(json!({"path": unknown})), "unknown"),
        (sp(json!({"path": twice})), "duplicate"),
        (sp(json!({"path": path, "action": "export", "object": "Nowhere"})), "Nowhere"),
        (sp(json!({"path": path, "action": "export", "object": "Shelf"})), "no shared parameters"),
        (sp(json!({"path": path, "action": "export"})), "no shared parameters"),
    ] {
        let e = err(&mut s, cmd, p.clone());
        assert!(e.contains(said), "{p}: {e}");
    }
    assert_eq!(std::fs::read(&path).unwrap_or_default(), before, "the file is as it was");
    assert_eq!(
        openarchistudio_core::project_file::read_to_string(&garbage).unwrap_or_default(),
        "not a shared parameters file",
        "never written over"
    );
    // An object parameter of the name already there, and the parameter itself already there.
    run(&mut s, "object", json!({"name": "Cabinet", "parameter": {"name": "Fire Rating", "kind": "text"}}));
    let e = err(&mut s, "shared_parameters", json!({"path": path, "action": "load", "object": "Cabinet", "name": "Fire Rating"}));
    assert!(e.contains("Cabinet") && e.contains("Fire Rating") && e.contains("already"), "{e}");
    run(&mut s, "object", json!({"name": "Cabinet", "delete_parameter": ["Fire Rating"]}));
    run(&mut s, "shared_parameters", json!({"path": path, "action": "load", "object": "Cabinet", "name": "Fire Rating"}));
    let e = err(&mut s, "shared_parameters", json!({"path": path, "action": "load", "object": "Cabinet", "guid": FIRE}));
    assert!(e.contains("already"), "{e}");
    let open = d.join("open.oasshared");
    change_parameter(&path, &open, "Handle", "of", Value::Null);
    let e = err(&mut s, "shared_parameters", json!({"path": open, "action": "load", "object": "Shelf", "name": "Handle"}));
    assert!(e.contains("`of`") && e.contains("Handle"), "{e}");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_parameter_from_the_file_goes_into_an_object_and_is_there_when_the_project_is_read_again() {
    let d = dir("load");
    let path = d.join("shared.oasshared");
    let mut s = Session::new();
    objects(&mut s);
    made(&mut s, &path);
    let steps = s.history().len();
    let r = run(
        &mut s,
        "shared_parameters",
        json!({"path": path, "action": "load", "object": "Cabinet", "name": "Fire Rating", "instance": true, "under": "identity-data"}),
    );
    assert_eq!(
        (r["object"].clone(), r["parameter"].clone(), r["guid"].clone()),
        (json!("Cabinet"), json!("Fire Rating"), json!(FIRE)),
        "{r}"
    );
    assert_eq!(s.history().len(), steps + 1, "one undo step");
    run(&mut s, "shared_parameters", json!({"path": path, "action": "load", "object": "Cabinet", "guid": SPAN}));
    let f = &s.model.objects["Cabinet"];
    let fire = f.parameters.iter().find(|p| p.name == "Fire Rating").cloned().unwrap_or_default();
    assert_eq!(fire.shared.map(|g| g.to_string()).as_deref(), Some(FIRE));
    assert_eq!((fire.kind, fire.instance, fire.group()), (Kind::Text, true, Under::Group(Group::IdentityData)));
    let span = f.parameters.iter().find(|p| p.name == "Clear Span").cloned().unwrap_or_default();
    assert_eq!(
        (span.kind, span.instance, span.group()),
        (Kind::Length, false, Under::Group(Group::Dimensions)),
        "a type parameter under its kind's group"
    );
    // Its name and kind are the file's: the object can't change them.
    let e = err(&mut s, "object", json!({"name": "Cabinet", "parameter": {"name": "Fire Rating", "rename": "Rating"}}));
    assert!(e.contains("shared"), "{e}");
    // A component holds a value of it; the project, written and read, and the object, saved and loaded elsewhere, keep it all.
    let id = run(&mut s, "component", json!({"object": "Cabinet", "at": [0, 0]}))["id"].as_u64().unwrap_or_default();
    run(&mut s, "modify", json!({"id": id, "params": {"Fire Rating": "EI 60"}}));
    let (back, left_out) =
        openarchistudio_core::model::Model::read(&s.model.to_json().unwrap_or_default()).unwrap_or_else(|e| panic!("{e}"));
    assert!(left_out.is_empty(), "{left_out:?}");
    assert_eq!(back.objects["Cabinet"], s.model.objects["Cabinet"]);
    assert_eq!(openarchistudio_core::element_json(&back, id)["values"]["Fire Rating"], json!("EI 60"));
    let object = d.join("cabinet.oas");
    run(&mut s, "object", json!({"name": "Cabinet", "save": object}));
    let mut other = Session::new();
    run(&mut other, "object", json!({"path": object}));
    assert_eq!(other.model.objects["Cabinet"].parameters, s.model.objects["Cabinet"].parameters);
    // Undone, the object is as it was.
    run(&mut s, "undo", json!({}));
    run(&mut s, "undo", json!({}));
    run(&mut s, "undo", json!({}));
    run(&mut s, "undo", json!({}));
    assert!(s.model.objects["Cabinet"].parameters.iter().all(|p| p.shared.is_none()));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn one_shared_parameter_in_two_objects_is_one_guid_and_another_name_for_it_is_refused() {
    let d = dir("two");
    let path = d.join("shared.oasshared");
    let mut s = Session::new();
    objects(&mut s);
    made(&mut s, &path);
    run(&mut s, "shared_parameters", json!({"path": path, "action": "load", "object": "Cabinet", "name": "Fire Rating"}));
    run(&mut s, "shared_parameters", json!({"path": path, "action": "load", "object": "Shelf", "name": "Fire Rating", "instance": true}));
    let guid = |s: &Session, f: &str| s.model.objects[f].parameters.iter().find(|p| p.name == "Fire Rating").and_then(|p| p.shared);
    assert_eq!(guid(&s, "Cabinet"), guid(&s, "Shelf"));
    // The project lists where each of the file's parameters is used.
    let r = run(&mut s, "shared_parameters", json!({"path": path}));
    assert_eq!(r["groups"][0]["parameters"][0]["objects"], json!(["Cabinet", "Shelf"]), "{r}");
    // Another file says the same GUID under another name, or of another kind: refused, saying which object holds it as what.
    let renamed = d.join("renamed.oasshared");
    change_parameter(&path, &renamed, "Fire Rating", "name", json!("Fire Resistance"));
    run(
        &mut s,
        "object",
        json!({"name": "Rating Bench", "parameters": [{"name": "Seats", "kind": "integer", "value": 2}], "types": {"A": {}}}),
    );
    let e =
        err(&mut s, "shared_parameters", json!({"path": renamed, "action": "load", "object": "Rating Bench", "name": "Fire Resistance"}));
    assert!(e.contains(FIRE) && e.contains("Fire Resistance") && e.contains("`Fire Rating`") && e.contains("Cabinet"), "{e}");
    let retyped = d.join("retyped.oasshared");
    change_parameter(&path, &retyped, "Fire Rating", "kind", json!("integer"));
    let e = err(&mut s, "shared_parameters", json!({"path": retyped, "action": "load", "object": "Rating Bench", "name": "Fire Rating"}));
    assert!(e.contains(FIRE) && e.contains("a whole number") && e.contains("text") && e.contains("Cabinet"), "{e}");
    // And one name the project shares as another GUID.
    let regiud = d.join("reguid.oasshared");
    let text = openarchistudio_core::project_file::read_to_string(&path).unwrap_or_default().replace(FIRE, COST);
    std::fs::write(&regiud, text).unwrap_or_else(|e| panic!("{e}"));
    let e = err(&mut s, "shared_parameters", json!({"path": regiud, "action": "load", "object": "Rating Bench", "name": "Fire Rating"}));
    assert!(e.contains(FIRE) && e.contains(COST) && e.contains("Cabinet"), "{e}");
    assert!(s.model.objects["Rating Bench"].parameters.iter().all(|p| p.shared.is_none()));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn an_objects_shared_parameters_go_out_to_a_file() {
    let d = dir("export");
    let mut s = Session::new();
    objects(&mut s);
    run(
        &mut s,
        "object",
        json!({"name": "Cabinet", "parameter": {"name": "Fire Rating", "kind": "text", "shared": FIRE, "instance": true}}),
    );
    run(&mut s, "object", json!({"name": "Cabinet", "parameter": {"name": "Clear Span", "kind": "length", "shared": SPAN}}));
    run(&mut s, "object", json!({"name": "Cabinet", "parameter": {"name": "Handle", "kind": "variant", "of": "door", "shared": HANDLE}}));
    run(&mut s, "object", json!({"name": "Shelf", "parameter": {"name": "Fire Rating", "kind": "text", "shared": FIRE}}));
    run(&mut s, "object", json!({"name": "Shelf", "parameter": {"name": "Load Class", "kind": "integer", "shared": LOAD}}));
    // Into a new file, under a group named for the object; only the shared ones.
    let path = d.join("out.oasshared");
    let r = run(&mut s, "shared_parameters", json!({"path": path, "action": "export", "object": "Cabinet"}));
    assert_eq!(r["added"], json!(["Fire Rating", "Clear Span", "Handle"]), "{r}");
    assert_eq!(r["group"], json!("Cabinet"));
    let listed = run(&mut s, "shared_parameters", json!({"path": path}));
    let ps = &listed["groups"][0]["parameters"];
    assert_eq!(ps.as_array().map(Vec::len), Some(3), "{listed}");
    assert_eq!((ps[0]["guid"].clone(), ps[0]["kind"].clone()), (json!(FIRE), json!("text")));
    assert_eq!((ps[2]["kind"].clone(), ps[2]["of"].clone()), (json!("variant"), json!("door")));
    // What the file has already is kept as the file says it (its description too); every object's, into a group given.
    change_parameter(&path, &path, "Fire Rating", "description", json!("In minutes"));
    let r = run(&mut s, "shared_parameters", json!({"path": path, "action": "export", "group": "Everything"}));
    assert_eq!((r["added"].clone(), r["kept"].clone()), (json!(["Load Class"]), json!(["Clear Span", "Fire Rating", "Handle"])), "{r}");
    let listed = run(&mut s, "shared_parameters", json!({"path": path}));
    assert_eq!(listed["groups"][0]["parameters"][0]["description"], json!("In minutes"));
    assert_eq!(listed["groups"][1]["name"], json!("Everything"));
    assert_eq!(listed["groups"][1]["parameters"][0]["name"], json!("Load Class"));
    // Again, nothing new.
    let r = run(&mut s, "shared_parameters", json!({"path": path, "action": "export"}));
    assert_eq!(r["added"], json!([]), "{r}");
    // Loaded into a project of its own from the file, it is the same parameter.
    let mut other = Session::new();
    run(&mut other, "object", json!({"name": "Writing Desk", "parameters": [{"name": "Width", "value": 1200}], "types": {"A": {}}}));
    run(&mut other, "shared_parameters", json!({"path": path, "action": "load", "object": "Writing Desk", "name": "Load Class"}));
    let p = other.model.objects["Writing Desk"].parameters.iter().find(|p| p.name == "Load Class").cloned().unwrap_or_default();
    assert_eq!((p.kind, p.shared.map(|g| g.to_string())), (Kind::Integer, Some(LOAD.to_string())));
    let clash = d.join("clash.oasshared");
    change_parameter(&path, &clash, "Load Class", "kind", json!("text"));
    let e = err(&mut s, "shared_parameters", json!({"path": clash, "action": "export", "object": "Shelf"}));
    assert!(e.contains("Load Class") && e.contains(LOAD), "{e}");
    let named = d.join("named.oasshared");
    let text = openarchistudio_core::project_file::read_to_string(&path).unwrap_or_default().replace(LOAD, COST);
    std::fs::write(&named, &text).unwrap_or_else(|e| panic!("{e}"));
    let e = err(&mut s, "shared_parameters", json!({"path": named, "action": "export", "object": "Shelf"}));
    assert!(e.contains("Load Class") && e.contains(COST), "{e}");
    assert_eq!(openarchistudio_core::project_file::read_to_string(&named).unwrap_or_default(), text);
    run(&mut s, "object", json!({"name": "Shelf", "parameter": {"name": "Rack Type", "kind": "variant", "of": "rack", "shared": COST}}));
    let rack = d.join("rack.oasshared");
    run(&mut s, "shared_parameters", json!({"path": rack, "action": "export", "object": "Shelf"}));
    let entries = SharedFile::read(&rack).unwrap();
    assert!(entries.parameters.iter().any(|q| q.name == "Rack Type" && q.of == Some(Category::Rack)));
    let _ = std::fs::remove_dir_all(d);
}

/// What the hostile sweep gives `shared_parameters` besides its every-command values: each action with keys it takes, in a
/// folder of the sweep's own, some files real and some hostile.
pub(crate) fn sweep_payloads() -> Vec<(&'static str, Value)> {
    let d = std::env::temp_dir().join(format!("openarchistudio-shared-params-sweep-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&d);
    let good = d.join("good.oasshared");
    let _ = std::fs::remove_file(&good);
    made(&mut Session::new(), &good);
    let junk = d.join("junk.oasshared");
    let _ = std::fs::write(&junk, b"\xff\xfe\x00\xd8\tPARAM\t\x00\x00");
    let deep = d.join("deep.oasshared");
    let _ = std::fs::write(&deep, "[".repeat(10_000));
    let fresh = d.join("fresh.oasshared");
    let _ = std::fs::remove_file(&fresh);
    let sp = |p: Value| ("shared_parameters", p);
    vec![
        sp(json!({"path": good})),
        sp(json!({"path": junk})),
        sp(json!({"path": deep})),
        sp(json!({"path": d})),
        sp(json!({"path": good, "action": 5})),
        sp(json!({"path": fresh, "action": "create"})),
        sp(json!({"path": fresh, "action": "create", "replace": "yes"})),
        sp(json!({"path": good, "action": "add_group", "group": "x".repeat(10_000)})),
        sp(json!({"path": good, "action": "add_group", "group": "\u{0}"})),
        sp(
            json!({"path": good, "action": "add", "group": "General", "name": "A", "kind": "text", "guid": "00000000-0000-0000-0000-000000000005"}),
        ),
        sp(json!({"path": good, "action": "add", "group": "General", "name": "A", "kind": ["text"], "of": 5, "visible": 1e300})),
        sp(json!({"path": good, "action": "add", "group": [], "name": {}, "kind": "variant", "of": "nowhere"})),
        sp(json!({"path": good, "action": "add", "group": "General", "name": "A", "kind": "text", "description": "d".repeat(100_000)})),
        sp(json!({"path": good, "action": "load", "object": "Outlet", "name": "Fire Rating", "instance": true, "under": "data"})),
        sp(json!({"path": good, "action": "load", "object": "Outlet", "name": "Cost"})),
        sp(json!({"path": good, "action": "load", "object": "Outlet", "guid": SPAN, "under": 5, "of": "furniture"})),
        sp(json!({"path": good, "action": "load", "object": "Outlet", "name": "Handle", "of": []})),
        sp(json!({"path": good, "action": "load", "object": "Outlet", "guid": 100002})),
        sp(json!({"path": good, "action": "load", "object": "Outlet", "guid": "{6F1C2A3B-4D5E-4F60-8A71-92B3C4D5E6F7}"})),
        sp(json!({"path": junk, "action": "load", "object": "Outlet", "name": "Maker"})),
        sp(json!({"path": d.join("out.oasshared"), "action": "export", "object": "Outlet", "group": "G"})),
        sp(json!({"path": d.join("out.oasshared"), "action": "export", "group": "\t"})),
        sp(json!({"path": junk, "action": "export"})),
    ]
}
