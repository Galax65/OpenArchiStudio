//! The Properties rows of an object document with no window (egui's `object_properties`, `object_formulas` and the rows of its connector,
//! symbol and nested tests): what each selection shows, what an edit of a row comes to, Associate Object Parameter, the browser's moves,
//! and that hostile text is refused with the draft left as it was.

use openarchistudio_core::engine::Session;
use openarchistudio_core::object::{ConnectorKind, Cuts, Domain, Flow, Load, REF_LEVEL};
use rune::TextEdit;

use super::*;
use crate::object::DocId;
use crate::object::select::How;

/// A project with a material, which the drafts take over.
fn project() -> Arc<Model> {
    let mut s = Session::new();
    s.execute("material", &json!({"name": "Oak", "color": "#c8a064"})).expect("a material");
    Arc::clone(&s.model)
}

fn doc(category: Category) -> ObjectDoc {
    ObjectDoc::blank(DocId(1), &project(), category, "Object 1").unwrap_or_else(|e| panic!("a blank {category:?} object: {e}"))
}

fn panel(d: &ObjectDoc) -> Panel {
    Panel::of(d, &project())
}

fn pick(d: &mut ObjectDoc, p: Picked) {
    d.selection.apply(&[p], How::Replace);
}

/// An edit of a row as the window does it: its patch, then one command on the draft.
fn edit(d: &mut ObjectDoc, field: Field, e: Edit) -> Result<(), String> {
    let made = patch(d, &project(), &field, e)?;
    d.edit(made).map(|_| ())
}

fn form(d: &ObjectDoc, i: usize) -> openarchistudio_core::object::Form {
    d.object_definition().and_then(|f| f.forms.get(i)).cloned().expect("a form")
}

fn keys(p: &Panel) -> Vec<&str> {
    p.groups.iter().map(|g| g.key.as_str()).collect()
}

fn shown<'a>(p: &'a Panel, key: &str) -> Option<&'a str> {
    p.row(key).map(|r| r.shown.as_str())
}

#[test]
fn nothing_selected_shows_the_objects_own_rows() {
    let d = doc(Category::Furniture);
    let p = panel(&d);
    assert_eq!(p.heading, "Object · Furniture");
    assert_eq!(keys(&p), ["Identity Data", "Other"]);
    assert_eq!(shown(&p, "name"), Some("Object 1"));
    assert!(matches!(p.row("name").map(|r| &r.editor), Some(Editor::Text(Field::Name))));
    for key in [
        "workplanebased",
        "alwaysvertical",
        "shared",
        "roompoint",
        "cutinviews",
        "bycategory",
        "omninumber",
        "omnititle",
        "defaultelevation",
    ] {
        assert!(p.row(key).is_some(), "{key}");
    }
    assert!(p.row("formto").is_none(), "only what is selected");
    assert!(p.row("cutwithvoids").is_none(), "the stored flag has no modelling action");
}

#[test]
fn the_name_typed_renames_the_object_and_undo_takes_it_back() {
    let mut d = doc(Category::Furniture);
    edit(&mut d, Field::Name, Edit::Text("  Table ")).expect("renamed");
    assert_eq!(d.name(), "Table");
    assert_eq!(shown(&panel(&d), "name"), Some("Table"));
    assert!(edit(&mut d, Field::Name, Edit::Text("   ")).is_err(), "an object needs a name");
    assert!(d.undo());
    assert_eq!(d.name(), "Object 1");
}

#[test]
fn an_option_is_one_options_patch_and_what_the_core_refuses_changes_nothing() {
    let mut d = doc(Category::Furniture);
    edit(&mut d, Field::Shared, Edit::Check(true)).expect("shared");
    assert!(d.object_definition().is_some_and(|f| f.shared));
    // By Category off: the object's own rule, as the category's has it now; on, the category's again.
    edit(&mut d, Field::ByCategory, Edit::Check(false)).expect("its own rule");
    assert_eq!(d.object_definition().and_then(|f| f.cut_in_views), Some(Category::Furniture.cut()));
    assert!(panel(&d).row("cutinviews").is_some_and(|r| matches!(r.editor, Editor::Check(..))), "now the object's own tick");
    edit(&mut d, Field::ByCategory, Edit::Check(true)).expect("the category's rule");
    assert_eq!(d.object_definition().and_then(|f| f.cut_in_views), None);
    // A Room Calculation Point: its three numbers, typed in the project's units.
    edit(&mut d, Field::RoomPoint, Edit::Check(true)).expect("a point");
    edit(&mut d, Field::Room(2), Edit::Text("450")).expect("its z");
    assert_eq!(
        d.object_definition().and_then(|f| f.room_calculation_point.clone()),
        Some([Expr::Number(0.0), Expr::Number(0.0), Expr::Number(450.0)])
    );
    edit(&mut d, Field::RoomPoint, Edit::Check(false)).expect("no point");
    assert!(d.object_definition().is_some_and(|f| f.room_calculation_point.is_none()));
    // An OmniClass number of digits and dots; what is not one the core refuses, and the draft stays.
    let before = d.object_definition().cloned();
    assert!(edit(&mut d, Field::OmniNumber, Edit::Text("abc")).is_err());
    assert_eq!(d.object_definition().cloned(), before);
    edit(&mut d, Field::OmniNumber, Edit::Text("23.30.20.17")).expect("a number");
    assert_eq!(d.object_definition().and_then(|f| f.omniclass.as_ref().map(|o| o.number.clone())).as_deref(), Some("23.30.20.17"));
    edit(&mut d, Field::DefaultElevation, Edit::Text("300")).expect("an elevation");
    assert_eq!(d.object_definition().map(|f| f.default_elevation), Some(300.0));
}

#[test]
fn a_door_cannot_be_made_work_plane_based_from_the_palette() {
    let d = doc(Category::Door);
    let p = panel(&d);
    assert_eq!(p.row("workplanebased").map(|r| &r.editor), Some(&Editor::Read), "a door stands in its wall");
}

#[test]
fn a_form_selected_shows_its_own_rows_and_a_formula_shows_what_it_comes_to() {
    let mut d = doc(Category::Furniture);
    pick(&mut d, Picked::Form(0));
    let p = panel(&d);
    assert_eq!(p.heading, "Extrusion");
    assert_eq!(keys(&p), ["Constraints", "Graphics", "Materials and Finishes", "Identity Data"]);
    // End is the parameter Height's: it shows what that comes to and takes no typing, with its "=" lit.
    let end = p.row("formto").expect("Extrusion End");
    assert_eq!((end.shown.as_str(), &end.editor), ("750", &Editor::Read));
    assert!(end.tie.as_ref().is_some_and(|t| t.bound && t.holds == Holds::Length));
    assert_eq!(shown(&p, "formfrom"), Some("0"));
    assert_eq!(shown(&p, "work-plane"), Some("Level : Ref. Level"));
    for key in ["formvisible", "formmaterial", "formsolid", "formdepth"] {
        assert!(p.row(key).is_some(), "{key}");
    }
    assert!(p.row("formcuts").is_none(), "a furniture form is no door's void");
    assert!(p.row("name").is_none(), "only what is selected");
}

#[test]
fn a_sweeps_rows_name_its_path_and_profile_and_it_has_no_ends_of_its_own() {
    let mut d = doc(Category::Generic);
    d.edit(json!({"forms": [{
        "sketch": [{"start": [0, 0], "end": [1000, 0]}, {"start": [1000, 0], "end": [1000, 800]}],
        "sweep": {"profile": [{"start": [-50, 0], "end": [50, 0]}, {"start": [50, 0], "end": [50, 80]},
                              {"start": [50, 80], "end": [-50, 80]}, {"start": [-50, 80], "end": [-50, 0]}]}}]}))
        .expect("a sweep");
    pick(&mut d, Picked::Form(0));
    let p = panel(&d);
    assert_eq!(p.heading, "Sweep");
    assert_eq!(shown(&p, "path"), Some("Sketch, 2 lines and arcs"));
    assert_eq!(shown(&p, "profile"), Some("Sketch, 4 lines and arcs"));
    assert!(p.row("formto").is_none() && p.row("formfrom").is_none() && p.row("formdepth").is_none(), "a sweep has no ends of its own");
    assert_eq!(crate::object::ribbon::context(&d), Some("Modify | Sweep"));
}

#[test]
fn a_number_typed_into_a_form_is_one_form_patch_and_depth_moves_the_end() {
    let mut d = doc(Category::Furniture);
    pick(&mut d, Picked::Form(0));
    // Numbers of its own: an extrusion from 100 to 500.
    let g = form(&d, 0).guid;
    d.edit(json!({"form": {"guid": g, "from": 100, "to": 500}})).expect("numbers");
    let p = panel(&d);
    assert!(matches!(p.row("formto").map(|r| &r.editor), Some(Editor::Text(Field::FormTo))));
    assert_eq!(shown(&p, "formdepth"), Some("400"));
    edit(&mut d, Field::FormTo, Edit::Text("600")).expect("an end");
    assert_eq!(form(&d, 0).to, Expr::Number(600.0));
    edit(&mut d, Field::FormDepth, Edit::Text("250")).expect("a depth");
    let f = form(&d, 0);
    assert_eq!((f.from, f.to), (Expr::Number(100.0), Expr::Number(350.0)));
    // Hostile text is refused with its reason, and nothing changes.
    let before = d.object_definition().cloned();
    for bad in ["", "abc", "NaN", "inf", "1e999", "1e12"] {
        assert!(edit(&mut d, Field::FormTo, Edit::Text(bad)).is_err(), "{bad:?}");
        assert!(edit(&mut d, Field::FormDepth, Edit::Text(bad)).is_err(), "{bad:?}");
    }
    assert_eq!(d.object_definition().cloned(), before);
}

#[test]
fn an_extrusion_can_switch_between_a_sheet_and_a_solid() {
    let mut d = doc(Category::Furniture);
    pick(&mut d, Picked::Form(0));
    let g = form(&d, 0).guid;
    d.edit(json!({"form": {"guid": g, "from": 100, "to": 110}})).expect("numbers");
    edit(&mut d, Field::FormAllowSurface, Edit::Check(true)).expect("allow a sheet");
    edit(&mut d, Field::FormDepth, Edit::Text("0")).expect("sheet");
    assert!(form(&d, 0).allow_surface);
    assert_eq!(shown(&panel(&d), "formdepth"), Some("0"));
    edit(&mut d, Field::FormDepth, Edit::Text("10")).expect("solid");
    edit(&mut d, Field::FormSolid, Edit::Choice(1)).expect("void");
    assert!(!form(&d, 0).allow_surface);
    assert_eq!(form(&d, 0).guid, g);
}

#[test]
fn a_visible_tick_is_none_when_shown_and_zero_when_hidden_and_tied_it_shows_the_value() {
    let mut d = doc(Category::Furniture);
    pick(&mut d, Picked::Form(0));
    edit(&mut d, Field::FormVisible, Edit::Check(false)).expect("hidden");
    assert_eq!(form(&d, 0).visible, Some(Expr::Number(0.0)));
    assert!(matches!(panel(&d).row("formvisible").map(|r| &r.editor), Some(Editor::Check(Field::FormVisible, false))));
    edit(&mut d, Field::FormVisible, Edit::Check(true)).expect("shown");
    assert_eq!(form(&d, 0).visible, None);
    // Tied to a yes/no parameter, the tick is read only and shows what the type previewed comes to.
    d.edit(json!({"parameter": {"name": "Show", "kind": "yesno", "value": 0}})).expect("a parameter");
    let g = form(&d, 0).guid;
    d.edit(json!({"form": {"guid": g, "visible": "Show"}})).expect("tied");
    let row = panel(&d).row("formvisible").cloned().expect("the row");
    assert_eq!(row.editor, Editor::Read);
    assert_eq!(row.shown, "No (Show)");
    assert!(row.tie.is_some_and(|t| t.bound));
}

#[test]
fn solid_and_void_and_what_a_doors_void_cuts() {
    let mut d = doc(Category::Door);
    pick(&mut d, Picked::Form(0));
    assert!(panel(&d).row("formcuts").is_none(), "a solid cuts nothing");
    edit(&mut d, Field::FormSolid, Edit::Choice(1)).expect("a void");
    assert!(form(&d, 0).void);
    let p = panel(&d);
    assert_eq!(p.heading, "Extrusion (void)");
    assert_eq!(shown(&p, "formsolid"), Some("Void"));
    assert_eq!(shown(&p, "formcuts"), Some("Forms and Host"));
    edit(&mut d, Field::FormCuts, Edit::Choice(2)).expect("the forms alone");
    assert_eq!(form(&d, 0).cuts, Some(Cuts::Forms));
    edit(&mut d, Field::FormCuts, Edit::Choice(0)).expect("both");
    assert_eq!(form(&d, 0).cuts, None);
    assert!(edit(&mut d, Field::FormCuts, Edit::Choice(9)).is_err());
    edit(&mut d, Field::FormSolid, Edit::Choice(0)).expect("a solid again");
    assert!(!form(&d, 0).void);
}

#[test]
fn a_material_is_picked_from_the_projects_and_a_tie_to_a_material_parameter_shows_its_value() {
    let mut d = doc(Category::Furniture);
    pick(&mut d, Picked::Form(0));
    let p = panel(&d);
    // The project starts with its own materials, so Oak is not at a fixed place in the sorted list.
    let oak = match p.row("formmaterial").map(|r| &r.editor) {
        Some(Editor::Choice(Field::FormMaterial, Some(0), options)) => options.iter().position(|o| o == "Oak"),
        _ => None,
    }
    .expect("Oak among the options");
    edit(&mut d, Field::FormMaterial, Edit::Choice(oak)).expect("picked");
    assert_eq!(form(&d, 0).material, "Oak");
    assert!(edit(&mut d, Field::FormMaterial, Edit::Choice(1000)).is_err());
    d.edit(json!({"parameter": {"name": "Top", "kind": "material", "value": "Oak"}})).expect("a parameter");
    let open = |d: &ObjectDoc| {
        let tie = Tie { field: Field::FormMaterial, holds: Holds::Material, bound: false };
        let object = d.object_definition().expect("the object");
        Associating::open(&Ctx::new(d, object, &project()), d.selection.only().expect("one"), &tie, "Material")
    };
    let mut a = open(&d);
    a.chosen = Some("Top".to_string());
    let made = associate::ok(&d, &project(), &a).expect("a patch");
    d.edit(made).expect("tied");
    assert_eq!(form(&d, 0).material, "Top");
    let row = panel(&d).row("formmaterial").cloned().expect("the row");
    assert_eq!((row.shown.as_str(), &row.editor), ("Oak", &Editor::Read));
    assert!(row.tie.is_some_and(|t| t.bound));
    // Untied, it keeps what it came to.
    let mut a = open(&d);
    assert_eq!(a.chosen.as_deref(), Some("Top"));
    a.chosen = None;
    d.edit(associate::ok(&d, &project(), &a).expect("a patch")).expect("untied");
    assert_eq!(form(&d, 0).material, "Oak");
}

#[test]
fn equals_ties_a_row_to_a_parameter_and_a_new_parameter_and_the_tie_are_one_step() {
    let mut d = doc(Category::Furniture);
    pick(&mut d, Picked::Form(0));
    let open = |d: &ObjectDoc| {
        let tie = Tie { field: Field::FormTo, holds: Holds::Length, bound: false };
        let object = d.object_definition().expect("the object");
        Associating::open(&Ctx::new(d, object, &project()), d.selection.only().expect("one"), &tie, "Extrusion End")
    };
    // End is tied to Height already: that one is chosen, and the list holds the object's lengths.
    let a = open(&d);
    assert_eq!(a.chosen.as_deref(), Some("Height"));
    assert_eq!(associate::choices(d.object_definition().expect("the object"), Holds::Length), ["Width", "Depth", "Height"]);
    // <None>: untied, it keeps what it came to.
    let mut a = open(&d);
    a.chosen = None;
    d.edit(associate::ok(&d, &project(), &a).expect("a patch")).expect("untied");
    assert_eq!(form(&d, 0).to, Expr::Number(750.0));
    assert!(panel(&d).row("formto").is_some_and(|r| matches!(r.editor, Editor::Text(_))), "a number again, typed");
    // Tied again, to another length.
    let mut a = open(&d);
    assert_eq!(a.chosen, None);
    a.chosen = Some("Depth".to_string());
    d.edit(associate::ok(&d, &project(), &a).expect("a patch")).expect("tied");
    assert_eq!(form(&d, 0).to, Expr::Formula("Depth".to_string()));
    // New Parameter: added in the same command as the tie, so one Undo takes both back.
    let mut a = open(&d);
    a.new = Some(true);
    a.name = TextEdit::new("Lift");
    d.edit(associate::ok(&d, &project(), &a).expect("a patch")).expect("a new parameter");
    let object = d.object_definition().expect("the object");
    assert!(object.parameters.iter().any(|p| p.name == "Lift" && p.instance && p.kind == Holds::Length));
    assert_eq!(form(&d, 0).to, Expr::Formula("Lift".to_string()));
    assert!(d.undo());
    assert!(!d.object_definition().is_some_and(|f| f.parameters.iter().any(|p| p.name == "Lift")), "the parameter went with the tie");
    assert_eq!(form(&d, 0).to, Expr::Formula("Depth".to_string()));
    // A name the object has, or one no formula can say, or none, is refused.
    for bad in ["Width", "", "2 x"] {
        let mut a = open(&d);
        a.new = Some(false);
        a.name = TextEdit::new(bad);
        assert!(associate::ok(&d, &project(), &a).is_err(), "{bad:?}");
    }
}

#[test]
fn part_solid_text_rune_updates_the_form_in_place_with_undo_and_redo() {
    let mut d = doc(Category::Furniture);
    d.edit(json!({
        "text_types":{"Title":{"font":"IBM Plex Sans","size":3}},
        "forms":[{"to":2,"transforms":[{"move":[12,34,56]}],"inscription":{"at":[0,0],"height":10,
            "text_type":"Title","size_mode":"model","value":"ABCD BC","runs":[{"from":5,"to":7,"bold":true}]}}]
    }))
    .expect("a model inscription");
    pick(&mut d, Picked::Form(0));
    let before = form(&d, 0);
    assert_eq!(shown(&panel(&d), "formtext"), Some("ABCD BC"));
    edit(&mut d, Field::FormText, Edit::Text("A BC")).expect("shorter text");
    let after = form(&d, 0);
    let text = after.inscription.as_deref().unwrap();
    assert_eq!(text.value, "A BC");
    assert_eq!((text.runs[0].from, text.runs[0].to, text.runs[0].bold), (2, 4, Some(true)));
    assert_eq!(after.guid, before.guid);
    assert_eq!(after.transforms, before.transforms);
    assert!(d.undo());
    assert_eq!(form(&d, 0), before);
    assert!(d.redo());
    assert_eq!(form(&d, 0), after);
    pick(&mut d, Picked::Form(0));
    edit(&mut d, Field::FormTextHeight, Edit::Text("35")).expect("height");
    edit(&mut d, Field::FormTextRotation, Edit::Text("45")).expect("angle");
    edit(&mut d, Field::FormDepth, Edit::Text("4")).expect("depth");
    let body = form(&d, 0);
    let label = body.inscription.unwrap();
    assert_eq!(label.height, Expr::Number(35.));
    assert_eq!(label.angle, Some(Expr::Number(45.)));
    assert_eq!(body.to, Expr::Number(4.));
    assert!(d.edit_sketch(0).is_err());
}

#[test]
fn plan_text_editor_moves_formatting_with_the_letters() {
    let mut d = doc(Category::Furniture);
    d.edit(json!({
        "text_types":{"Title":{"font":"Arial","size":2.5}},
        "symbols":[{"text":{"at":[40,60],"height":80,"size_mode":"model","text_type":"Title","angle":30,
            "value":"Дверь БВ","runs":[{"from":6,"to":8,"bold":true}]}}]
    }))
    .expect("a styled label");
    pick(&mut d, Picked::Symbol(0));
    edit(&mut d, Field::SymbolText, Edit::Text("А БВ")).expect("a shorter caption");
    let label = d.object_definition().and_then(|f| f.symbols[0].text.clone()).expect("the label");
    assert_eq!(label.value, "А БВ");
    assert_eq!((label.runs[0].from, label.runs[0].to, label.runs[0].bold), (2, 4, Some(true)));
    assert_eq!(label.angle, Some(Expr::Number(30.)));
    assert!(d.undo());
    assert_eq!(d.object_definition().unwrap().symbols[0].text.as_ref().unwrap().value, "Дверь БВ");
    assert!(d.redo());
    pick(&mut d, Picked::Symbol(0));
    edit(&mut d, Field::SymbolRotation, Edit::Text("45")).expect("turn");
    edit(&mut d, Field::SymbolSize, Edit::Choice(1)).expect("paper size");
    edit(&mut d, Field::SymbolVAlign, Edit::Choice(2)).expect("bottom");
    let label = d.object_definition().and_then(|f| f.symbols[0].text.clone()).expect("the label");
    assert_eq!(label.size, openarchistudio_core::object::LabelSize::Paper);
    assert_eq!(label.valign, openarchistudio_core::object::VAlign::Bottom);
    assert_eq!(label.angle, Some(Expr::Number(45.)));
    assert_eq!((label.runs[0].from, label.runs[0].to), (2, 4));
}

#[test]
fn a_symbols_rows_are_its_numbers_and_one_symbol_patch_changes_them() {
    let mut d = doc(Category::Furniture);
    d.edit(json!({"symbols": [
        {"line": [[0, 0], [0, 900]]},
        {"arc": {"centre": [0, 0], "radius": 900, "from": 0, "to": 90}},
        {"text": {"at": [0, 0], "height": 100, "value": "A"}},
        {"dot": {"centre": [0, 0], "radius": 20}}]}))
        .expect("four symbols");
    // A line: its points in one box.
    pick(&mut d, Picked::Symbol(0));
    let p = panel(&d);
    assert_eq!(p.heading, "1. Symbolic Line");
    assert_eq!(shown(&p, "symbolpoints"), Some("0, 0; 0, 900"));
    edit(&mut d, Field::SymbolPoints, Edit::Text("0, 0; 100, 100\n200, 0")).expect("points");
    assert_eq!(d.object_definition().map(|f| f.symbols[0].line.len()), Some(3));
    assert!(edit(&mut d, Field::SymbolPoints, Edit::Text("0, 0; 1")).is_err(), "each corner is x, y");
    // An arc: its centre, radius and angles.
    pick(&mut d, Picked::Symbol(1));
    let p = panel(&d);
    assert_eq!(p.heading, "2. Symbolic Arc");
    for field in [Field::SymbolCentre(0), Field::SymbolCentre(1), Field::SymbolRadius, Field::SymbolFrom, Field::SymbolTo] {
        assert!(p.row(&field.key()).is_some_and(|r| r.tie.is_some()), "{field:?} has its =");
    }
    edit(&mut d, Field::SymbolFrom, Edit::Text("30")).expect("from");
    edit(&mut d, Field::SymbolRadius, Edit::Text("1000")).expect("radius");
    edit(&mut d, Field::SymbolCentre(1), Edit::Text("5")).expect("centre y");
    let arc = d.object_definition().and_then(|f| f.symbols[1].arc.clone()).expect("the arc");
    assert_eq!((arc.from, arc.radius, arc.centre), (Expr::Number(30.0), Expr::Number(1000.0), [Expr::Number(0.0), Expr::Number(5.0)]));
    // A label: its text and where it starts.
    pick(&mut d, Picked::Symbol(2));
    edit(&mut d, Field::SymbolText, Edit::Text("D1")).expect("text");
    edit(&mut d, Field::SymbolAlign, Edit::Choice(1)).expect("centred");
    let label = d.object_definition().and_then(|f| f.symbols[2].text.clone()).expect("the label");
    assert_eq!((label.value.as_str(), label.align), ("D1", openarchistudio_core::object::Align::Center));
    // A dot, and its Visible.
    pick(&mut d, Picked::Symbol(3));
    edit(&mut d, Field::SymbolRadius, Edit::Text("30")).expect("a radius");
    assert_eq!(d.object_definition().and_then(|f| f.symbols[3].dot.clone()).map(|c| c.radius), Some(Expr::Number(30.0)));
    edit(&mut d, Field::SymbolVisible, Edit::Check(false)).expect("hidden");
    assert_eq!(d.object_definition().and_then(|f| f.symbols[3].visible.clone()), Some(Expr::Number(0.0)));
    for bad in ["", "NaN", "1e999"] {
        assert!(edit(&mut d, Field::SymbolRadius, Edit::Text(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn plan_order_editing_a_symbol_keeps_its_formula_and_can_reset_it() {
    let mut d = doc(Category::Furniture);
    d.edit(json!({"symbols":[{"line":[[0,0],[0,900]]}]})).expect("a line");
    pick(&mut d, Picked::Symbol(0));
    edit(&mut d, Field::SymbolOrder, Edit::Text("10 + 20")).expect("a formula");
    assert_eq!(shown(&panel(&d), "symbolorder"), Some("10 + 20"));
    edit(&mut d, Field::SymbolPoints, Edit::Text("0, 0; 100, 100")).expect("new points");
    let order = |d: &ObjectDoc| d.object_definition().and_then(|f| f.symbols[0].order.clone());
    assert_eq!(order(&d), Some(Expr::Formula("10 + 20".into())));
    edit(&mut d, Field::SymbolOrder, Edit::Text("40")).expect("a number");
    assert_eq!(order(&d), Some(Expr::Number(40.)));
    edit(&mut d, Field::SymbolOrder, Edit::Text("")).expect("ordinary order");
    assert_eq!(order(&d), None);
}

#[test]
fn a_doors_symbol_may_be_drawn_in_a_subcategory() {
    let mut d = doc(Category::Door);
    d.edit(json!({"symbols": [{"line": [[0, 0], [0, 900]]}]})).expect("a symbol");
    pick(&mut d, Picked::Symbol(0));
    let Some(sub) = openarchistudio_core::graphics::subcategories(Category::Door.graphics_category()).next().map(|s| s.name) else {
        return;
    };
    assert!(panel(&d).row("symbolsub").is_some());
    edit(&mut d, Field::SymbolSub, Edit::Choice(1)).expect("a subcategory");
    assert_eq!(d.object_definition().and_then(|f| f.symbols[0].subcategory.clone()).as_deref(), Some(sub));
    edit(&mut d, Field::SymbolSub, Edit::Choice(0)).expect("none");
    assert_eq!(d.object_definition().and_then(|f| f.symbols[0].subcategory.clone()), None);
}

#[test]
fn a_reference_plane_has_a_name_and_may_define_the_origin_and_a_datum_is_pinned() {
    let mut d = doc(Category::Furniture);
    d.edit(json!({"ref_planes": [{"name": "Left", "start": [-500, -2000, 0], "end": [-500, 2000, 0], "up": [0, 0, 1]}]})).expect("a plane");
    let g = d.object_definition().and_then(|f| f.planes.last().map(|p| p.guid)).expect("the plane");
    pick(&mut d, Picked::Plane(g));
    let p = panel(&d);
    assert_eq!((p.heading.as_str(), shown(&p, "planename")), ("Reference Plane", Some("Left")));
    assert!(matches!(p.row("definesorigin").map(|r| &r.editor), Some(Editor::Check(Field::DefinesOrigin, false))));
    edit(&mut d, Field::PlaneName, Edit::Text("Jamb")).expect("a name");
    assert_eq!(d.object_definition().and_then(|f| f.planes.last().map(|p| p.name.clone())).as_deref(), Some("Jamb"));
    edit(&mut d, Field::DefinesOrigin, Edit::Check(true)).expect("the origin");
    assert!(d.object_definition().and_then(|f| f.planes.last().map(|p| p.defines_origin)).unwrap_or(false));
    // A datum shows its name and takes no edit.
    pick(&mut d, Picked::Plane(REF_LEVEL));
    let p = panel(&d);
    assert_eq!(p.row("planename").map(|r| &r.editor), Some(&Editor::Read));
    assert!(edit(&mut d, Field::PlaneName, Edit::Text("x")).is_err());
}

#[test]
fn a_connectors_rows_are_what_it_carries_where_it_is_and_what_it_draws() {
    let mut d = doc(Category::Plumbing);
    d.edit(json!({"connectors": [{"kind": "pipe", "domain": "cold", "at": [0, 0, 0], "direction": [0, 0, -1], "size": 15}]}))
        .expect("a pipe connector");
    pick(&mut d, Picked::Connector(0));
    let p = panel(&d);
    assert_eq!(p.heading, "Pipe Connector");
    assert_eq!(keys(&p), ["Identity Data", "Mechanical", "Constraints"]);
    assert_eq!(shown(&p, "connectorsize"), Some("15"));
    edit(&mut d, Field::ConnectorSize, Edit::Text("50")).expect("a size");
    edit(&mut d, Field::ConnectorDomain, Edit::Choice(3)).expect("waste");
    edit(&mut d, Field::ConnectorFlow, Edit::Choice(1)).expect("out");
    edit(&mut d, Field::ConnectorAt(2), Edit::Text("400")).expect("a height");
    edit(&mut d, Field::ConnectorName, Edit::Text(" Waste ")).expect("a name");
    let c = d.object_definition().and_then(|f| f.connectors.first().cloned()).expect("the connector");
    assert_eq!((c.kind, c.domain, c.flow, c.name.as_str()), (ConnectorKind::Pipe, Some(Domain::Waste), Flow::Out, "Waste"));
    assert_eq!((c.size, c.at.map(|p| p[2].clone())), (Some(Expr::Number(50.0)), Some(Expr::Number(400.0))));
    // The browser names it by what it is.
    let line = browser::lists(d.object_definition().expect("the object")).connectors.remove(0).label;
    assert!(line.starts_with("1. Waste · pipe · waste · out"), "{line}");
    assert!(edit(&mut d, Field::ConnectorSize, Edit::Text("1e999")).is_err());
}

#[test]
fn an_electrical_connector_has_poles_voltage_and_load() {
    let mut d = doc(Category::Outlet);
    d.edit(json!({"connectors": [{"kind": "power", "system": "power-balanced", "voltage": 220, "load_va": 1200}]})).expect("a device");
    pick(&mut d, Picked::Connector(0));
    let p = panel(&d);
    assert_eq!(keys(&p), ["Identity Data", "System", "Constraints", "Electrical"]);
    assert_eq!(shown(&p, "connectorload"), Some("1200"));
    edit(&mut d, Field::ConnectorLoad, Edit::Text("1500")).expect("a load");
    edit(&mut d, Field::ConnectorVoltage, Edit::Text("127")).expect("a voltage");
    edit(&mut d, Field::ConnectorPoles, Edit::Choice(1)).expect("two poles");
    edit(&mut d, Field::ConnectorClass, Edit::Text("lighting")).expect("a class");
    let c = d.object_definition().and_then(|f| f.connectors.first().cloned()).expect("the connector");
    assert_eq!(
        (c.load_va, c.voltage, c.poles, c.classification.as_str()),
        (Load::One(Expr::Number(1500.0)), Expr::Number(127.0), 2, "lighting")
    );
    assert!(edit(&mut d, Field::ConnectorPoles, Edit::Choice(3)).is_err());
}

#[test]
fn a_nested_instance_has_its_place_and_its_objects_parameters() {
    let mut d = doc(Category::Furniture);
    let leg = doc(Category::Furniture).definition().expect("a definition");
    d.edit(json!({"nest": {"definition": leg, "name": "Leg"}})).expect("a nested object");
    d.edit(json!({"nested_instance": {"object": "Leg", "variant": "1000 x 600"}})).expect("an instance");
    pick(&mut d, Picked::Nested(0));
    let p = panel(&d);
    assert_eq!(p.heading, "Leg : 1000 x 600");
    assert_eq!(keys(&p)[..2], ["Constraints", "Graphics"]);
    let width = Field::NestedParam("Width".to_string());
    assert!(p.row(&width.key()).is_some(), "its object's own Width");
    edit(&mut d, Field::NestedX, Edit::Text("100")).expect("x");
    edit(&mut d, Field::NestedAngle, Edit::Text("45")).expect("an angle");
    edit(&mut d, width.clone(), Edit::Text("800")).expect("a parameter");
    edit(&mut d, Field::NestedVisible, Edit::Check(false)).expect("hidden");
    let inst = d.object_definition().and_then(|f| f.nested_instances.first().cloned()).expect("the instance");
    assert_eq!(
        (inst.at[0].clone(), inst.angle.clone(), inst.visible.clone()),
        (Expr::Number(100.0), Expr::Number(45.0), Some(Expr::Number(0.0)))
    );
    assert_eq!(inst.params.get("Width"), Some(&Expr::Number(800.0)));
    // X tied to one of the host's lengths.
    let tie = Tie { field: Field::NestedX, holds: Holds::Length, bound: false };
    let object = d.object_definition().expect("the object");
    let mut a = Associating::open(&Ctx::new(&d, object, &project()), d.selection.only().expect("one"), &tie, "X");
    a.chosen = Some("Width".to_string());
    d.edit(associate::ok(&d, &project(), &a).expect("a patch")).expect("tied");
    assert_eq!(
        d.object_definition().and_then(|f| f.nested_instances.first().map(|n| n.at[0].clone())),
        Some(Expr::Formula("Width".to_string()))
    );
    assert!(panel(&d).row("nestedx").is_some_and(|r| r.tie.as_ref().is_some_and(|t| t.bound) && r.editor == Editor::Read));
}

#[test]
fn several_selected_show_only_how_many() {
    let mut d = doc(Category::Door);
    d.selection.apply(&[Picked::Form(0), Picked::Form(1)], How::Replace);
    let p = panel(&d);
    assert_eq!(p.heading, "Multi-Select (2)");
    assert!(p.groups.is_empty());
}

#[test]
fn the_browser_lists_the_parts_as_properties_name_them() {
    let mut d = doc(Category::Door);
    d.edit(json!({"symbols": [{"dot": {"centre": [0, 0], "radius": 20}}]})).expect("a symbol");
    let g = form(&d, 1).guid;
    d.edit(json!({"form": {"guid": g, "void": true}})).expect("a void");
    let lists = browser::lists(d.object_definition().expect("the object"));
    let labels = |entries: &[browser::Entry]| entries.iter().map(|e| e.label.clone()).collect::<Vec<_>>();
    assert_eq!(labels(&lists.forms), ["1. Extrusion", "2. Extrusion (void)", "3. Extrusion"]);
    assert_eq!(labels(&lists.symbols), ["1. Dot"]);
    assert_eq!(lists.forms[2].picked, Picked::Form(2));
}

#[test]
fn moving_a_form_keeps_every_guid_with_its_form_and_the_selection_follows() {
    let mut d = doc(Category::Door);
    let guids = |d: &ObjectDoc| d.object_definition().map(|f| f.forms.iter().map(|x| x.guid).collect::<Vec<_>>()).unwrap_or_default();
    let ids = |d: &ObjectDoc| d.object_definition().map(|f| f.forms.iter().map(|x| x.id).collect::<Vec<_>>()).unwrap_or_default();
    let (before, before_ids) = (guids(&d), ids(&d));
    assert_eq!(before.len(), 3);
    let sketch = |d: &ObjectDoc, i: usize| form(d, i).sketch;
    let (first, second) = (sketch(&d, 0), sketch(&d, 1));
    pick(&mut d, Picked::Form(0));
    // Move Down: the first goes second, and what is whole in it goes with it, its GUID and id included.
    assert_eq!(browser::move_form(&mut d, 0, 1), Ok(true));
    assert_eq!(guids(&d), [before[1], before[0], before[2]]);
    assert_eq!(ids(&d), [before_ids[1], before_ids[0], before_ids[2]]);
    assert_eq!((sketch(&d, 0), sketch(&d, 1)), (second.clone(), first.clone()), "the forms moved, not their contents");
    assert_eq!(d.selection.only(), Some(Picked::Form(1)), "the selection follows the form");
    // Move Up, and it is back.
    assert_eq!(browser::move_form(&mut d, 1, -1), Ok(true));
    assert_eq!(guids(&d), before);
    assert_eq!(d.selection.only(), Some(Picked::Form(0)));
    // No place to go: nothing happens, and no step is made.
    assert_eq!(browser::move_form(&mut d, 0, -1), Ok(false));
    assert_eq!(browser::move_form(&mut d, 2, 1), Ok(false));
    assert_eq!(browser::move_form(&mut d, 7, 1), Ok(false));
    // One undo for each move.
    assert!(d.undo() && d.undo());
    assert_eq!(guids(&d), before);
    assert!(!d.undo(), "two moves, two steps");
}

#[test]
fn the_browser_deletes_a_form_a_symbol_and_a_connector_and_the_selection_follows() {
    let mut d = doc(Category::Plumbing);
    d.edit(json!({"symbols": [{"dot": {"centre": [0, 0], "radius": 20}}]})).expect("a symbol");
    d.edit(json!({"connectors": [{"kind": "pipe", "domain": "cold", "at": [0, 0, 0], "direction": [0, 0, -1], "size": 15}]}))
        .expect("a connector");
    d.edit(json!({"forms": [
        {"profile": [[0, 0], [100, 0], [100, 100], [0, 100]], "from": 0, "to": 100},
        {"profile": [[0, 0], [50, 0], [50, 50], [0, 50]], "from": 0, "to": 50}]}))
        .expect("two forms");
    pick(&mut d, Picked::Form(1));
    assert_eq!(browser::delete(&mut d, Picked::Form(0)), Ok(true));
    assert_eq!(d.object_definition().map(|f| f.forms.len()), Some(1));
    assert_eq!(d.selection.only(), Some(Picked::Form(0)), "what is selected after it moves up");
    assert_eq!(browser::delete(&mut d, Picked::Symbol(0)), Ok(true));
    assert_eq!(browser::delete(&mut d, Picked::Connector(0)), Ok(true));
    let f = d.object_definition().expect("the object");
    assert!((f.symbols.len(), f.connectors.len()) == (0, 0));
    assert_eq!(browser::delete(&mut d, Picked::Connector(0)), Ok(false), "nothing there");
    assert_eq!(browser::delete(&mut d, Picked::Plane(REF_LEVEL)), Ok(false), "the browser lists no planes");
}

#[test]
fn the_panel_is_made_again_only_when_something_changed_and_a_typed_box_survives_it() {
    let mut d = doc(Category::Furniture);
    let project = project();
    assert!(Props::sync(&mut d, &project), "the first time");
    assert!(!Props::sync(&mut d, &project), "nothing changed");
    assert_eq!(d.props.panel.heading, "Object · Furniture");
    let name = d.props.field("name").expect("the name's box");
    d.props.fields[name].edit = TextEdit::new("Tab");
    // Another row changes: the panel is made again, and what was typed in the name's box stays.
    edit(&mut d, Field::Shared, Edit::Check(true)).expect("shared");
    assert!(Props::sync(&mut d, &project));
    let name = d.props.field("name").expect("the name's box");
    assert_eq!(d.props.fields[name].edit.text, "Tab");
    // The row it was typed for changes: the box starts over from what the row now shows.
    edit(&mut d, Field::Name, Edit::Text("Table")).expect("renamed");
    assert!(Props::sync(&mut d, &project));
    let name = d.props.field("name").expect("the name's box");
    assert_eq!(d.props.fields[name].edit.text, "Table");
    // A selection makes it again, and a list that was open closes.
    d.props.open = Some("formmaterial".to_string());
    pick(&mut d, Picked::Form(0));
    assert!(Props::sync(&mut d, &project));
    assert_eq!(d.props.panel.heading, "Extrusion");
    assert_eq!(d.props.open, None);
    assert!(d.props.field("name").is_none(), "no box for a row that is not there");
}

#[test]
fn text_in_every_kind_of_box_is_refused_or_taken_and_never_breaks_the_draft() {
    let long = "x".repeat(100_000);
    let hostile: [&str; 11] = ["", " ", "NaN", "inf", "-inf", "1e999", "1e12", "💥", "((((", "1,2,3", long.as_str()];
    let mut d = doc(Category::Plumbing);
    d.edit(json!({"symbols": [{"dot": {"centre": [0, 0], "radius": 20}}, {"line": [[0, 0], [0, 900]]}, {"text": {"at": [0, 0], "height": 100, "value": "A"}}]}))
        .expect("symbols");
    d.edit(json!({"connectors": [{"kind": "pipe", "domain": "cold", "at": [0, 0, 0], "direction": [0, 0, -1], "size": 15}]}))
        .expect("a connector");
    let cases: [(Picked, Vec<Field>); 4] = [
        (Picked::Form(0), vec![Field::FormFrom, Field::FormTo, Field::FormDepth]),
        (Picked::Symbol(0), vec![Field::SymbolCentre(0), Field::SymbolRadius, Field::SymbolFrom]),
        (Picked::Symbol(1), vec![Field::SymbolPoints]),
        (Picked::Connector(0), vec![Field::ConnectorSize, Field::ConnectorAt(1), Field::ConnectorVoltage, Field::ConnectorLoad]),
    ];
    for (one, fields) in cases {
        pick(&mut d, one);
        for field in fields {
            for text in hostile {
                let before = d.object_definition().cloned();
                if edit(&mut d, field.clone(), Edit::Text(text)).is_err() {
                    let said: String = text.chars().take(20).collect();
                    assert_eq!(d.object_definition().cloned(), before, "{field:?} refused {said:?}, and nothing changed");
                }
                assert!(d.object_definition().is_some());
            }
        }
    }
    // A number that is no row's: a lone object with nothing selected takes only what its own rows are.
    d.selection.clear();
    for text in hostile {
        let _ = edit(&mut d, Field::DefaultElevation, Edit::Text(text));
        let _ = edit(&mut d, Field::Name, Edit::Text(text));
        assert!(d.object_definition().is_some());
    }
    // An edit that is for something no longer selected is refused.
    pick(&mut d, Picked::Symbol(0));
    assert!(edit(&mut d, Field::FormTo, Edit::Text("5")).is_err());
}
