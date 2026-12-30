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
fn sheet_placement_reuses_local_ink_across_moves_and_turns_but_not_scale_changes() {
    let (mut model, id, _) = pages();
    let (mut drawing, mut cache) = sheet::preview(&model, id, None).unwrap();
    let key = model.elements.iter().find_map(|(&k, e)| matches!(e, Element::Viewport(_)).then_some(k)).unwrap();
    for (x, angle, scale) in [(0.23, 0., 50.), (25.81, 37., 50.), (0., 0., 50.), (0., 0., 75.)] {
        let mut next = (*model).clone();
        let Some(Element::Viewport(vp)) = next.elements.get_mut(key) else { panic!("expected the placed plan") };
        vp.at.0 = 195. + x;
        vp.angle = angle;
        vp.scale = scale;
        let expected = sheet::draw(&next.clone(), id).unwrap();
        model.derived.drawings.clear();
        let next = Arc::new(next);
        let (d, plans) = sheet::preview(&next, id, Some(cache)).unwrap();
        assert_eq!(plans.reused(), usize::from(scale == 50.));
        assert!(same(&d, &expected));
        assert!(!same(&drawing, &d));
        (model, drawing, cache) = (next, d, plans);
    }
}

#[test]
fn sheet_rename_invalidates_for_number_changes_and_other_sheets_but_keeps_a_turned_plan() {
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
    assert_eq!(plans.reused(), 1);
    assert!(same(&d, &sheet::draw(&moved.clone(), id).unwrap()));
    let (_, plans) = sheet::preview(&a, other, Some(cache)).unwrap();
    assert_eq!(plans.reused(), 0);
}
