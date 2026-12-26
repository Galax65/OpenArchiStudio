use super::*;
use crate::engine::Session;
use serde_json::Value;
use serde_json::json;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Every breaker of a method one ampere up, so an answer by it differs from the library's.
pub(super) fn breakers_up(v: &mut Value) {
    match v {
        Value::Object(o) => {
            for (k, x) in o.iter_mut() {
                match (k.as_str(), &mut *x) {
                    ("breaker", Value::Number(n)) => *x = json!(n.as_f64().unwrap_or(0.0) + 1.0),
                    ("breaker_a", Value::Array(a)) => a.iter_mut().for_each(|b| *b = json!(b.as_f64().unwrap_or(0.0) + 1.0)),
                    _ => breakers_up(x),
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(breakers_up),
        _ => {}
    }
}

/// Method `key` of `code` changed `n` times over (a factor, or every breaker `n` amperes up).
fn changed(code: &BuildingCode, key: &str, n: u32) -> Value {
    let mut v = code.sections[key].clone();
    if key == "building_demand" {
        v["factor"] = json!(1.0 + f64::from(n));
    } else {
        for _ in 0..n {
            breakers_up(&mut v);
        }
    }
    v
}

fn dir() -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("openarchistudio-codes-matrix-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// CPFL changed under Enel: the pair the cases below start from, and what `demand` answers for each.
fn cpfl_under_enel() -> Session {
    let mut s = Session::new();
    run(&mut s, "building_code", json!({"discipline": "electrical", "set": "nbr-5410", "amendments": ["cpfl", "enel"]}));
    let cpfl = find(Discipline::Electrical, "cpfl").unwrap();
    run(
        &mut s,
        "building_code",
        json!({"discipline": "electrical", "amend": "cpfl", "rules": {"unit_demand": changed(cpfl, "unit_demand", 1)}}),
    );
    s
}

fn cpfl_and_enel(s: &mut Session) -> (Value, Value) {
    let cpfl = run(s, "demand", json!({"utility": "CPFL", "area": 40}))["category"].clone();
    let enel = run(s, "demand", json!({"utility": "ENEL", "network": "aerial", "installed_kw": 8}))["category"].clone();
    (cpfl, enel)
}

#[test]
fn saving_or_importing_again_never_takes_over_a_code_the_project_already_has() {
    // A code of the project's own that happens to bear the name an amendment would get stays as it was.
    let mut s = cpfl_under_enel();
    let before = cpfl_and_enel(&mut s);
    let generated: Vec<String> = super::command::in_force_layered(&s.model.codes, Discipline::Electrical, "Pack")
        .unwrap()
        .into_iter()
        .skip(1)
        .map(|k| k.code)
        .collect();
    assert!(!generated.is_empty());
    for g in &generated {
        let mut t = Session::new();
        *t.model_mut() = (*s.model).clone();
        run(&mut t, "building_code", json!({"discipline": "electrical", "create": g, "over": "nbr-5410"}));
        let theirs = t.model.codes.own.iter().find(|k| k.code == *g).cloned().unwrap();
        run(&mut t, "building_code", json!({"discipline": "electrical", "save": "Pack"}));
        assert_eq!(t.model.codes.own.iter().find(|k| k.code == *g), Some(&theirs), "`{g}` kept as it was");
        assert_eq!(cpfl_and_enel(&mut t), before, "saved beside `{g}`");
    }
    // The same file read twice, the second time under another name and not held to: the first stays whole.
    let path = dir().join("twice.xml");
    let path = path.to_string_lossy();
    run(&mut s, "building_code_export", json!({"discipline": "electrical", "path": path, "name": "Pack"}));
    let mut t = Session::new();
    run(&mut t, "building_code_import", json!({"path": path, "set": true}));
    run(&mut t, "building_code_import", json!({"path": path, "set": false, "name": "Other"}));
    assert_eq!(cpfl_and_enel(&mut t), before, "read again under another name");
    run(&mut t, "building_code_import", json!({"path": path, "set": true, "name": "Other"}));
    assert_eq!(cpfl_and_enel(&mut t), before, "the second held to");
}
