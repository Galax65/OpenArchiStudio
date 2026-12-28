//! A schedule of a project large enough for a worker to make it.

use super::*;

/// Steps until the schedule on screen is of the model as it is, never without a table: how many rows it lists.
fn rows(h: &mut Harness<BimApp>, blank: bool) -> usize {
    for _ in 0..2000 {
        h.step();
        let app = h.state();
        let listed = app.schedule_rows.len();
        assert!(blank || listed > 0, "the table of before the edit stays while the next is made");
        if !app.calculation.pending(&app.session.model, app.sheet) {
            return listed;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the schedule wasn't made");
}

#[test]
fn a_big_projects_schedule_stays_on_screen_while_an_edit_brings_it_up_to_date() {
    let walls: String = (0..300).map(|k| format!("wall {{\"points\": [[0,{0}],[3000,{0}]]}}\n", k * 1000)).collect();
    let mut h = app(&walls);
    assert!(h.state().session.model.elements.len() >= 256, "few elements are listed in the frame, with no worker");
    h.state_mut().open_sheet(Sheet::Schedule("wall"));
    let all = rows(&mut h, true);
    assert!(all > 0);
    let wall = ids(&h, "wall")[0];
    let listed = |h: &Harness<BimApp>| h.state().schedule_rows.iter().any(|(_, _, ids)| ids.contains(&wall));
    assert!(listed(&h));
    h.state_mut().session.execute("delete", &json!({"ids": [wall]})).unwrap();
    rows(&mut h, false);
    assert!(!listed(&h), "the wall deleted is listed no more");
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    rows(&mut h, false);
    assert!(listed(&h), "and is again once that is undone");
}
