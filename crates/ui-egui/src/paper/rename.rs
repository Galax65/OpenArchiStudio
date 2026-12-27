use super::*;
use openarchistudio_core::engine::Session;

fn pages() -> (Arc<Model>, Id, Id) {
    let mut s = Session::new();
    s.script(
        r#"wall {"points":[[0,0],[4000,0],[4000,3000]],"closed":true}
sheet {"number":"A101","name":"First"}
place {"sheet":"A101","view":"Level 1","at":[195,148],"scale":50}
sheet {"number":"A102","name":"Second"}"#,
    )
    .unwrap();
    let a = s.model.sheet_numbered("A101").unwrap();
    let b = s.model.sheet_numbered("A102").unwrap();
    (Arc::clone(&s.model), a, b)
}

fn same(a: &Drawing, b: &Drawing) -> bool {
    a.owners == b.owners
        && a.parts == b.parts
        && a.pens == b.pens
        && a.notes == b.notes
        && a.prims.len() == b.prims.len()
        && a.prims.iter().zip(&b.prims).all(|(p, q)| p.same_as(q))
}

fn change(m: &Model, id: Id, number: bool) -> Arc<Model> {
    let mut next = m.clone();
    if let Some(Element::Sheet(sheet)) = next.elements.get_mut(id) {
        if number {
            sheet.number = "X-201".into();
        } else {
            sheet.name = "Renamed layout".into();
        }
    }
    Arc::new(next)
}

#[test]
fn sheet_rename_keeps_only_the_plan_and_rebuilds_the_stamp_on_edit_and_undo() {
    let (a, id, other) = pages();
    let (first, cache) = sheet::preview(&a, id, None).unwrap();
    let b = change(&a, id, false);
    let (second, cache) = sheet::preview(&b, id, Some(cache)).unwrap();
    assert_eq!(cache.reused(), 1);
    assert!(!same(&first, &second));
    assert!(same(&second, &sheet::draw(&b, id).unwrap()));
    let c = change(&b, other, false);
    let (third, cache) = sheet::preview(&c, id, Some(cache)).unwrap();
    assert_eq!(cache.reused(), 1);
    assert!(same(&third, &sheet::draw(&c, id).unwrap()));
    let (undo, cache) = sheet::preview(&b, id, Some(cache)).unwrap();
    assert_eq!(cache.reused(), 1);
    assert!(same(&undo, &second));
    let (undo, cache) = sheet::preview(&a, id, Some(cache)).unwrap();
    assert_eq!(cache.reused(), 1);
    assert!(same(&undo, &first));
}

#[test]
fn sheet_rename_invalidates_for_references_changed_geometry_or_a_different_sheet() {
    let (a, id, other) = pages();
    let (_drawing, cache) = sheet::preview(&a, id, None).unwrap();
    let numbered = change(&a, other, true);
    let (d, plans) = sheet::preview(&numbered, id, Some(Arc::clone(&cache))).unwrap();
    assert_eq!(plans.reused(), 0);
    assert!(same(&d, &sheet::draw(&numbered, id).unwrap()));
    let mut moved = (*a).clone();
    for (_, e) in moved.elements.iter_mut() {
        if let Element::Viewport(vp) = e {
            vp.angle = 90.;
        }
    }
    let moved = Arc::new(moved);
    let (d, plans) = sheet::preview(&moved, id, Some(Arc::clone(&cache))).unwrap();
    assert_eq!(plans.reused(), 0);
    assert!(same(&d, &sheet::draw(&moved, id).unwrap()));
    let (_, plans) = sheet::preview(&a, other, Some(cache)).unwrap();
    assert_eq!(plans.reused(), 0);
}
