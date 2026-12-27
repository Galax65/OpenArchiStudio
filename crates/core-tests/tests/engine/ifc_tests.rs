use openarchistudio_core::engine::Session;
use openarchistudio_core::ifc::*;
use openarchistudio_core::model::Element;
use serde_json::json;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

fn sample_ifc() -> String {
    let mut s = Session::new();
    s.script(openarchistudio_core::sample::SAMPLE).unwrap();
    export(&s.model)
}

#[test]
fn the_export_has_the_spatial_tree_and_every_element() {
    let f = sample_ifc();
    assert!(f.starts_with("ISO-10303-21;") && f.trim_end().ends_with("END-ISO-10303-21;"));
    assert!(f.contains("FILE_SCHEMA(('IFC4'));"));
    let n = |e: &str| f.matches(&format!("={e}(")).count();
    assert_eq!([n("IFCPROJECT"), n("IFCSITE"), n("IFCBUILDING"), n("IFCBUILDINGSTOREY")], [1, 1, 1, 2]);
    assert_eq!([n("IFCWALL"), n("IFCDOOR"), n("IFCWINDOW"), n("IFCSLAB"), n("IFCSPACE")], [7, 4, 5, 1, 4]);
    assert_eq!([n("IFCOPENINGELEMENT"), n("IFCRELVOIDSELEMENT"), n("IFCRELFILLSELEMENT")], [9, 9, 9]);
    assert!(f.contains("'Kitchen'"), "rooms keep their names");
}

#[test]
fn components_export_as_their_categorys_elements_with_their_materials() {
    let mut s = Session::new();
    s.script(
        r#"component {"object": "Table", "variant": "1600 x 900", "at": [2000, 3000], "angle": 30}
               component {"object": "WC", "at": [500, 0], "mirrored": true}"#,
    )
    .unwrap();
    let f = export(&s.model);
    let n = |e: &str| f.matches(&format!("={e}(")).count();
    assert_eq!([n("IFCFURNITURE"), n("IFCSANITARYTERMINAL")], [1, 1]);
    assert!(f.contains("'Table:1600 x 900'"), "named by object and type, as Revit names them");
    // Each form a closed face set: the table's top and four legs, the WC's three parts.
    assert_eq!(n("IFCTRIANGULATEDFACESET"), 8);
    // Each material once, its colour styling the forms made of it.
    assert_eq!(n("IFCMATERIAL"), 2);
    assert!(f.contains("IFCMATERIAL('Timber'") && f.contains("IFCMATERIAL('Porcelain'"));
    assert_eq!([n("IFCSTYLEDITEM"), n("IFCRELASSOCIATESMATERIAL")], [2 + 8, 2]);
    // In their storey.
    let table = f.lines().find(|l| l.contains("=IFCFURNITURE(")).and_then(|l| l.split('=').next()).unwrap().to_string();
    assert!(
        f.lines()
            .any(|l| l.contains("IFCRELCONTAINEDINSPATIALSTRUCTURE(") && l.contains(&format!("{table},"))
                || l.contains(&format!("{table})")))
    );
}

#[test]
fn mixed_components_keep_their_open_faces_in_each_schema() {
    let mut s = Session::new();
    s.script(
            r#"object {"name":"Stand","types":{"A":{}},"forms":[{"profile":[[0,0],[50,0],[50,50],[0,50]],"to":50},{"mesh":[[[0,0,50],[0,50,50],[100,0,100]]],"allow_surface":true}]}
component {"object":"Stand","at":[0,0]}"#,
        )
        .unwrap();
    for schema in [Schema::Ifc4, Schema::Ifc4x3, Schema::Ifc2x3] {
        let f = export_as(&s.model, Origin::Internal, schema);
        dangling(&f);
        if schema == Schema::Ifc2x3 {
            assert!(f.contains("'Body','SurfaceModel'"));
            assert_eq!(of_kind(&f, "IFCOPENSHELL").len(), 1);
            assert_eq!(of_kind(&f, "IFCCLOSEDSHELL").len(), 1);
            assert_eq!(of_kind(&f, "IFCSHELLBASEDSURFACEMODEL").len(), 2);
        } else {
            let sets = attributes_of(&f, "IFCTRIANGULATEDFACESET");
            assert_eq!(sets.len(), 2);
            assert_eq!(sets[0].1[2], ".T.");
            assert_eq!(sets[1].1[2], ".F.");
        }
    }
}

#[test]
fn solid_operation_ifc_writes_the_finished_volume_in_the_products_own_axes() {
    use openarchistudio_core::view3d::{cross, dot};

    fn triples<T: std::str::FromStr>(list: &str) -> Vec<[T; 3]> {
        list.trim_matches(['(', ')'])
            .split("),(")
            .map(|row| {
                let mut fields = row.split(',');
                let xyz = std::array::from_fn(|_| fields.next().unwrap().parse().ok().unwrap());
                assert!(fields.next().is_none());
                xyz
            })
            .collect()
    }

    for (operation, expected) in
        [("subtract", 820e6), ("subtract_up", 520e6), ("subtract_down", 700e6), ("intersect", 180e6), ("union", 1120e6)]
    {
        let mut s = Session::new();
        s.script(
            r#"object {"name":"Block","types":{"A":{}},"forms":[{"profile":[[0,0],[1000,0],[1000,1000],[0,1000]],"to":1000}]}
object {"name":"Tool","types":{"A":{}},"forms":[{"profile":[[400,0],[1400,0],[1400,1000],[400,1000]],"to":300}]}
component {"object":"Block","at":[8000,4000],"angle":90,"offset":100}
component {"object":"Tool","at":[8000,4000],"angle":90,"offset":300}"#,
        )
        .unwrap();
        let ids: Vec<_> = s.model.elements.iter().filter_map(|(&id, e)| matches!(e, Element::Component(_)).then_some(id)).collect();
        let before = attributes_of(&export(&s.model), "IFCFURNITURE");
        s.execute("solid_operation", &json!({"action":"apply","targets":[ids[0]],"operators":[ids[1]],"operation":operation})).unwrap();
        for schema in [Schema::Ifc4, Schema::Ifc4x3, Schema::Ifc2x3] {
            let f = export_as(&s.model, Origin::Internal, schema);
            dangling(&f);
            if schema == Schema::Ifc2x3 {
                assert_eq!(of_kind(&f, "IFCCLOSEDSHELL").len(), 2);
                assert!(!f.contains("IFCINDEXEDCOLOURMAP"));
                continue;
            }
            let after = attributes_of(&f, "IFCFURNITURE");
            assert_eq!(after.len(), 2);
            assert_eq!(&after[0].1[..5], &before[0].1[..5]);
            assert_eq!(after[0].1[7], before[0].1[7]);
            let colours = attributes_of(&f, "IFCINDEXEDCOLOURMAP");
            assert_eq!(colours.len(), 1);
            let set = number(&colours[0].1[0]);
            let (_, mesh) = attributes_of(&f, "IFCTRIANGULATEDFACESET").into_iter().find(|(n, _)| *n == set).unwrap();
            let (_, list) = attributes_of(&f, "IFCCARTESIANPOINTLIST3D").into_iter().find(|(n, _)| *n == number(&mesh[0])).unwrap();
            let pts = triples::<f64>(&list[0]);
            assert!(pts.iter().flatten().all(|v| (0.0..=1400.0).contains(v)), "{operation} must be in local mm");
            let faces = triples::<usize>(&mesh[3]);
            assert_eq!(colours[0].1[3].split(',').count(), faces.len());
            let volume = faces.iter().map(|[a, b, c]| dot(pts[a - 1], cross(pts[b - 1], pts[c - 1]))).sum::<f64>() / 6.;
            assert!((volume - expected).abs() < 1., "{operation} gave {volume} mm³");
        }
    }
}

#[test]
fn solid_operation_ifc_keeps_the_identity_but_no_body_for_an_empty_result() {
    let mut s = Session::new();
    s.script(
        r#"object {"name":"Block","types":{"A":{}},"forms":[{"profile":[[0,0],[100,0],[100,100],[0,100]],"to":100}]}
component {"object":"Block","at":[0,0]}
component {"object":"Block","at":[0,0]}"#,
    )
    .unwrap();
    let ids: Vec<_> = s.model.elements.iter().filter_map(|(&id, e)| matches!(e, Element::Component(_)).then_some(id)).collect();
    let before = attributes_of(&export(&s.model), "IFCFURNITURE");
    s.execute("solid_operation", &json!({"action":"apply","targets":[ids[0]],"operators":[ids[1]],"operation":"subtract"})).unwrap();
    let f = export(&s.model);
    dangling(&f);
    let after = attributes_of(&f, "IFCFURNITURE");
    assert_eq!(after[0].1[0], before[0].1[0]);
    assert_eq!(after[0].1[6], "$");
    assert_eq!(of_kind(&f, "IFCTRIANGULATEDFACESET").len(), 1);
}

#[test]
fn object_doors_and_windows_export_their_forms_as_face_sets_in_their_materials() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "closed": true}
               door {"at": [2000, 0], "object": "Single Door", "variant": "800 x 2100"}
               window {"at": [8000, 3000], "object": "Casement Window"}
               door {"at": [5000, 0]}"#,
    )
    .unwrap();
    let f = export(&s.model);
    dangling(&f);
    let n = |e: &str| f.matches(&format!("={e}(")).count();
    assert_eq!([n("IFCDOOR"), n("IFCWINDOW"), n("IFCOPENINGELEMENT")], [2, 1, 3]);
    assert!(f.contains("'Single Door:800 x 2100'") && f.contains("'Casement Window:1200 x 1500'"), "named by object and type");
    assert!(f.contains("'Single 900 x 2100'"), "a project's own type, by its name");
    // The door's forms: its jambs, head, leaf and two handles; the window's: its frame's four, and two sashes (cut
    // round their panes) with a pane each.
    assert_eq!(n("IFCTRIANGULATEDFACESET"), 6 + 4 + 4);
    // Each material they're made of written once, with the objects' door and window sharing Timber; each of the two made of its set.
    for material in ["Timber", "Metal", "Glass"] {
        assert!(f.contains(&format!("IFCMATERIAL('{material}'")), "{material}");
    }
    assert_eq!(n("IFCRELASSOCIATESMATERIAL"), 2, "the object door and the object window; the plain door has none");
}

#[test]
fn compound_curved_and_attached_walls_export_their_layers_and_shapes() {
    let mut s = Session::new();
    s.script(
            r#"type {"category": "wall", "name": "Cavity", "layers": [{"function": "finish", "material": "Brick", "thickness": 100}, {"function": "structure", "material": "Concrete block", "thickness": 200}]}
               wall {"points": [[0, 0], [0, 6000], [8000, 6000], [8000, 0]], "type": "Cavity"}
               wall {"points": [[8000, 0], [0, 0]], "arc": -60, "type": "Cavity", "location": "interior-finish"}
               window {"at": [4000, -1100]}
               roof {"gable": true, "boundary": [[-600, -1800], [8600, -1800], [8600, 6600], [-600, 6600]]}
               modify {"ids": [100002, 100004], "attach_top": 100007}
               door {"at": [4000, 6000]}"#,
        )
        .unwrap();
    let f = export(&s.model);
    let n = |e: &str| f.matches(&format!("={e}(")).count();
    assert_eq!([n("IFCMATERIAL"), n("IFCMATERIALLAYER"), n("IFCMATERIALLAYERSET")], [2, 2, 1]);
    // One use for the walls on their centre lines, one for the curved one on its interior face.
    assert_eq!([n("IFCMATERIALLAYERSETUSAGE"), n("IFCRELASSOCIATESMATERIAL")], [2, 2]);
    assert!(
        f.contains("IFCMATERIALLAYERSETUSAGE(") && f.contains(".AXIS2.,.NEGATIVE.,150.,$)") && f.contains(".AXIS2.,.NEGATIVE.,300.,$)")
    );
    assert!(f.contains("IFCMATERIALLAYER(#") && f.contains("'LoadBearing'") && f.contains("'Brick'"));
    // The walls attached to the roof, and the roof, as closed shells; the others swept up.
    assert_eq!(f.matches("'Body','Brep'").count(), 3);
    assert_eq!([n("IFCWALL"), n("IFCOPENINGELEMENT"), n("IFCWINDOW")], [4, 2, 1]);
    // Every hole, through a straight wall or a curved one, has a size.
    for line in f.lines().filter(|l| l.contains("=IFCRECTANGLEPROFILEDEF(")) {
        assert!(!line.contains(",0.)") && !line.contains(",0.,"), "{line}");
    }
    dangling(&f);
}

#[test]
fn a_rooms_colour_styles_the_solid_of_its_spaces_body() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "closed": true}
               room {"point": [4000, 3000]}"#,
    )
    .unwrap();
    let styled = |f: &str| f.matches("=IFCSTYLEDITEM(").count();
    let plain = styled(&export(&s.model));
    let room = s.model.elements.iter().find(|(_, e)| e.category() == "room").map(|(id, _)| *id).unwrap();
    assert!(room >= openarchistudio_core::ids::FIRST_ID);
    s.execute("type", &json!({"category": "room", "name": "Standard", "colour": [214, 229, 210]})).unwrap();
    let f = export(&s.model);
    dangling(&f);
    assert_eq!(styled(&f), plain + 1, "one style, for the one room with a colour");
    // `#n=...` of reference `#n`, and the first reference in it after `after`.
    let line = |n: &str| f.lines().find(|l| l.starts_with(&format!("{n}="))).unwrap_or_else(|| panic!("no {n}")).to_string();
    let after =
        |l: &str, after: &str| format!("#{}", l.split_once(after).unwrap().1.chars().take_while(char::is_ascii_digit).collect::<String>());
    // The space's body, its shape's representation's solid: the item its style is on.
    let space = f.lines().find(|l| l.contains("=IFCSPACE(")).unwrap();
    let shape = space.split(',').nth(6).unwrap();
    let solid = after(&line(&after(&line(shape), "(#")), ",(#");
    assert!(line(&solid).contains("=IFCEXTRUDEDAREASOLID("), "{}", line(&solid));
    let item = f.lines().find(|l| l.contains(&format!("=IFCSTYLEDITEM({solid},"))).unwrap();
    // Its surface style shades it in the room's colour.
    let shading = after(&line(&after(item, ",(#")), ",(#");
    let colour = line(&after(&line(&shading), "(#"));
    let [r, g, b] = [214.0, 229.0, 210.0].map(|c: f64| real(c / 255.0));
    assert!(colour.ends_with(&format!("=IFCCOLOURRGB($,{r},{g},{b});")), "{colour}");
}

/// Every reference in `f` points at an entity written once.
fn dangling(f: &str) {
    let mut defined = BTreeSet::new();
    let mut referenced = BTreeSet::new();
    for line in f.lines().filter(|l| l.starts_with('#')) {
        let (head, body) = line.split_once('=').unwrap();
        assert!(defined.insert(head[1..].parse::<u64>().unwrap()), "{head} written twice");
        for r in body.split('#').skip(1) {
            referenced.insert(r.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u64>().unwrap());
        }
    }
    let dangling: Vec<_> = referenced.difference(&defined).collect();
    assert!(dangling.is_empty(), "dangling references: {dangling:?}");
}

#[test]
fn every_reference_points_at_an_entity_written_once() {
    let f = sample_ifc();
    let mut defined = BTreeSet::new();
    let mut referenced = BTreeSet::new();
    for line in f.lines().filter(|l| l.starts_with('#')) {
        let (head, body) = line.split_once('=').unwrap();
        assert!(defined.insert(head[1..].parse::<u64>().unwrap()), "{head} written twice");
        for r in body.split('#').skip(1) {
            referenced.insert(r.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u64>().unwrap());
        }
    }
    let dangling: Vec<_> = referenced.difference(&defined).collect();
    assert!(dangling.is_empty(), "dangling references: {dangling:?}");
}

/// The numbers of the entities of kind `kind` in `f`, in the order they're written.
fn of_kind(f: &str, kind: &str) -> Vec<u64> {
    f.lines().filter(|l| l.contains(&format!("={kind}("))).filter_map(|l| l[1..].split('=').next()?.parse().ok()).collect()
}

/// The properties of the `OpenArchiStudio_Phasing` set of entity `#ent`, as written, in the set's order; none when it has no such set.
fn phasing_of(f: &str, ent: u64) -> Vec<String> {
    set_of(f, ent, PHASING)
}

/// The properties of set `name` of entity `#ent`, as written, in the set's order; none when it has no such set.
fn set_of(f: &str, ent: u64, name: &str) -> Vec<String> {
    let body = |n: &str| -> String {
        let line = f.lines().find(|l| l.starts_with(&format!("#{n}="))).unwrap_or_else(|| panic!("no #{n}"));
        line.split_once('=').unwrap().1.trim_end_matches(';').to_string()
    };
    for rel in f.lines().filter(|l| l.contains("=IFCRELDEFINESBYPROPERTIES(")) {
        // `#7=IFCRELDEFINESBYPROPERTIES('guid',$,$,$,(#12,#13),#40);`
        let (related, set) = rel.split_once("$,$,$,(").unwrap().1.split_once("),#").unwrap();
        if !related.split(',').any(|r| r == format!("#{ent}")) {
            continue;
        }
        let set = body(set.trim_end_matches(");").trim_end_matches(';').trim_end_matches(')'));
        if !set.contains(&format!("'{name}'")) {
            continue;
        }
        let props = set.rsplit_once(",(").unwrap().1.trim_end_matches(')');
        return props.split(',').map(|p| body(p.trim_start_matches('#'))).collect();
    }
    Vec::new()
}

/// A text property as OpenArchiStudio writes one: `note` is its description, `$` for none.
fn text_property(name: &str, note: &str, value: &str) -> String {
    format!("IFCPROPERTYSINGLEVALUE('{name}',{note},IFCTEXT('{value}'),$)")
}

#[test]
fn phases_and_design_options_go_out_in_a_property_set_of_each_element_that_holds_one() {
    use crate::drawn::{house, run};
    let implied = s(IMPLIED);
    let mut s = Session::new();
    let walls = house(&mut s);
    let door = run(&mut s, "door", json!({"at": [2000, 0]}))["id"].as_u64().unwrap();
    run(&mut s, "phase", json!({"name": "Demolition", "before": "New Construction"}));
    run(&mut s, "option", json!({"set": "Facade", "options": ["Brick", "Glass"]}));
    for (id, held) in [
        (walls[1], json!({"Phase Created": "New Construction"})),
        (walls[2], json!({"Phase Demolished": "Demolition", "Design Option": "Facade: Glass"})),
        (walls[3], json!({"Phase Created": "Existing"})),
        (door, json!({"Phase Demolished": "Demolition"})),
    ] {
        run(&mut s, "modify", json!({"id": id, "params": held}));
    }
    let f = export(&s.model);
    let wall = of_kind(&f, "IFCWALL");
    assert_eq!(phasing_of(&f, wall[0]), Vec::<String>::new(), "made in the first phase and in no option: nothing to say");
    assert_eq!(phasing_of(&f, wall[1]), [text_property("Phase Created", "$", "New Construction")]);
    assert_eq!(
        phasing_of(&f, wall[2]),
        [
            text_property("Phase Created", &implied, "Existing"),
            text_property("Phase Demolished", "$", "Demolition"),
            text_property("Design Option", "$", "Facade: Glass"),
        ],
        "the first phase is named, and said to be implied"
    );
    assert_eq!(phasing_of(&f, wall[3]), [text_property("Phase Created", "$", "Existing")], "held, so not implied");
    // A door says only what it holds: naming a phase it holds none of would stop it following its wall.
    assert_eq!(phasing_of(&f, of_kind(&f, "IFCDOOR")[0]), [text_property("Phase Demolished", "$", "Demolition")]);
    // The project's phases in order, for another tool to read the elements' by, and its sets.
    let project = phasing_of(&f, of_kind(&f, "IFCPROJECT")[0]);
    assert_eq!(
        project,
        [
            "IFCPROPERTYLISTVALUE('Phases',$,(IFCTEXT('Existing'),IFCTEXT('Demolition'),IFCTEXT('New Construction')),$)".to_string(),
            text_property("Design Option Sets", "$", r#"{"Facade":{"options":["Brick","Glass"],"primary":"Brick"}}"#),
        ],
        "its filters and overrides are the usual ones, left out"
    );
    assert_eq!(f.matches(&format!("'{PHASING}'")).count(), 3 + 1 + 1, "three walls and the door hold a value; and the project");
    dangling(&f);
}

#[test]
fn a_phased_projects_elements_say_what_the_work_does_to_them_in_their_common_set() {
    use crate::drawn::{house, run};
    let status = |v: &str| format!("IFCPROPERTYENUMERATEDVALUE('Status',$,(IFCLABEL('{v}')),$)");
    let mut s = Session::new();
    let walls = house(&mut s);
    run(&mut s, "door", json!({"at": [2000, 0]}));
    let window = run(&mut s, "window", json!({"at": [0, 3000]}))["id"].as_u64().unwrap();
    run(&mut s, "phase", json!({"name": "Demolition", "before": "New Construction"}));
    for (id, held) in [
        (walls[0], json!({"Phase Demolished": "Demolition"})),
        (walls[1], json!({"Phase Created": "New Construction"})),
        (walls[2], json!({"Phase Created": "Demolition", "Phase Demolished": "Demolition"})),
        (window, json!({"Phase Created": "New Construction"})),
    ] {
        run(&mut s, "modify", json!({"id": id, "params": held}));
    }
    let f = export(&s.model);
    let wall = of_kind(&f, "IFCWALL");
    let common = |ent| set_of(&f, ent, "Pset_WallCommon");
    assert_eq!(common(wall[0]), [status("DEMOLISH")]);
    assert_eq!(common(wall[1]), [status("NEW")]);
    assert_eq!(common(wall[2]), [status("TEMPORARY")], "made and taken down in the same phase");
    assert_eq!(common(wall[3]), [status("EXISTING")], "no value is the first phase");
    // A door with no phase of its own follows its wall; a window holding one says its own.
    assert_eq!(set_of(&f, of_kind(&f, "IFCDOOR")[0], "Pset_DoorCommon"), [status("DEMOLISH")]);
    assert_eq!(set_of(&f, of_kind(&f, "IFCWINDOW")[0], "Pset_WindowCommon"), [status("NEW")]);
    dangling(&f);
}

/// The net volume a member's quantity set holds is the Volume its schedule row shows: the IFC and the schedule follow one rule.
#[test]
fn the_ifc_quantities_equal_the_schedule() {
    use openarchistudio_core::testing::house::run;
    let mut s = Session::new();
    run(&mut s, "type", json!({"category": "beam", "name": "B 300x600", "width": 300, "depth": 600, "material": "Concrete"}));
    for x in [0, 5000] {
        run(&mut s, "structural_column", json!({"at": [x, 0]}));
    }
    run(&mut s, "beam", json!({"points": [[0, 0], [5000, 0]], "type": "B 300x600", "offset": 3000}));
    run(&mut s, "level", json!({"name": "L2", "elevation": 3000}));
    let boundary = json!([[-1000, -2000], [6000, -2000], [6000, 2000], [-1000, 2000]]);
    run(&mut s, "floor", json!({"boundary": boundary, "level": "L2", "structural": true}));
    run(&mut s, "footing", json!({"at": [9000, 0], "thickness": 500}));
    run(&mut s, "strip_footing", json!({"points": [[0, 8000], [5000, 8000]]}));
    let f = export(&s.model);
    let in_ifc = |class: &str, set: &str| -> Vec<f64> {
        let mut v: Vec<f64> = of_kind(&f, class).iter().map(|e| quantities_of(&f, *e, set)["NetVolume"]).collect();
        v.sort_by(f64::total_cmp);
        v
    };
    let mut in_schedule = |categories: &[&str]| -> Vec<f64> {
        let mut v = Vec::new();
        for category in categories {
            let r = run(&mut s, "schedule", json!({"name": format!("Volumes of {category}"), "category": category, "fields": ["Volume"]}));
            v.extend(r["rows"].as_array().unwrap().iter().filter_map(|row| row[0].as_f64()));
        }
        v.sort_by(f64::total_cmp);
        v
    };
    for (class, set, categories) in [
        ("IFCBEAM", "Qto_BeamBaseQuantities", &["beam"][..]),
        ("IFCCOLUMN", "Qto_ColumnBaseQuantities", &["column", "structuralcolumn"][..]),
        ("IFCFOOTING", "Qto_FootingBaseQuantities", &["footing", "stripfooting"][..]),
        ("IFCSLAB", "Qto_SlabBaseQuantities", &["floor"][..]),
    ] {
        let (a, b) = (in_ifc(class, set), in_schedule(categories));
        assert!(!a.is_empty() && a.len() == b.len(), "{class}: {a:?} {b:?}");
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 2e-3), "{class}: the file has {a:?} and the schedule {b:?}");
    }
}

/// The occurrences an `IfcRelDefinesByType` of the type object `#kind` lists.
fn occurrences_of(f: &str, kind: u64) -> Vec<u64> {
    let rel = f.lines().find(|l| l.contains("=IFCRELDEFINESBYTYPE(") && l.trim_end_matches(';').ends_with(&format!(",#{kind})"))).unwrap();
    let list = rel.split_once("$,$,$,(").unwrap().1.split_once("),#").unwrap().0;
    list.split(',').map(|r| r.trim_start_matches('#').parse().unwrap()).collect()
}

#[test]
fn each_type_is_written_once_and_related_to_its_occurrences() {
    use crate::drawn::{house, run};
    let mut s = Session::new();
    house(&mut s);
    run(&mut s, "type", json!({"category": "beam", "name": "B 150x600", "width": 150, "depth": 600}));
    for y in [0, 4000] {
        run(&mut s, "beam", json!({"points": [[0, y], [5000, y]], "type": "B 150x600", "offset": 3000}));
    }
    run(&mut s, "structural_column", json!({"at": [0, 0], "width": 300, "depth": 300}));
    run(&mut s, "floor", json!({"boundary": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]]}));
    let f = export(&s.model);
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6 * b.abs().max(1.0);
    let beams = of_kind(&f, "IFCBEAM");
    assert_eq!(beams.len(), 2);
    let kinds = of_kind(&f, "IFCBEAMTYPE");
    assert_eq!(kinds.len(), 1, "one type for the two beams");
    assert!(f.contains("IFCBEAMTYPE(") && f.contains("'B 150x600',$,$,$,$,$,$,.BEAM.)"));
    assert_eq!(occurrences_of(&f, kinds[0]), beams);
    let q = quantities_of(&f, beams[0], "Qto_BeamBaseQuantities");
    assert!(near(q["Length"], 5000.0) && near(q["CrossSectionArea"], 0.09), "{q:?}");
    // The net volume has the beam counted to its column's face where one stands at its end, so it is the gross or less.
    assert!(q["NetVolume"] > 0.0 && q["NetVolume"] <= q["GrossVolume"] + 1e-9, "{q:?}");
    assert!(near(q["GrossVolume"], 0.45) && near(q["OuterSurfaceArea"], 2.0 * (0.15 + 0.6) * 5.0), "the sides only: {q:?}");
    assert!(!q.contains_key("GrossSurfaceArea"), "outer surface and section are given apart: {q:?}");
    let columns = of_kind(&f, "IFCCOLUMN");
    let types = of_kind(&f, "IFCCOLUMNTYPE");
    assert_eq!((columns.len(), types.len()), (1, 1));
    assert_eq!(occurrences_of(&f, types[0]), columns);
    let q = quantities_of(&f, columns[0], "Qto_ColumnBaseQuantities");
    assert!(near(q["CrossSectionArea"], 0.09) && near(q["GrossVolume"], 0.09 * q["Length"] / 1e3), "{q:?}");
    assert!(near(q["OuterSurfaceArea"], 4.0 * 0.3 * q["Length"] / 1e3) && !q.contains_key("GrossSurfaceArea"), "{q:?}");
    // Walls and slabs have theirs, one for each type used.
    let walls: BTreeSet<String> =
        s.model.elements.iter().filter_map(|(_, e)| if let Element::Wall(w) = e { Some(w.type_name.clone()) } else { None }).collect();
    assert_eq!(of_kind(&f, "IFCWALLTYPE").len(), walls.len());
    assert_eq!(of_kind(&f, "IFCSLABTYPE").len(), 1, "one type for the floor");
    // The same on every export, so a diff of two shows only what changed.
    assert_eq!(data(&f), data(&export(&s.model)));
    dangling(&f);
}

/// What `f` holds from its DATA section on: the header's FILE_NAME carries the time to the second, so two exports a
/// second apart differ there, and a test comparing whole files would fail on a slow machine.
fn data(f: &str) -> &str {
    f.split_once("DATA;").expect("an IFC file has a DATA section").1
}

/// The entity lines of kind `class` in `f`, as written.
fn entities(f: &str, class: &str) -> Vec<String> {
    f.lines().filter(|l| l.contains(&format!("={class}("))).map(str::to_string).collect()
}

/// The attributes of an entity line, as the STEP text spells them (strings with their quotes), split at the commas
/// that are outside strings.
fn attributes(line: &str) -> Vec<String> {
    let body = line.split_once('(').unwrap().1.strip_suffix(");").unwrap();
    let (mut out, mut cur, mut quoted) = (Vec::new(), String::new(), false);
    for c in body.chars() {
        match c {
            '\'' => {
                quoted = !quoted;
                cur.push(c);
            }
            ',' if !quoted => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// The attributes of the type object of `class` named `name` in `f`; there is one.
fn type_object(f: &str, class: &str, name: &str) -> Vec<String> {
    let named: Vec<Vec<String>> =
        entities(f, class).iter().map(|l| attributes(l.as_str())).filter(|a| a[2] == format!("'{name}'")).collect();
    assert_eq!(named.len(), 1, "one {class} named {name}");
    named.into_iter().next().unwrap()
}

/// The type name of the first element of `category` in the model: a door's, window's, ceiling's or roof's.
fn type_name_of(s: &Session, category: &str) -> String {
    s.model
        .elements
        .values()
        .filter(|e| e.category() == category)
        .find_map(|e| match e {
            Element::Door(o) | Element::Window(o) => Some(o.type_name.clone()),
            Element::Ceiling(c) => Some(c.type_name.clone()),
            Element::Roof(r) => Some(r.type_name.clone()),
            _ => None,
        })
        .unwrap()
}

/// The type objects of `type_class` in `f`, once every `class` occurrence in `f` is related to one of them and to no
/// other: each occurrence listed by exactly one `IfcRelDefinesByType`.
fn typed_once(f: &str, class: &str, type_class: &str) -> Vec<u64> {
    let types = of_kind(f, type_class);
    let mut related: Vec<u64> = types.iter().flat_map(|t| occurrences_of(f, *t)).collect();
    related.sort_unstable();
    let mut all = of_kind(f, class);
    all.sort_unstable();
    assert_eq!(related, all, "each {class} related to exactly one {type_class}");
    types
}

#[test]
fn doors_windows_roofs_and_ceilings_get_type_objects_each_occurrence_related_once() {
    use crate::drawn::{house, run};
    let mut s = Session::new();
    house(&mut s);
    run(&mut s, "door", json!({"at": [2000, 0]}));
    run(&mut s, "door", json!({"at": [5000, 0]}));
    run(&mut s, "window", json!({"at": [8000, 3000]}));
    run(&mut s, "ceiling", json!({"point": [4000, 3000]}));
    run(&mut s, "roof", json!({}));
    let f = export(&s.model);
    dangling(&f);
    // A door's type carries, after its PredefinedType, its OperationType, whether the occurrence's own parameters take
    // precedence (its sizes are its own: yes) and a user-defined operation (none).
    assert_eq!(typed_once(&f, "IFCDOOR", "IFCDOORTYPE").len(), 1, "one type for both doors");
    let door = type_object(&f, "IFCDOORTYPE", &type_name_of(&s, "door"));
    assert_eq!(door.len(), 13, "IfcDoorType's attributes");
    assert_eq!(door[9..].join(","), ".DOOR.,.SINGLE_SWING_LEFT.,.T.,$");
    // A window's type carries its PartitioningType the same way.
    assert_eq!(typed_once(&f, "IFCWINDOW", "IFCWINDOWTYPE").len(), 1);
    let window = type_object(&f, "IFCWINDOWTYPE", &type_name_of(&s, "window"));
    assert_eq!(window.len(), 13, "IfcWindowType's attributes");
    assert_eq!(window[9..].join(","), ".WINDOW.,.SINGLE_PANEL.,.T.,$");
    assert_eq!(typed_once(&f, "IFCCOVERING", "IFCCOVERINGTYPE").len(), 1);
    let ceiling = type_object(&f, "IFCCOVERINGTYPE", &type_name_of(&s, "ceiling"));
    assert_eq!((ceiling.len(), ceiling[9].as_str()), (10, ".CEILING."));
    assert_eq!(typed_once(&f, "IFCROOF", "IFCROOFTYPE").len(), 1);
    let roof = type_object(&f, "IFCROOFTYPE", &type_name_of(&s, "roof"));
    assert_eq!((roof.len(), roof[9].as_str()), (10, ".NOTDEFINED."), "a roof sloping 30 degrees, the default");
}

#[test]
fn a_roof_type_is_flat_only_when_every_roof_of_it_is_flat() {
    use openarchistudio_core::testing::house::run;
    let mut s = Session::new();
    run(&mut s, "roof", json!({"boundary": [[0, 0], [4000, 0], [4000, 4000], [0, 4000]], "slope": 0}));
    let f = export(&s.model);
    dangling(&f);
    assert_eq!(typed_once(&f, "IFCROOF", "IFCROOFTYPE").len(), 1);
    assert_eq!(type_object(&f, "IFCROOFTYPE", &type_name_of(&s, "roof"))[9], ".FLAT_ROOF.");
    // A sloped roof of the same type: the type is no longer flat, and both roofs are of it.
    run(&mut s, "roof", json!({"boundary": [[10000, 0], [14000, 0], [14000, 4000], [10000, 4000]]}));
    let f = export(&s.model);
    dangling(&f);
    assert_eq!(typed_once(&f, "IFCROOF", "IFCROOFTYPE").len(), 1, "one type for both roofs");
    assert_eq!(type_object(&f, "IFCROOFTYPE", &type_name_of(&s, "roof"))[9], ".NOTDEFINED.");
}

#[test]
fn components_get_type_objects_of_the_class_each_is_written_as_with_their_attribute_counts() {
    use openarchistudio_core::testing::house::run;
    // A starter object of each class a component is written as.
    let objects = [
        ("Table", "IFCFURNITURE"),
        ("Kitchen Sink", "IFCSANITARYTERMINAL"),
        ("Floor Drain", "IFCWASTETERMINAL"),
        ("Elbow 90", "IFCPIPEFITTING"),
        ("Gate Valve", "IFCVALVE"),
        ("Distribution Board", "IFCELECTRICDISTRIBUTIONBOARD"),
        ("Outlet", "IFCOUTLET"),
        ("Switch", "IFCSWITCHINGDEVICE"),
        ("Ceiling Luminaire", "IFCLIGHTFIXTURE"),
        ("Air Terminal", "IFCBUILDINGELEMENTPROXY"),
    ];
    let mut s = Session::new();
    for (i, (object, _)) in objects.iter().enumerate() {
        run(&mut s, "component", json!({"object": object, "at": [i as f64 * 2000.0, 0.0]}));
    }
    let f = export(&s.model);
    dangling(&f);
    for (object, class) in objects {
        let type_class = format!("{class}TYPE");
        typed_once(&f, class, &type_class);
        let type_name = s
            .model
            .elements
            .values()
            .find_map(|e| match e {
                Element::Component(cp) if cp.object == object => Some(cp.type_name.clone()),
                _ => None,
            })
            .unwrap();
        let attrs = type_object(&f, &type_class, &format!("{object}:{type_name}"));
        // Furniture's type has its AssemblyPlace (mandatory) ahead of its PredefinedType; the others have ten attributes.
        let count = if class == "IFCFURNITURE" { 11 } else { 10 };
        // Its predefined type is its object's kind's (a kitchen sink's .SINK.), or not defined.
        let fam = s.model.objects.get(object).unwrap();
        let predefined = if fam.kind.is_some() { fam.ifc().1 } else { ".NOTDEFINED.".into() };
        assert_eq!((attrs.len(), attrs[count - 1].as_str()), (count, predefined.as_ref()), "{type_class}");
        if class == "IFCFURNITURE" {
            assert_eq!(attrs[9], ".NOTDEFINED.", "its assembly place");
        }
    }
}

#[test]
fn discipline_runs_get_the_type_objects_of_their_segment_classes() {
    use openarchistudio_core::testing::house::run;
    let mut s = Session::new();
    run(&mut s, "pipe", json!({"points": [[0, 6000], [6000, 6000]], "offset": 500}));
    run(&mut s, "duct", json!({"points": [[0, 7000], [6000, 7000]], "offset": 2500}));
    run(&mut s, "conduit", json!({"points": [[0, 8000], [6000, 8000]], "offset": 2500}));
    run(&mut s, "cable_tray", json!({"points": [[0, 9000], [6000, 9000]], "offset": 2700}));
    run(&mut s, "wire", json!({"points": [[0, 10000], [6000, 10000]], "offset": 2500}));
    run(&mut s, "cabling", json!({"points": [[0, 11000], [6000, 11000]], "offset": 2500}));
    let f = export(&s.model);
    dangling(&f);
    // The PredefinedType of each type is the one its runs are written with (the last attribute of each type object).
    let kinds = |class: &str| -> Vec<String> { entities(&f, class).iter().map(|l| attributes(l).pop().unwrap()).collect() };
    typed_once(&f, "IFCPIPESEGMENT", "IFCPIPESEGMENTTYPE");
    assert_eq!(kinds("IFCPIPESEGMENTTYPE"), [".RIGIDSEGMENT."]);
    typed_once(&f, "IFCDUCTSEGMENT", "IFCDUCTSEGMENTTYPE");
    assert_eq!(kinds("IFCDUCTSEGMENTTYPE"), [".RIGIDSEGMENT."]);
    // A conduit and a cable tray are both cable carrier segments, each its own type.
    assert_eq!(typed_once(&f, "IFCCABLECARRIERSEGMENT", "IFCCABLECARRIERSEGMENTTYPE").len(), 2);
    let mut carriers = kinds("IFCCABLECARRIERSEGMENTTYPE");
    carriers.sort();
    assert_eq!(carriers, [".CABLETRAYSEGMENT.", ".CONDUITSEGMENT."]);
    // A wire and structured cabling are both cable segments.
    typed_once(&f, "IFCCABLESEGMENT", "IFCCABLESEGMENTTYPE");
    let cables = kinds("IFCCABLESEGMENTTYPE");
    assert!(!cables.is_empty() && cables.iter().all(|k| k == ".CABLESEGMENT."), "{cables:?}");
}

/// The whole line of entity `#n` in `f`, as written.
fn line(f: &str, n: u64) -> String {
    let head = format!("#{n}=");
    f.lines().find(|l| l.starts_with(&head)).unwrap_or_else(|| panic!("no #{n}")).to_string()
}

/// The number a STEP reference names: `#12` is 12.
fn number(reference: &str) -> u64 {
    reference.trim_start_matches('#').parse().unwrap_or_else(|_| panic!("not a reference: {reference}"))
}

/// What `IfcRelAssociatesMaterial` gives entity `#ent`: the number of the material, set or usage. There is exactly one.
fn material_of(f: &str, ent: u64) -> u64 {
    let given: Vec<u64> = f
        .lines()
        .filter(|l| l.contains("=IFCRELASSOCIATESMATERIAL("))
        .filter_map(|l| {
            let (list, material) = l.split_once("$,$,$,(")?.1.split_once("),#")?;
            list.split(',').any(|r| r == format!("#{ent}")).then(|| number(material.trim_end_matches(");")))
        })
        .collect();
    assert_eq!(given.len(), 1, "#{ent} is associated with one material, set or usage");
    given[0]
}

/// The one profile of material profile set `#set`: its material (none when `$`) and its profile definition, by number.
fn the_profile(f: &str, set: u64) -> (Option<u64>, u64) {
    let set = attributes(&line(f, set));
    assert_eq!(set.len(), 4, "IfcMaterialProfileSet's attributes");
    let profiles = set[2].trim_matches(|c| c == '(' || c == ')');
    assert!(!profiles.contains(','), "one profile: {profiles}");
    let profile = attributes(&line(f, number(profiles)));
    assert_eq!(profile.len(), 6, "IfcMaterialProfile's attributes");
    ((profile[2] != "$").then(|| number(&profile[2])), number(&profile[3]))
}

/// The set and the cardinal point of the usage entity `#ent` is associated with.
fn usage_of(f: &str, ent: u64) -> (u64, String) {
    let usage = line(f, material_of(f, ent));
    assert!(usage.contains("=IFCMATERIALPROFILESETUSAGE("), "{usage}");
    let a = attributes(&usage);
    assert_eq!((a.len(), a[2].as_str()), (3, "$"), "IfcMaterialProfileSetUsage's attributes: {usage}");
    (number(&a[0]), a[1].clone())
}

/// The set of the type object `#kind`, its profile definition's line and its material's line (empty when it has none).
fn section_of(f: &str, kind: u64) -> (u64, String, String) {
    let set = material_of(f, kind);
    assert!(line(f, set).contains("=IFCMATERIALPROFILESET("), "{}", line(f, set));
    let (material, profile) = the_profile(f, set);
    (set, line(f, profile), material.map(|m| line(f, m)).unwrap_or_default())
}

#[test]
fn a_beam_type_holds_its_section_in_a_material_profile_set_that_each_beam_uses() {
    use crate::drawn::{house, run};
    let mut s = Session::new();
    house(&mut s);
    run(&mut s, "type", json!({"category": "beam", "name": "B 150x600", "width": 150, "depth": 600, "material": "Concrete"}));
    run(&mut s, "beam", json!({"points": [[0, 0], [5000, 0]], "type": "B 150x600", "offset": 3000}));
    run(&mut s, "beam", json!({"points": [[0, 4000], [5000, 4000]], "type": "B 150x600", "offset": 3000, "justify": "bottom"}));
    let f = export(&s.model);
    dangling(&f);
    // The type holds one set: one profile, of the type's material, a 150 by 600 rectangle.
    let kind = of_kind(&f, "IFCBEAMTYPE");
    assert_eq!(kind.len(), 1);
    let (set, profile, material) = section_of(&f, kind[0]);
    assert_eq!(of_kind(&f, "IFCMATERIALPROFILESET"), [set], "one set for the type");
    assert!(line(&f, set).contains("=IFCMATERIALPROFILESET('B 150x600',$,(#"), "{}", line(&f, set));
    assert!(material.contains("=IFCMATERIAL('Concrete'"), "{material}");
    assert!(profile.contains("=IFCRECTANGLEPROFILEDEF(.AREA."), "{profile}");
    let rectangle = attributes(&profile);
    assert_eq!((rectangle[3].as_str(), rectangle[4].as_str()), ("150.", "600."), "{profile}");
    // Both beams use the set, each by a usage with the cardinal point it is placed by: the top of its section (a beam's
    // default) is 8, its bottom 2.
    let beams = of_kind(&f, "IFCBEAM");
    assert_eq!(beams.len(), 2);
    let usages: Vec<(u64, String)> = beams.iter().map(|b| usage_of(&f, *b)).collect();
    assert!(usages.iter().all(|(of, _)| *of == set), "{usages:?}");
    let mut points: Vec<&str> = usages.iter().map(|(_, c)| c.as_str()).collect();
    points.sort_unstable();
    assert_eq!(points, ["2", "8"]);
    // The profile is written once, and both bodies sweep it.
    assert_eq!(of_kind(&f, "IFCRECTANGLEPROFILEDEF").len(), 1);
    let shared = the_profile(&f, set).1;
    let swept = entities(&f, "IFCEXTRUDEDAREASOLID").iter().filter(|l| attributes(l)[0] == format!("#{shared}")).count();
    assert_eq!(swept, 2, "both bodies sweep the type's profile");
    // The material is in the set, so a beam has no other: one for the type, one for each cardinal point's usage.
    assert_eq!(of_kind(&f, "IFCRELASSOCIATESMATERIAL").len(), 3);
    assert_eq!(data(&f), data(&export(&s.model)), "the same on every export");
}

#[test]
fn a_beam_type_with_no_material_gives_its_profile_none_and_a_round_one_a_circle() {
    use openarchistudio_core::testing::house::run;
    let mut s = Session::new();
    run(&mut s, "type", json!({"category": "beam", "name": "Plain", "width": 120, "depth": 300}));
    run(&mut s, "beam", json!({"points": [[0, 0], [4000, 0]], "type": "Plain", "offset": 3000, "justify": "centre"}));
    run(&mut s, "type", json!({"category": "beam", "name": "Tube 160", "width": 160, "round": true, "material": "Metal"}));
    run(&mut s, "beam", json!({"points": [[0, 2000], [4000, 2000]], "type": "Tube 160", "offset": 3000}));
    let f = export(&s.model);
    dangling(&f);
    let kinds = of_kind(&f, "IFCBEAMTYPE");
    assert_eq!(kinds.len(), 2);
    let by_name = |name: &str| *kinds.iter().find(|k| line(&f, **k).contains(&format!("'{name}'"))).unwrap();
    let (_, profile, material) = section_of(&f, by_name("Plain"));
    assert_eq!(material, "", "no material, no IfcMaterial");
    assert!(attributes(&profile)[3] == "120." && attributes(&profile)[4] == "300.", "{profile}");
    // A round section is a circle of half its diameter, as its body is.
    let (_, tube, material) = section_of(&f, by_name("Tube 160"));
    assert!(tube.contains("=IFCCIRCLEPROFILEDEF(.AREA."), "{tube}");
    assert_eq!(attributes(&tube)[3], "80.", "{tube}");
    assert!(material.contains("=IFCMATERIAL('Metal'"), "{material}");
    // Centred on the line it was drawn at is 5.
    let plain = of_kind(&f, "IFCBEAM").into_iter().find(|b| occurrences_of(&f, by_name("Plain")).contains(b)).unwrap();
    assert_eq!(usage_of(&f, plain).1, "5");
}

#[test]
fn a_columns_type_holds_a_circle_of_its_diameter_or_a_rectangle_and_its_columns_use_it() {
    use openarchistudio_core::testing::house::run;
    let mut s = Session::new();
    run(&mut s, "structural_column", json!({"at": [0, 0], "type": "Concrete Round 400"}));
    run(&mut s, "structural_column", json!({"at": [3000, 0], "type": "Concrete Round 400"}));
    run(&mut s, "structural_column", json!({"at": [6000, 0], "type": "Concrete 200 x 500"}));
    run(&mut s, "column", json!({"at": [9000, 0]}));
    let f = export(&s.model);
    dangling(&f);
    let types = of_kind(&f, "IFCCOLUMNTYPE");
    assert_eq!(types.len(), 3, "the round, the 200 by 500 and the default column");
    let mut circles = 0;
    for kind in &types {
        let (set, profile, material) = section_of(&f, *kind);
        assert_eq!(material, "", "a column's type has no material");
        // Every column of the type uses its set, centred: the mid-depth centre, 5.
        for column in occurrences_of(&f, *kind) {
            assert_eq!(usage_of(&f, column), (set, "5".to_string()));
        }
        if profile.contains("=IFCCIRCLEPROFILEDEF(") {
            circles += 1;
            // 400 across: a radius of 200, for both columns of that type.
            assert_eq!(attributes(&profile)[3], "200.", "{profile}");
            assert_eq!(occurrences_of(&f, *kind).len(), 2);
        }
    }
    assert_eq!(circles, 1);
    assert!(entities(&f, "IFCRECTANGLEPROFILEDEF").iter().any(|r| attributes(r)[3] == "200." && attributes(r)[4] == "500."));
    // Three usages: the two round columns share one, all five columns were related once.
    assert_eq!(of_kind(&f, "IFCMATERIALPROFILESETUSAGE").len(), 3);
}

#[test]
fn a_pad_footings_type_has_a_profile_set_and_a_strip_footing_or_a_pipe_has_none() {
    use openarchistudio_core::testing::house::run;
    let mut s = Session::new();
    run(&mut s, "footing", json!({"at": [0, 0]}));
    run(&mut s, "strip_footing", json!({"points": [[0, 3000], [4000, 3000]]}));
    run(&mut s, "pipe", json!({"points": [[0, 6000], [4000, 6000]], "offset": 500}));
    let f = export(&s.model);
    dangling(&f);
    let kind = of_kind(&f, "IFCFOOTINGTYPE");
    assert_eq!(kind.len(), 1, "the pad's type; the strip footing has none");
    let (set, profile, _) = section_of(&f, kind[0]);
    assert_eq!(of_kind(&f, "IFCMATERIALPROFILESET"), [set]);
    let pad = s.model.types.footing.values().next().unwrap();
    assert!(profile.contains("=IFCRECTANGLEPROFILEDEF("), "{profile}");
    assert_eq!(attributes(&profile)[3..5], [real(pad.width), real(pad.depth)]);
    let footing = occurrences_of(&f, kind[0]);
    assert_eq!(usage_of(&f, footing[0]), (set, "5".to_string()));
    // A strip footing and a pipe keep the plain material they have.
    for class in ["IFCFOOTING", "IFCPIPESEGMENT"] {
        let plain: Vec<String> =
            of_kind(&f, class).into_iter().filter(|e| !footing.contains(e)).map(|e| line(&f, material_of(&f, e))).collect();
        assert_eq!(plain.len(), 1, "{class}");
        assert!(plain[0].contains("=IFCMATERIAL("), "{}", plain[0]);
    }
}

#[test]
fn types_of_one_name_and_two_sections_stay_two_types_each_with_its_own_set_and_global_ids() {
    use openarchistudio_core::testing::house::run;
    let mut s = Session::new();
    // The architectural and the structural column categories each have their own types; both may call one "C 300".
    run(&mut s, "type", json!({"category": "column", "name": "C 300", "width": 300, "depth": 300}));
    run(&mut s, "type", json!({"category": "structuralcolumn", "name": "C 300", "width": 250, "depth": 600}));
    run(&mut s, "column", json!({"at": [0, 0], "type": "C 300"}));
    run(&mut s, "structural_column", json!({"at": [3000, 0], "type": "C 300"}));
    let f = export(&s.model);
    dangling(&f);
    let kinds = of_kind(&f, "IFCCOLUMNTYPE");
    assert_eq!(kinds.len(), 2, "two sections, two types");
    let mut sections: Vec<(String, String)> = kinds
        .iter()
        .map(|k| {
            let (_, profile, _) = section_of(&f, *k);
            (attributes(&profile)[3].clone(), attributes(&profile)[4].clone())
        })
        .collect();
    sections.sort();
    assert_eq!(sections, [("250.".to_string(), "600.".to_string()), ("300.".to_string(), "300.".to_string())]);
    // No two entities of the file share a GlobalId.
    let mut ids = BTreeSet::new();
    for l in f.lines().filter(|l| l.contains("=IFCREL") || l.contains("TYPE(") || l.contains("=IFCCOLUMN(")) {
        let first = attributes(l).swap_remove(0);
        if first.len() == 24 && first.starts_with('\'') {
            assert!(ids.insert(first.clone()), "GlobalId {first} is written twice: {l}");
        }
    }
}

#[test]
fn every_type_object_of_the_sample_house_relates_occurrences_of_its_class_once() {
    let f = sample_ifc();
    dangling(&f);
    let type_classes: BTreeSet<String> = f
        .lines()
        .filter_map(|l| {
            let class = l.split_once('=')?.1.split_once('(')?.0;
            (class.starts_with("IFC") && !class.starts_with("IFCREL") && class.ends_with("TYPE")).then(|| class.to_string())
        })
        .collect();
    let expected = ["IFCCOVERINGTYPE", "IFCDOORTYPE", "IFCFURNITURETYPE", "IFCROOFTYPE", "IFCSLABTYPE", "IFCWALLTYPE", "IFCWINDOWTYPE"];
    assert_eq!(type_classes, expected.map(str::to_string).into_iter().collect::<BTreeSet<_>>());
    let mut listed = BTreeSet::new();
    for class in &type_classes {
        let occurrence = class.strip_suffix("TYPE").unwrap();
        let of_class = of_kind(&f, occurrence);
        for t in of_kind(&f, class) {
            for o in occurrences_of(&f, t) {
                assert!(of_class.contains(&o), "#{o} is listed by {class} but is not a {occurrence}");
                assert!(listed.insert(o), "#{o} is related to more than one type");
            }
        }
        // Attributes IFC4 gives the type: thirteen for a door's or a window's, eleven for a furniture's, else ten.
        let count = match class.as_str() {
            "IFCDOORTYPE" | "IFCWINDOWTYPE" => 13,
            "IFCFURNITURETYPE" => 11,
            _ => 10,
        };
        for line in entities(&f, class) {
            assert_eq!(attributes(&line).len(), count, "{line}");
        }
    }
}

#[test]
fn a_structural_elements_common_set_holds_both_what_it_carries_and_its_status() {
    use openarchistudio_core::testing::house::run;
    let mut s = Session::new();
    let col = run(&mut s, "structural_column", json!({"at": [0, 0]}))["id"].as_u64().unwrap();
    run(&mut s, "modify", json!({"id": col, "params": {"Phase Created": "New Construction"}}));
    let f = export(&s.model);
    let ent = of_kind(&f, "IFCCOLUMN")[0];
    assert_eq!(
        set_of(&f, ent, "Pset_ColumnCommon"),
        ["IFCPROPERTYSINGLEVALUE('LoadBearing',$,IFCBOOLEAN(.T.),$)", "IFCPROPERTYENUMERATEDVALUE('Status',$,(IFCLABEL('NEW')),$)"],
        "one set, not two of the same name"
    );
    assert_eq!(f.matches("'Pset_ColumnCommon'").count(), 1);
    dangling(&f);
}

#[test]
fn a_project_with_no_phasing_gives_no_status() {
    use crate::drawn::{house, run};
    let mut s = Session::new();
    house(&mut s);
    run(&mut s, "structural_column", json!({"at": [0, 0]}));
    let f = export(&s.model);
    assert!(!f.contains("'Status'"), "all of it is new work: nothing to say");
    assert!(!f.contains("'Pset_WallCommon'"));
    assert_eq!(set_of(&f, of_kind(&f, "IFCCOLUMN")[0], "Pset_ColumnCommon"), ["IFCPROPERTYSINGLEVALUE('LoadBearing',$,IFCBOOLEAN(.T.),$)"]);
}

#[test]
fn a_projects_own_phase_filters_and_overrides_go_out_as_text_on_the_project() {
    use openarchistudio_core::testing::house::run;
    let filter = json!({"name": "Renovation", "new": "overridden", "existing": "by-category", "demolished": "not-displayed", "temporary": "not-displayed"});
    let overrides = json!({"overrides": {"new": {"cut": {"color": [0, 0, 200]}}}});
    // No element holds a value: the project's own filters, its own overrides, or both, are what it says.
    for (filters, own, says) in [
        (false, true, vec!["Phases", "Phase Overrides"]),
        (true, false, vec!["Phases", "Phase Filters"]),
        (true, true, vec!["Phases", "Phase Filters", "Phase Overrides"]),
    ] {
        let mut s = Session::new();
        if filters {
            run(&mut s, "phase_filter", filter.clone());
        }
        if own {
            run(&mut s, "phase", overrides.clone());
        }
        let f = export(&s.model);
        let project = phasing_of(&f, of_kind(&f, "IFCPROJECT")[0]);
        let names: Vec<&str> = project.iter().map(|p| p.split('\'').nth(1).unwrap()).collect();
        assert_eq!(names, says);
        if let Some(p) = project.iter().find(|p| p.contains("'Phase Filters'")) {
            assert!(p.contains(
                r#""Renovation":{"new":"overridden","existing":"by-category","demolished":"not-displayed","temporary":"not-displayed"}"#
            ));
            assert!(p.contains(r#""Show All":"#), "all of them, the usual ones too");
        }
        if let Some(p) = project.iter().find(|p| p.contains("'Phase Overrides'")) {
            assert!(p.contains(r#""new":{"cut":{"color":[0,0,200]}}"#), "{p}");
        }
        dangling(&f);
    }
}

#[test]
fn the_phases_are_listed_when_an_element_holds_one_or_the_project_has_phases_of_its_own() {
    use crate::drawn::{house, run};
    let on_project = |s: &Session| {
        let f = export(&s.model);
        phasing_of(&f, of_kind(&f, "IFCPROJECT")[0])
    };
    // Only its phases: its filters, overrides and sets are the usual ones, or none.
    let mut s = Session::new();
    let walls = house(&mut s);
    assert_eq!(on_project(&s), Vec::<String>::new());
    run(&mut s, "modify", json!({"id": walls[1], "params": {"Phase Created": "New Construction"}}));
    assert_eq!(on_project(&s), ["IFCPROPERTYLISTVALUE('Phases',$,(IFCTEXT('Existing'),IFCTEXT('New Construction')),$)"]);
    // A phase of its own, with nothing in it yet.
    let mut t = Session::new();
    run(&mut t, "phase", json!({"name": "Demolition", "before": "New Construction"}));
    assert_eq!(
        on_project(&t),
        ["IFCPROPERTYLISTVALUE('Phases',$,(IFCTEXT('Existing'),IFCTEXT('Demolition'),IFCTEXT('New Construction')),$)"]
    );
}

#[test]
fn a_project_in_another_language_that_uses_no_phasing_says_nothing_of_it() {
    use crate::drawn::{house, run};
    let mut s = Session::new();
    run(&mut s, "new", json!({"language": "pt"}));
    let walls = house(&mut s);
    assert!(!export(&s.model).contains(PHASING), "its phases and filters are its language's, as a new project has them");
    run(&mut s, "modify", json!({"id": walls[1], "params": {"Phase Created": "Nova construção"}}));
    let f = export(&s.model);
    let project = phasing_of(&f, of_kind(&f, "IFCPROJECT")[0]);
    let names: Vec<&str> = project.iter().map(|p| p.split('\'').nth(1).unwrap()).collect();
    // What a project read from IFC starts with is in English, so its filters go too, or they'd come back in English.
    assert_eq!(names, ["Phases", "Phase Filters"]);
    assert_eq!(project[0], r"IFCPROPERTYLISTVALUE('Phases',$,(IFCTEXT('Existente'),IFCTEXT('Nova constru\X2\00E7\X0\\X2\00E3\X0\o')),$)");
}

#[test]
fn a_project_that_uses_no_phasing_says_nothing_of_it() {
    use crate::drawn::{house, run};
    assert!(!sample_ifc().contains(PHASING), "the sample doesn't use phases, so its file has no set for them");
    // A phase named, which is no new value, or a view that shows one, doesn't count as using them.
    let mut s = Session::new();
    house(&mut s);
    run(&mut s, "graphics", json!({"view": 100000, "phase": "Existing", "phase_filter": "Show New"}));
    assert!(!export(&s.model).contains(PHASING));
    // An option set does.
    run(&mut s, "option", json!({"set": "Facade", "options": ["Brick", "Glass"]}));
    assert_eq!(export(&s.model).matches(&format!("'{PHASING}'")).count(), 1);
}

/// The quantities of set `name` of entity `#ent`, by their names; none when it has no such set.
fn quantities_of(f: &str, ent: u64, name: &str) -> BTreeMap<String, f64> {
    let body = |n: &str| -> String {
        let line = f.lines().find(|l| l.starts_with(&format!("#{n}="))).unwrap_or_else(|| panic!("no #{n}"));
        line.split_once('=').unwrap().1.trim_end_matches(';').to_string()
    };
    for rel in f.lines().filter(|l| l.contains("=IFCRELDEFINESBYPROPERTIES(")) {
        let (related, set) = rel.split_once("$,$,$,(").unwrap().1.split_once("),#").unwrap();
        if !related.split(',').any(|r| r == format!("#{ent}")) {
            continue;
        }
        let set = body(set.trim_end_matches(';').trim_end_matches(')'));
        if !set.starts_with("IFCELEMENTQUANTITY(") || !set.contains(&format!("'{name}'")) {
            continue;
        }
        let qs = set.rsplit_once(",(").unwrap().1.trim_end_matches(')');
        return qs
            .split(',')
            .map(|q| {
                // `IFCQUANTITYAREA('NetSideArea',$,$,12.5,$)`
                let q = body(q.trim_start_matches('#'));
                let fields: Vec<&str> = q.split_once('(').unwrap().1.split(',').collect();
                (fields[0].trim_matches('\'').to_string(), fields[3].parse().unwrap())
            })
            .collect();
    }
    BTreeMap::new()
}

#[test]
fn walls_slabs_doors_and_windows_carry_their_base_quantities() {
    use crate::drawn::{house, run};
    let mut s = Session::new();
    let walls = house(&mut s);
    let door = run(&mut s, "door", json!({"at": [2000, 0]}))["id"].as_u64().unwrap();
    let window = run(&mut s, "window", json!({"at": [4000, 0]}))["id"].as_u64().unwrap();
    run(
        &mut s,
        "floor",
        json!({"boundary": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "openings": [[[1000, 1000], [2000, 1000], [2000, 2000], [1000, 2000]]]}),
    );
    let f = export(&s.model);
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6 * b.abs().max(1.0);
    let (m, wall) = (&s.model, walls[0]);
    let Some(Element::Wall(wl)) = m.elements.get(wall) else { panic!("no wall") };
    let (height, thick) = (m.top_z(wl) - m.base_z(wl), m.thickness(wl));
    let size = |id: u64| m.opening_type(m.elements.get(id).unwrap()).unwrap();
    let (d, wn) = (size(door), size(window));
    let sill = match m.elements.get(window) {
        Some(Element::Window(o)) => o.sill,
        _ => panic!("no window"),
    };
    let q = quantities_of(&f, of_kind(&f, "IFCWALL")[0], "Qto_WallBaseQuantities");
    let gross = 8000.0 * height / 1e6;
    let cut = (d.width * d.height + wn.width * wn.height.min(height - sill)) / 1e6;
    assert!(near(q["Length"], 8000.0) && near(q["Width"], thick) && near(q["Height"], height), "{q:?}");
    assert!(near(q["GrossSideArea"], gross), "{q:?}");
    assert!(near(q["NetSideArea"], gross - cut), "less the door and the window: {q:?}");
    assert!(near(q["NetVolume"], (gross - cut) * thick / 1e3), "{q:?}");
    // A wall with nothing in it: net is gross.
    let q = quantities_of(&f, of_kind(&f, "IFCWALL")[1], "Qto_WallBaseQuantities");
    assert!(near(q["NetSideArea"], q["GrossSideArea"]), "{q:?}");
    let q = quantities_of(&f, of_kind(&f, "IFCDOOR")[0], "Qto_DoorBaseQuantities");
    assert!(near(q["Width"], d.width) && near(q["Height"], d.height) && near(q["Area"], d.width * d.height / 1e6), "{q:?}");
    assert!(near(q["Perimeter"], 2.0 * (d.width + d.height)), "{q:?}");
    let q = quantities_of(&f, of_kind(&f, "IFCWINDOW")[0], "Qto_WindowBaseQuantities");
    assert!(near(q["Area"], wn.width * wn.height / 1e6), "{q:?}");
    let slab = *of_kind(&f, "IFCSLAB").last().unwrap();
    let q = quantities_of(&f, slab, "Qto_SlabBaseQuantities");
    assert!(near(q["GrossArea"], 48.0) && near(q["NetArea"], 47.0) && near(q["Perimeter"], 28000.0), "{q:?}");
    assert!(near(q["NetVolume"], 47.0 * q["Width"] / 1e3), "{q:?}");
    dangling(&f);
}

#[test]
fn an_attached_wall_of_no_known_thickness_has_no_side_areas() {
    use crate::drawn::{house, run};
    let mut s = Session::new();
    let walls = house(&mut s);
    let roof = run(&mut s, "roof", json!({"boundary": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "slope": 30, "overhang": 0}));
    run(&mut s, "modify", json!({"id": walls[0], "attach_top": roof["id"]}));
    // A wall whose type the project doesn't have, as a file can hold: its thickness is 0, and its side is no volume over it.
    let mut m = (*s.model).clone();
    let Some(Element::Wall(wl)) = m.elements.get_mut(walls[0]) else { panic!("no wall") };
    wl.type_name = "No Such Type".into();
    let wl = wl.clone();
    assert_eq!(m.thickness(&wl), 0.0);
    let q = wall_quantities(&m, walls[0], &wl);
    assert!(q.iter().all(|(_, _, v)| v.is_finite()), "{q:?}");
    let names: Vec<&str> = q.iter().map(|(n, _, _)| *n).collect();
    assert!(!names.contains(&"GrossSideArea") && !names.contains(&"NetSideArea"), "{names:?}");
    assert!(names.contains(&"GrossVolume") && names.contains(&"NetVolume"), "{names:?}");
}

#[test]
fn a_roof_whose_faces_fail_has_no_area_quantities() {
    use crate::drawn::{house, run};
    let mut s = Session::new();
    house(&mut s);
    let roof = run(&mut s, "roof", json!({"boundary": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "slope": 30, "overhang": 0}));
    let id = roof["id"].as_u64().unwrap();
    // A gable edge the footprint doesn't have, as a file can hold: its faces can't be found, so no area is known.
    let mut m = (*s.model).clone();
    let Some(Element::Roof(r)) = m.elements.get_mut(id) else { panic!("no roof") };
    r.gables = vec![99];
    let r = r.clone();
    assert!(m.roof_faces(&r).is_err());
    let f = export(&m);
    let ent = of_kind(&f, "IFCROOF")[0];
    assert_eq!(quantities_of(&f, ent, "Qto_RoofBaseQuantities"), BTreeMap::new(), "no zeros written as if measured");
    // The same roof as drawn has them.
    let f = export(&s.model);
    let q = quantities_of(&f, of_kind(&f, "IFCROOF")[0], "Qto_RoofBaseQuantities");
    assert!(q["GrossArea"] > q["ProjectedArea"] && q["ProjectedArea"] > 0.0, "{q:?}");
}

/// Every closed shell in `f` is closed: each edge of its faces, from one point to the next round a bound, is run once
/// each way, so the shell has no gap and its faces turn one way.
fn closed(f: &str) {
    let bodies: BTreeMap<u64, &str> = f
        .lines()
        .filter(|l| l.starts_with('#'))
        .filter_map(|l| {
            let (head, body) = l.split_once('=')?;
            Some((head[1..].parse().ok()?, body.trim_end_matches(';')))
        })
        .collect();
    let list = |body: &str| -> Vec<u64> {
        let inner = body.split_once("((").map_or("", |(_, r)| r.split("))").next().unwrap_or(""));
        inner.split(',').filter_map(|r| r.trim().trim_start_matches('#').parse().ok()).collect()
    };
    let shells: Vec<&str> = bodies.values().copied().filter(|b| b.starts_with("IFCCLOSEDSHELL(")).collect();
    assert!(!shells.is_empty(), "no closed shell");
    for shell in shells {
        let mut edges: BTreeMap<(u64, u64), usize> = BTreeMap::new();
        for face in list(shell) {
            for bound in list(bodies[&face]) {
                let b = bodies[&bound];
                assert!(b.ends_with(",.T.)"), "{b}");
                let lp: u64 = b.split_once("(#").unwrap().1.split(',').next().unwrap().parse().unwrap();
                let pts = list(bodies[&lp]);
                for (a, z) in pts.iter().zip(pts.iter().cycle().skip(1)) {
                    *edges.entry((*a, *z)).or_default() += 1;
                }
            }
        }
        for (&(a, z), &n) in &edges {
            assert_eq!(n, 1, "edge #{a} to #{z} run {n} times");
            assert!(edges.contains_key(&(z, a)), "edge #{a} to #{z} has no face the other side: {shell}");
        }
    }
}

#[test]
fn a_shaped_slab_is_one_closed_brep_and_sloped_and_shaped_slabs_give_their_volumes() {
    use openarchistudio_core::testing::house::run;
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6 * b.abs().max(1.0);
    let boundary = json!([[0, 0], [8000, 0], [8000, 6000], [0, 6000]]);
    let mut s = Session::new();
    let f =
        run(&mut s, "floor", json!({"boundary": boundary, "openings": [[[1000, 1000], [2000, 1000], [2000, 2000], [1000, 2000]]]}))["id"]
            .as_u64()
            .unwrap();
    let shape = json!({"id": f, "points": [{"at": [5000, 3000], "z": -30}], "lines": [{"a": [5000, 3000], "b": [8000, 6000]}]});
    run(&mut s, "edit_shape", shape);
    let text = export(&s.model);
    // One solid: its top's planes, the same planes under them, and its sides round its outline and its opening.
    assert_eq!(of_kind(&text, "IFCFACETEDBREP").len(), 1, "one solid for the slab");
    closed(&text);
    dangling(&text);
    let q = quantities_of(&text, *of_kind(&text, "IFCSLAB").last().unwrap(), "Qto_SlabBaseQuantities");
    let depth = q["Width"];
    assert!(depth > 0.0 && near(q["NetVolume"], 47.0 * depth / 1e3) && near(q["GrossVolume"], 48.0 * depth / 1e3), "{q:?}");
    // A sloped slab: its plan area through its depth plumb.
    let mut s = Session::new();
    run(&mut s, "floor", json!({"boundary": boundary, "slope": 10, "arrow": [[0, 0], [8000, 0]]}));
    let text = export(&s.model);
    let q = quantities_of(&text, *of_kind(&text, "IFCSLAB").last().unwrap(), "Qto_SlabBaseQuantities");
    let plumb = q["Width"];
    assert!(near(q["NetVolume"], 48.0 * plumb / 1e3) && near(q["GrossVolume"], 48.0 * plumb / 1e3), "{q:?}");
}

#[test]
fn a_shaped_slab_over_a_variable_layer_has_a_level_underside_in_ifc() {
    use openarchistudio_core::testing::house::run;
    let mut s = Session::new();
    let layers =
        json!([{"function": "finish", "thickness": 10}, {"function": "substrate", "thickness": 60, "variable": true}, {"thickness": 200}]);
    run(&mut s, "type", json!({"category": "floor", "name": "Terrace", "layers": layers}));
    let boundary = json!([[0, 0], [8000, 0], [8000, 6000], [0, 6000]]);
    let f = run(&mut s, "floor", json!({"boundary": boundary, "type": "Terrace"}))["id"].as_u64().unwrap();
    run(&mut s, "edit_shape", json!({"id": f, "points": [{"at": [4000, 3000], "z": -30}]}));
    let text = export(&s.model);
    closed(&text);
    // 48 m² of 270 mm less the pyramid the drain takes out of its top: 48 m² by 30 mm over 3.
    let q = quantities_of(&text, *of_kind(&text, "IFCSLAB").last().unwrap(), "Qto_SlabBaseQuantities");
    let want = 48.0 * 0.270 - 48.0 * 0.030 / 3.0;
    assert!((q["NetVolume"] - want).abs() < 1e-6 && (q["GrossVolume"] - want).abs() < 1e-6, "{q:?}");
    // Every corner of its underside is at -270 mm.
    assert!(text.contains("IFCCARTESIANPOINT((0.,0.,-270.))") && !text.contains("IFCCARTESIANPOINT((4000.,3000.,-300.))"));
}

/// A board with a circuit of two luminaires, as `schema` writes it.
fn board_in(schema: Schema) -> String {
    use openarchistudio_core::testing::circuits::{board, lamps, make};
    let mut s = Session::new();
    let (b, d) = (board(&mut s), lamps(&mut s, 2));
    make(&mut s, json!({"devices": d, "panel": b, "name": "Lighting", "rating": 10}));
    export_as(&s.model, Origin::Internal, schema)
}

/// The entities of class `class` in `file`: their numbers and their attributes as written.
fn attributes_of(file: &str, class: &str) -> Vec<(u64, Vec<String>)> {
    let found = file.lines().filter_map(|line| {
        let (number, rest) = line.strip_prefix('#')?.split_once('=')?;
        let (name, args) = v2x3::split(rest.trim_end_matches(';'))?;
        (name == class).then(|| (number.parse().unwrap(), args.into_iter().map(str::to_string).collect()))
    });
    found.collect()
}

#[test]
fn a_board_is_ifc4x3_s_distribution_board_and_ifc4_s_electric_one() {
    // IFC4.3 deprecates IfcElectricDistributionBoard for IfcDistributionBoard, of the same attributes.
    let file = board_in(Schema::Ifc4x3);
    let boards = attributes_of(&file, "IFCDISTRIBUTIONBOARD");
    assert_eq!(boards.len(), 1, "one board");
    assert_eq!((boards[0].1.len(), boards[0].1[8].as_str()), (9, ".DISTRIBUTIONBOARD."));
    let types = attributes_of(&file, "IFCDISTRIBUTIONBOARDTYPE");
    assert_eq!(types.len(), 1, "its type object");
    assert_eq!(types[0].1.len(), 10, "{:?}", types[0].1);
    assert!(!file.contains("IFCELECTRICDISTRIBUTIONBOARD"), "the class IFC4.3 has deprecated is not written");
    // IFC4 has no other class for a board; but for the class, the two versions write a board and its type alike.
    let file = board_in(Schema::Ifc4);
    let (older, older_types) =
        (attributes_of(&file, "IFCELECTRICDISTRIBUTIONBOARD"), attributes_of(&file, "IFCELECTRICDISTRIBUTIONBOARDTYPE"));
    assert_eq!((older.len(), older_types.len()), (1, 1));
    assert_eq!((&older[0].1[2..], &older_types[0].1[2..]), (&boards[0].1[2..], &types[0].1[2..]));
    assert!(!file.contains("IFCDISTRIBUTIONBOARD("));
}

#[test]
fn a_board_is_ifc2x3_s_distribution_point_with_a_type_object() {
    let file = board_in(Schema::Ifc2x3);
    let boards = attributes_of(&file, "IFCELECTRICDISTRIBUTIONPOINT");
    assert_eq!(boards.len(), 1, "one board");
    let (number, board) = &boards[0];
    assert_eq!(board.len(), 10, "{board:?}");
    assert!(board[1].starts_with('#'), "its owner history: {board:?}");
    assert_eq!((board[8].as_str(), board[9].as_str()), (".DISTRIBUTIONBOARD.", "$"), "its function");
    // IFC2x3 has no board type: its type object is a distribution element type, and the board is typed by it.
    let types = attributes_of(&file, "IFCDISTRIBUTIONELEMENTTYPE");
    assert_eq!(types.len(), 1, "one type object");
    assert_eq!(types[0].1.len(), 9, "{:?}", types[0].1);
    assert!(types[0].1[1].starts_with('#') && types[0].1[2].contains("Distribution Board"), "{:?}", types[0].1);
    let typed = attributes_of(&file, "IFCRELDEFINESBYTYPE");
    let defines = typed.iter().find(|(_, args)| args[5] == format!("#{}", types[0].0)).expect("a type relation");
    assert_eq!(defines.1[4], format!("(#{number})"));
    assert!(!file.contains("IFCELECTRICDISTRIBUTIONBOARD"), "no IFC4 class in an IFC2x3 file");
    // The breaker is still a flow controller there; the board is not.
    let controllers = attributes_of(&file, "IFCFLOWCONTROLLER");
    assert!(controllers.iter().all(|(_, args)| !args[2].contains("Distribution Board")), "{controllers:?}");
}

#[test]
fn the_device_set_s_current_and_voltage_have_ifc2x3_s_names_there() {
    let old = board_in(Schema::Ifc2x3);
    assert!(old.contains("IFCPROPERTYSINGLEVALUE('NominalCurrent',$,IFCELECTRICCURRENTMEASURE(10.),$)"), "the breaker's");
    assert!(old.contains("IFCPROPERTYSINGLEVALUE('NominalVoltage',$,IFCELECTRICVOLTAGEMEASURE("), "a luminaire's");
    assert!(!old.contains("'RatedCurrent'") && !old.contains("'RatedVoltage'"));
    for schema in [Schema::Ifc4, Schema::Ifc4x3] {
        let new = board_in(schema);
        assert!(new.contains("'RatedCurrent'") && new.contains("'RatedVoltage'"), "{schema:?}");
        assert!(!new.contains("'NominalCurrent'") && !new.contains("'NominalVoltage'"), "{schema:?}");
    }
}
