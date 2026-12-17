//! Title blocks on sheets in the desktop (stage 2 of `docs/titleblock-families-plan.md`): New Sheet asks which title block,
//! as Revit's does; the Title Block tool (TB) puts one on the open sheet, another or none; Properties picks it; and project
//! parameters for Sheets and Title Blocks, the same parameters in a title block family loaded from its file, take the values
//! typed in the sheet's Properties and the title block's, which its labels letter.
use super::*;

/// What the title block on sheet `sheet` letters, label by label.
fn lettered(h: &Harness<BimApp>, sheet: Id) -> Vec<String> {
    openarchistudio_core::object::title_block::lettered(&h.state().session.model, sheet).unwrap()
}

/// The title block on sheet `sheet`, `Family: Type`.
fn on(h: &Harness<BimApp>, sheet: Id) -> Option<String> {
    h.state().session.model.title_block_on(sheet).map(|(_, a)| format!("{}: {}", a.family, a.type_name))
}

#[test]
fn new_sheet_asks_which_title_block_and_the_title_block_tool_changes_it() {
    let mut h = app("sheet {\"size\": \"A1\"}");
    let first = ids(&h, "sheet")[0];
    // New Sheet: the project's title block types and None; None picked, the sheet has none.
    press(&mut h, "View");
    h.get_by_label("Sheet").scroll_to_me();
    h.run();
    press(&mut h, "Sheet");
    assert!(h.query_by_label("Default Title Block: A3").is_some() && h.query_by_label("Default Title Block: A1").is_some());
    h.get_by_label("None").scroll_to_me();
    h.run();
    press(&mut h, "None");
    press(&mut h, "OK");
    let sheets = ids(&h, "sheet");
    let made = *sheets.iter().find(|id| **id != first).unwrap();
    assert_eq!(on(&h, made), None);
    assert!(matches!(h.state().sheet, Sheet::Paper(id) if id == made), "the new sheet opens");
    // The Title Block tool on it: the A1 type picked.
    shortcut(&mut h, "TB");
    press(&mut h, "Default Title Block: A1");
    press(&mut h, "OK");
    assert_eq!(on(&h, made).as_deref(), Some("Default Title Block: A1"));
    assert_eq!(h.state().session.model.sheet_paper(made), Some(P2(841.0, 594.0)));
    // Selected, its Type Selector shows its family and swaps its type, as Revit's swaps A1 for A3.
    let tb = h.state().session.model.title_block_on(made).map(|(id, _)| id).unwrap();
    h.state_mut().selection = vec![tb];
    h.run();
    assert!(h.query_by_label("Title Blocks (1)").is_some(), "Properties' heading");
    press(&mut h, "Type Selector");
    press(&mut h, "Default Title Block: A3");
    assert_eq!(on(&h, made).as_deref(), Some("Default Title Block: A3"));
    assert_eq!(h.state().session.model.sheet_paper(made), Some(P2(420.0, 297.0)));
    h.state_mut().selection.clear();
    h.run();
    // And back to none, in Properties.
    choose(&mut h, "Title Block", "None");
    assert_eq!(on(&h, made), None);
}

#[test]
fn project_parameters_for_sheets_and_title_blocks_are_filled_in_properties_and_lettered_by_a_loaded_title_block() {
    // The parameters made in the project first, for Sheets, Title Blocks and the project's information.
    let mut h = app(r#"parameter {"name": "Drawn By", "kind": "text", "categories": ["sheet"]}
           parameter {"name": "Checked By", "kind": "text", "categories": ["titleblock"]}
           parameter {"name": "Contract", "kind": "text", "categories": ["project"]}"#);
    // The same in a title block family, each in a label, saved to its file.
    let mut maker = openarchistudio_core::engine::Session::new();
    let label = |at: f64, name: &str| json!({"text": {"at": [10, at], "height": 3, "value": "", "parts": [{"parameter": name}]}});
    maker
        .execute(
            "object",
            &json!({
                "name": "Office", "category": "title_block", "types": {"A3": {}},
                "parameters": [
                    {"name": "Sheet Width", "kind": "length", "value": 420}, {"name": "Sheet Height", "kind": "length", "value": 297},
                    {"name": "Drawn By", "kind": "text", "instance": true}, {"name": "Checked By", "kind": "text", "instance": true},
                    {"name": "Contract", "kind": "text", "instance": true},
                ],
                "symbols": [
                    {"line": [[5, 5], ["Sheet Width - 5", 5], ["Sheet Width - 5", "Sheet Height - 5"], [5, "Sheet Height - 5"], [5, 5]]},
                    label(10.0, "Drawn By"), label(20.0, "Checked By"), label(30.0, "Contract"), label(40.0, "Sheet Number"),
                ],
            }),
        )
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Office.oas");
    maker.execute("object_export", &json!({"objects": ["Office"], "path": path.to_string_lossy()})).unwrap();
    // Loaded into the project, and put on a new sheet.
    h.state_mut().load_family_file(&path);
    h.run();
    assert!(h.state().session.model.objects["Office"].is_title_block());
    press(&mut h, "View");
    h.get_by_label("Sheet").scroll_to_me();
    h.run();
    press(&mut h, "Sheet");
    h.get_by_label("Office: A3").scroll_to_me();
    h.run();
    press(&mut h, "Office: A3");
    press(&mut h, "OK");
    let sheet = ids(&h, "sheet")[0];
    assert_eq!(on(&h, sheet).as_deref(), Some("Office: A3"));
    // The sheet's Properties: its parameter for sheets, typed.
    type_into(&mut h, "Drawn By", "J. Santa");
    key(&mut h, Key::Enter);
    assert_eq!(h.state().session.model.sheet(sheet).unwrap().params.get("Drawn By"), Some(&json!("J. Santa")));
    // The title block selected: its parameter for title blocks, typed; the one for sheets isn't its own to type.
    let tb = h.state().session.model.title_block_on(sheet).map(|(id, _)| id).unwrap();
    h.state_mut().selection = vec![tb];
    h.run();
    // Properties names it a title block, not an annotation.
    assert!(h.query_by_label("Title Blocks (1)").is_some(), "Properties' heading");
    assert!(h.query_by_label("Annotations (1)").is_none());
    assert!(h.query_by_role_and_label(Role::TextInput, "Drawn By").is_none(), "the sheet's, set on the sheet");
    type_into(&mut h, "Checked By", "A. Bell");
    key(&mut h, Key::Enter);
    // The project's, in its information.
    h.state_mut().run("project_info", json!({"params": {"Contract": "C-42"}}));
    let said = lettered(&h, sheet);
    let number = &h.state().session.model.sheet(sheet).unwrap().number;
    assert!(!number.is_empty());
    for want in ["J. Santa", "A. Bell", "C-42", number.as_str()] {
        assert!(said.iter().any(|t| t == want), "{want}: {said:?}");
    }
    // Changed again on the sheet, the label follows.
    h.state_mut().selection.clear();
    h.run();
    type_into(&mut h, "Drawn By", "K. Lee");
    key(&mut h, Key::Enter);
    assert!(lettered(&h, sheet).iter().any(|t| t == "K. Lee"), "{:?}", lettered(&h, sheet));
}
