//! Sheets use title block objects (stage 2 of `docs/titleblock-objects-plan.md`): a title block object placed on a sheet at
//! its paper's origin, the sheet's paper its type's; the Default Title Block a project gets; `title_block` placing, changing
//! and taking one off; labels reading the sheet, the project's information and the project parameters for Sheets and Title
//! Blocks.

use serde_json::{Value, json};

use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::object::Category;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// What the title block on sheet `sheet` letters, label by label.
fn lettered(s: &Session, sheet: u64) -> Vec<String> {
    openarchistudio_core::object::title_block::lettered(&s.model, sheet).unwrap_or_else(|e| panic!("{e}"))
}

/// The title block placed on sheet `sheet`: its object and type.
fn placed(s: &Session, sheet: u64) -> Option<(String, String)> {
    s.model.title_block_on(sheet).map(|(_, a)| (a.object.clone(), a.type_name.clone()))
}

#[test]
fn a_new_sheet_has_the_default_title_block_on_it_and_its_paper_is_the_types() {
    let mut s = Session::new();
    let r = run(&mut s, "sheet", json!({"number": "A101", "name": "Plans"}));
    let sheet = r["id"].as_u64().unwrap();
    let (object, ty) = placed(&s, sheet).expect("a title block on it");
    let f = &s.model.objects[&object];
    assert_eq!(f.category, Category::TitleBlock);
    assert_eq!(ty, "A3");
    assert_eq!(s.model.sheet_paper(sheet), Some(P2(420.0, 297.0)));
    assert_eq!(r["title_block"], json!(format!("{object}: {ty}")), "the reply says which");
    // Its labels say the sheet's number and name and the project's.
    let said = lettered(&s, sheet);
    assert!(said.iter().any(|t| t == "A101"), "{said:?}");
    assert!(said.iter().any(|t| t.contains("PLANS") || t.contains("Plans")), "{said:?}");
    // A second sheet takes the same object.
    let other = run(&mut s, "sheet", json!({}))["id"].as_u64().unwrap();
    assert_eq!(placed(&s, other).map(|(f, _)| f), Some(object));
    assert_eq!(s.model.objects.values().filter(|f| f.category == Category::TitleBlock).count(), 1);
}

#[test]
fn a_sheet_of_another_size_takes_the_type_of_that_paper_made_when_there_is_none() {
    let mut s = Session::new();
    let a1 = run(&mut s, "sheet", json!({"size": "A1"}))["id"].as_u64().unwrap();
    let (object, ty) = placed(&s, a1).unwrap();
    assert_eq!(ty, "A1");
    assert_eq!(s.model.sheet_paper(a1), Some(P2(841.0, 594.0)));
    let tall = run(&mut s, "sheet", json!({"size": "A1", "orientation": "portrait"}))["id"].as_u64().unwrap();
    assert_eq!(s.model.sheet_paper(tall), Some(P2(594.0, 841.0)));
    let again = run(&mut s, "sheet", json!({"size": "A1"}))["id"].as_u64().unwrap();
    assert_eq!(placed(&s, again), Some((object.clone(), "A1".into())), "the type made before");
    assert_eq!(s.model.objects[&object].types.len(), 3, "A3, A1 and the A1 standing up");
}

#[test]
fn a_sheet_with_no_title_block_keeps_its_own_paper() {
    let mut s = Session::new();
    let sheet = run(&mut s, "sheet", json!({"title_block": "none", "size": "A2"}))["id"].as_u64().unwrap();
    assert_eq!(placed(&s, sheet), None);
    assert_eq!(s.model.sheet_paper(sheet), Some(P2(594.0, 420.0)));
    assert!(lettered(&s, sheet).is_empty());
}

#[test]
fn title_block_places_one_changes_its_type_and_takes_it_off() {
    let mut s = Session::new();
    let sheet = run(&mut s, "sheet", json!({"title_block": false}))["id"].as_u64().unwrap();
    run(&mut s, "sheet", json!({"size": "A1"}));
    let (object, _) =
        s.model.objects.iter().find(|(_, f)| f.category == Category::TitleBlock).map(|(n, f)| (n.clone(), f.clone())).unwrap();
    let r = run(&mut s, "title_block", json!({"sheet": sheet, "type": format!("{object}: A1")}));
    let id = r["id"].as_u64().unwrap();
    assert_eq!(s.model.sheet_paper(sheet), Some(P2(841.0, 594.0)));
    // Placed again, the one it has changes its type: a sheet has one.
    run(&mut s, "title_block", json!({"sheet": sheet, "type": format!("{object}: A3")}));
    assert_eq!(s.model.title_block_on(sheet).map(|(i, _)| i), Some(id));
    assert_eq!(s.model.sheet_paper(sheet), Some(P2(420.0, 297.0)));
    // It can't be moved off the paper's origin, nor a second put beside it.
    let e = s.execute("move", &json!({"ids": [id], "by": [10, 0]})).unwrap_err();
    assert!(e.contains("title block"), "{e}");
    let e = s.execute("annotation", &json!({"object": object, "sheet": sheet, "at": [0, 0]})).unwrap_err();
    assert!(e.contains("title_block") || e.contains("title block"), "{e}");
    run(&mut s, "title_block", json!({"sheet": sheet, "type": "none"}));
    assert_eq!(placed(&s, sheet), None);
}

#[test]
fn project_parameters_for_sheets_and_title_blocks_are_lettered_by_the_labels_that_name_them() {
    let mut s = Session::new();
    // Made in the project first.
    run(&mut s, "parameter", json!({"name": "Drawn By", "kind": "text", "categories": ["sheet"]}));
    run(&mut s, "parameter", json!({"name": "Checked By", "kind": "text", "categories": ["titleblock"]}));
    run(&mut s, "parameter", json!({"name": "Contract", "kind": "text", "categories": ["project"]}));
    // The same in a title block, each in a label, with the sheet's number.
    let label = |at: f64, name: &str| json!({"text": {"at": [10, at], "height": 3, "value": "", "parts": [{"parameter": name}]}});
    run(
        &mut s,
        "object",
        json!({
            "name": "Office", "category": "title_block", "types": {"A3": {}},
            "parameters": [
                {"name": "Sheet Width", "kind": "length", "value": 420}, {"name": "Sheet Height", "kind": "length", "value": 297},
                {"name": "Drawn By", "kind": "text", "instance": true}, {"name": "Checked By", "kind": "text", "instance": true},
                {"name": "Contract", "kind": "text", "instance": true},
            ],
            "symbols": [label(10.0, "Drawn By"), label(20.0, "Checked By"), label(30.0, "Contract"), label(40.0, "Sheet Number")],
        }),
    );
    let sheet = run(&mut s, "sheet", json!({"number": "S-7", "title_block": "Office: A3"}))["id"].as_u64().unwrap();
    let tb = s.model.title_block_on(sheet).map(|(id, _)| id).unwrap();
    // Their values changed where each is: the sheet's, the title block's, the project's.
    run(&mut s, "modify", json!({"ids": [sheet], "params": {"Drawn By": "J. Santa"}}));
    run(&mut s, "modify", json!({"ids": [tb], "params": {"Checked By": "A. Bell"}}));
    run(&mut s, "project_info", json!({"params": {"Contract": "C-42"}}));
    let said = lettered(&s, sheet);
    for want in ["J. Santa", "A. Bell", "C-42", "S-7"] {
        assert!(said.iter().any(|t| t == want), "{want}: {said:?}");
    }
    // Changed again, the label follows.
    run(&mut s, "modify", json!({"ids": [sheet], "params": {"Drawn By": "K. Lee"}}));
    assert!(lettered(&s, sheet).iter().any(|t| t == "K. Lee"));
    // A title block's own parameter for sheets is the sheet's: its value isn't the title block's to set.
    let e = s.execute("modify", &json!({"ids": [tb], "params": {"Drawn By": "X"}})).unwrap_err();
    assert!(e.contains("sheet"), "{e}");
}

#[test]
fn sheet_subset_fields_follow_the_identifier_without_inserting_spaces() {
    let mut s = Session::new();
    run(&mut s, "browser_organization", json!({"mode":"folders"}));
    run(&mut s, "browser_folder", json!({"tree":"sheets","name":"Details"}));
    let folder = s.model.browser.sheets.folders[0].guid;
    run(&mut s, "layout_settings", json!({"folder":folder,"subset":{"custom_id":"D4"}}));
    run(&mut s, "browser_folder", json!({"tree":"sheets","name":"Joints","in":"Details"}));
    run(&mut s, "sheet", json!({"number":"Cover","title_block":"none"}));
    run(&mut s, "project_info", json!({"number":"Q17"}));
    run(
        &mut s,
        "object",
        json!({
            "name":"Issue", "category":"title_block", "types":{"A3":{}},
            "parameters":[
              {"name":"Sheet Width","kind":"length","value":420},
              {"name":"Sheet Height","kind":"length","value":297}
            ],
            "symbols":[{"text":{"at":[10,20],"height":3,"value":"{Project Number}/{Sheet Subset ID}"}},
                       {"text":{"at":[10,30],"height":3,"value":"{Sheet Subset}"}},
                       {"text":{"at":[10,40],"height":3,"value":format!("Pages {{Sheet Count in {folder}}}")}}]
        }),
    );
    let sheet = run(&mut s, "sheet", json!({"number":"S-1","subset":"Details","title_block":"Issue: A3"}))["id"].as_u64().unwrap();
    let says = |s: &Session, expected: &str| {
        let words = lettered(s, sheet);
        assert!(words.iter().any(|w| w == expected), "{words:?}");
        assert!(words.iter().any(|w| w == "Details"));
    };
    says(&s, "Q17/D4");
    assert!(lettered(&s, sheet).iter().any(|w| w == "Pages 1"));
    run(&mut s, "sheet", json!({"number":"S-2","subset":"Details/Joints","title_block":"none"}));
    assert!(lettered(&s, sheet).iter().any(|w| w == "Pages 2"));
    run(&mut s, "undo", json!({}));
    assert!(lettered(&s, sheet).iter().any(|w| w == "Pages 1"));
    run(&mut s, "layout_settings", json!({"folder":folder,"subset":{"custom_id":"X2"}}));
    says(&s, "Q17/X2");
    run(&mut s, "undo", json!({}));
    says(&s, "Q17/D4");
}

/// A sheet with the Default Title Block, to look at: run with `OPENARCHISTUDIO_SHEET_DUMP` a folder.
#[test]
fn a_sheet_with_the_default_title_block_to_look_at() {
    let Ok(folder) = std::env::var("OPENARCHISTUDIO_SHEET_DUMP") else { return };
    let mut s = Session::new();
    run(&mut s, "project_info", json!({"number": "2026-014", "client": "Ana Lima", "status": "Permit", "issue_date": "2026-11-09"}));
    run(&mut s, "wall", json!({"points": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "closed": true}));
    let sheet = run(&mut s, "sheet", json!({"number": "A101", "name": "Ground Floor"}))["id"].as_u64().unwrap();
    run(&mut s, "place", json!({"sheet": "A101", "view": "Level 1", "scale": 100}));
    let d = openarchistudio_core::sheet::draw(&s.model, sheet).unwrap();
    std::fs::write(std::path::Path::new(&folder).join("sheet.png"), openarchistudio_core::render::png(&d).unwrap()).unwrap();
}
