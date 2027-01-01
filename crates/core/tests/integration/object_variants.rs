//! The architect's linked-variant and individual editing workflows.
use openarchistudio_core::{element_json, engine::Session, model::Model, object::Kind};
use serde_json::json;

#[test]
fn input_bounds_follow_each_placement_through_edits_grips_and_reload() {
    let mut s = Session::new();
    s.execute(
        "object",
        &json!({
            "name":"Screen","library_id":"studio.screen","category":"generic","types":{"Base":{}},
            "parameters":[
                {"name":"Width","value":420,"input":{"id":"width","role":"width","grip":{"origin":"start","step":5},
                    "min_expr":"Height / 4","max_expr":"Height - 80"}},
                {"name":"Height","value":1440}
            ],
            "forms":[{"profile":[[0,0],["Width",0],["Width",20],[0,20]],"to":"Height"}]
        }),
    )
    .unwrap();
    let [id, other] = [0, 2000].map(|x| s.execute("object_place", &json!({"object":"Screen","at":[x,0]})).unwrap()["id"].as_u64().unwrap());
    let info = |s: &mut Session, id: u64| s.execute("object_info", &json!({"id":id})).unwrap()["inputs"][0].clone();
    let before = info(&mut s, id);
    assert_eq!(before["input"]["max_expr"], "Height - 80");
    assert!(before["input"].get("max").is_none());
    assert_eq!(before["max"], 1360.);
    for values in [json!({"Height":480}), json!({"Width":300})] {
        assert!(s.execute("object_edit", &json!({"id":id,"values":values})).is_err());
        assert_eq!(info(&mut s, id), before);
    }
    s.execute("object_edit", &json!({"id":id,"values":{"Height":480,"Width":400}})).unwrap();
    let after = info(&mut s, id);
    assert_eq!(after["min"], 120.);
    assert_eq!(after["max"], 400.);
    assert_eq!(info(&mut s, other), before);
    let common = s.model.input_rows(&[id, other]).ranges["Width"];
    assert_eq!((common.min, common.max), (Some(360.), Some(400.)));
    let (model, skipped) = Model::read(&s.model.to_archive_json().unwrap()).unwrap();
    assert!(skipped.is_empty());
    let grip = &model.object_plan_grips(id)[0];
    assert_eq!((grip.min, grip.max), (120., 400.));
    assert_eq!(model.objects["Screen"].types.len(), 1);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(info(&mut s, id), before);
}

#[test]
fn twelve_tables_keep_identity_and_only_the_chosen_one_changes() {
    for (key, variant, width) in [("oas.table", "1200 x 800", 1200.), ("oas.studio-table", "1400 × 700", 1400.)] {
        let mut s = Session::new();
        let name = s.model.library_key(key).unwrap().unwrap().to_owned();
        let ids: Vec<_> = (0..12)
            .map(|i| {
                let placed = s.execute("object_place", &json!({"object":key,"variant":variant,"at":[i*2200,0]})).unwrap();
                placed["id"].as_u64().unwrap()
            })
            .collect();
        let before = s.model.to_json().unwrap();
        let count = s.model.objects[&name].types.len();
        let id = ids[0];
        let guid = s.model.guid(id);
        s.execute("object_edit", &json!({"id":id,"values":{"Width":1500}})).unwrap();
        assert_eq!(s.model.objects[&name].types.len(), count);
        assert_eq!(s.model.guid(id), guid);
        let (back, skipped) = Model::read(&s.model.to_json().unwrap()).unwrap();
        assert!(skipped.is_empty());
        for (i, &item) in ids.iter().enumerate() {
            let state = element_json(&back, item);
            assert_eq!(state["variant"], variant);
            assert_eq!(state["values"]["Width"], if i == 0 { 1500.0 } else { width });
        }
        if key == "oas.studio-table" {
            let request = json!({"ids":ids,"object":key,"variant":"1800 × 800"});
            let preview = s.execute("object_replace", &request).unwrap();
            assert_eq!(preview["changes"][0]["edit"]["values"]["Width"].as_f64(), Some(1500.));
            assert_eq!(preview["changes"][1]["edit"]["values"], json!({}));
            assert_eq!(element_json(&s.model, ids[1])["values"]["Width"], width);
            let mut apply = request;
            apply["apply"] = json!(true);
            let applied = s.execute("object_replace", &apply).unwrap();
            assert_eq!(preview["changes"], applied["changes"]);
            for (i, &item) in ids.iter().enumerate() {
                assert_eq!(applied["changes"][i]["edit"]["id"], item);
                assert_eq!(element_json(&s.model, item)["values"]["Width"], if i == 0 { 1500. } else { 1800. });
            }
            s.execute("undo", &json!({})).unwrap();
            assert_eq!(s.model.guid(id), guid);
            assert_eq!(element_json(&s.model, ids[1])["values"]["Width"], width);
            let schedule = s.execute("schedule", &json!({"category":"component","fields":["Width"]})).unwrap();
            let rows = schedule["rows"].as_array().unwrap();
            assert_eq!(rows.len(), 12);
            assert_eq!(rows.iter().filter(|row| row[0].as_f64() == Some(1500.)).count(), 1);
            let text = openarchistudio_core::ifc::export(&back);
            assert_eq!(text.matches("=IFCFURNITURE(").count(), 12);
            // The studio top is centred on the insertion point and 700 mm deep.
            let tops = || text.lines().filter(|s| s.contains("=IFCCARTESIANPOINTLIST3D("));
            assert_eq!(tops().filter(|s| s.contains("(750.,350.,740.)")).count(), 1);
            assert_eq!(tops().filter(|s| s.contains("(700.,350.,740.)")).count(), 11);
        }
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(s.model.to_json().unwrap(), before);
        s.execute("redo", &json!({})).unwrap();
        let impact = s.execute("object_info", &json!({"id":id})).unwrap();
        assert_eq!(impact["linked"], 12);
        assert_eq!(impact["overridden"]["Width"], 1);
        s.execute("object_edit", &json!({"id":id,"shared":true,"values":{"Width":1350}})).unwrap();
        assert_eq!(element_json(&s.model, id)["values"]["Width"], 1500.0);
        assert_eq!(element_json(&s.model, ids[1])["values"]["Width"], 1350.0);
        s.execute("object_edit", &json!({"id":id,"values":{"Width":null}})).unwrap();
        assert_eq!(element_json(&s.model, id)["values"]["Width"], 1350.0);
        assert!(s.model.elements.get(id).unwrap().params().unwrap().get("Width").is_none());
        s.execute("object_edit", &json!({"id":id,"values":{"Width":1620}})).unwrap();
        s.execute("object_edit", &json!({"id":id,"save_as":"Conference"})).unwrap();
        assert_eq!(s.model.objects[&name].types.len(), count + 1);
        assert_eq!(element_json(&s.model, id)["variant"], "Conference");
        assert_eq!(element_json(&s.model, id)["values"]["Width"], 1620.0);
        assert!(s.model.elements.get(id).unwrap().params().unwrap().get("Width").is_none());
        let saved = s.model.to_json().unwrap();
        for invalid in
            [json!({"id":id,"values":{"Width":"bad"}}), json!({"id":id,"save_as":"Conference"}), json!({"id":id,"values":{"Typo":15}})]
        {
            assert!(s.execute("object_edit", &invalid).is_err());
            assert_eq!(s.model.to_json().unwrap(), saved);
        }
    }
}

#[test]
fn window_overrides_resize_the_wall_cut_schedule_and_ifc_without_new_types() {
    for (window, variant, transom, original, door_key, door_variant) in [
        ("oas.divided-window-2x1", "1200 x 1500", "Top Transom Height", 1200., "oas.single-door", "900 x 2100"),
        ("oas.transom-window", "1500 × 1700", "Transom", 1500., "oas.rebated-door", "900 × 2100"),
    ] {
        let changed = original + 300.;
        let mut s = Session::new();
        let wall = s.execute("wall", &json!({"points":[[0,0],[40000,0]]})).unwrap()["ids"][0].clone();
        let host = wall.as_u64().unwrap();
        s.execute("type", &json!({"category":"wall","name":"Facade 350","thickness":350})).unwrap();
        let ids: Vec<_> = (0..12)
            .map(|i| {
                s.execute(
                    "object_place",
                    &json!({"object":window,"variant":variant,"wall":wall,
            "offset":2000+i*3000,"sill":800,"values":{(transom):300}}),
                )
                .unwrap()["id"]
                    .as_u64()
                    .unwrap()
            })
            .collect();
        let first = ids[0];
        let g = s.model.guid(first);
        s.execute("object_edit", &json!({"id":g,"values":{"Width":changed}})).unwrap();
        for (i, &id) in ids.iter().enumerate() {
            let e = s.model.elements.get(id).unwrap();
            let size = s.model.opening_dims(e).unwrap();
            assert_eq!(size.width, if i == 0 { changed } else { original });
            assert_eq!(e.object_ref().unwrap().1, variant);
            assert_eq!(e.params().unwrap()[transom], 300);
            assert!(s.model.opening_hole(e, 1200.).is_some());
        }
        let schedule = s.execute("schedule", &json!({"category":"window","fields":["Width","Height"]})).unwrap();
        let rows = schedule["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 12);
        assert_eq!(rows.iter().filter(|row| row[0].as_f64() == Some(changed)).count(), 1);
        let text = openarchistudio_core::ifc::export(&s.model);
        let widths: Vec<_> = text
            .lines()
            .filter(|line| line.contains("IFCWINDOW("))
            .filter_map(|line| line.split(',').nth(9)?.parse::<f64>().ok())
            .collect();
        assert_eq!(widths.len(), 12);
        assert_eq!(widths.iter().filter(|value| **value == changed).count(), 1);
        assert_eq!(widths.iter().filter(|value| **value == original).count(), 11);
        assert_eq!(text.matches("IFCRELFILLSELEMENT(").count(), 12);
        assert_eq!(text.matches("IFCRELVOIDSELEMENT(").count(), 12);
        let before = s.model.to_json().unwrap();
        assert!(s.execute("object_edit", &json!({"id":first,"values":{"Width":7500}})).is_err());
        assert_eq!(s.model.to_json().unwrap(), before);
        // Change the actual host, then reflect only the first window. Compare its
        // solid vertices in local coordinates independently of triangle winding.
        assert_ne!(s.model.thickness(s.model.wall(host).unwrap()), 350.);
        s.execute("modify", &json!({"id":host,"type":"Facade 350"})).unwrap();
        let vertices = |m: &Model, y_sign: f64| {
            let (pieces, _) = m.opening_local(m.elements.get(first).unwrap()).unwrap();
            let mut points: Vec<_> = pieces.iter().flat_map(|p| p.tris.iter().flatten()).map(|&[x, y, z]| [x, y * y_sign, z]).collect();
            points.sort_by(|a, b| a.partial_cmp(b).unwrap());
            points
        };
        let reflected = vertices(&s.model, -1.);
        assert!(reflected.iter().any(|point| point[1] != 0.));
        s.execute("flip", &json!({"ids":[first],"facing":true})).unwrap();
        s.execute("modify", &json!({"id":first,"sill":950})).unwrap();
        let door = s
            .execute(
                "object_place",
                &json!({"object":door_key,"variant":door_variant,
        "wall":wall,"offset":38000,"flip_hand":true,"values":{"Width":1050}}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        let (back, skipped) = Model::read(&s.model.to_json().unwrap()).unwrap();
        assert!(skipped.is_empty());
        assert_eq!(back.opening_dims(back.elements.get(door).unwrap()).unwrap().width, 1050.);
        assert_eq!(back.opening_dims(back.elements.get(first).unwrap()).unwrap().width, changed);
        assert_eq!(back.guid(first), g);
        assert_eq!(back.thickness(back.wall(host).unwrap()), 350.);
        assert_eq!(vertices(&back, 1.), reflected);
        assert_eq!(element_json(&back, door)["flip_hand"], true);
        for &id in &ids {
            let window = back.elements.get(id).unwrap();
            let sill = if id == first { 950. } else { 800. };
            let state = element_json(&back, id);
            assert_eq!(state["host"], json!(back.guid(host)));
            assert_eq!(state["flip_facing"], id == first);
            assert_eq!(state["sill"], sill);
            assert!(back.opening_hole(window, sill - 1.).is_none());
            let hole = back.opening_hole(window, sill).unwrap();
            assert_eq!(hole.bottom, sill);
            assert_eq!(hole.s1 - hole.s0, if id == first { changed } else { original });
        }
        // Door placement, raising the sill, flipping the window and changing the host.
        for _ in 0..4 {
            s.execute("undo", &json!({})).unwrap();
        }
        assert_eq!(s.model.to_json().unwrap(), before);
    }
}

/// Exercise mixed dimensions such as the shortest chair with the highest
/// seat. A different project material for each slot catches unused finishes.
fn check_sizes_and_materials(m: &Model, key: &str, variant: &str, has_symbol: bool) -> Result<usize, String> {
    let f = &m.objects[m.library_key(key)?.ok_or_else(|| format!("unknown object {key}"))?];
    let mut cases = vec![std::collections::BTreeMap::new()];
    let mut finishes = Vec::new();
    for p in &f.parameters {
        if p.kind == Kind::Material {
            let material = ["Concrete", "Metal", "Timber", "Glass"][finishes.len()];
            assert!(m.materials.contains_key(material));
            finishes.push((p.name.clone(), material));
            continue;
        }
        let Some(input) = &p.input else { continue };
        let (Some(min), Some(max)) = (input.min, input.max) else { continue };
        let bounds = [json!(min), json!(max)];
        let options = if input.choices.is_empty() { &bounds[..] } else { &input.choices };
        let previous = std::mem::take(&mut cases);
        for values in previous {
            for option in options {
                let mut values = values.clone();
                values.insert(p.name.clone(), option.clone());
                cases.push(values);
            }
        }
    }
    for local in &mut cases {
        for (name, material) in &finishes {
            local.insert(name.clone(), json!(material));
        }
        let values = f.values(variant, local).map_err(|e| format!("{key} {variant} {local:?}: {e}"))?;
        let pieces = f.pieces(&values).map_err(|e| format!("{key} {variant} {local:?}: {e}"))?;
        assert!(!pieces.is_empty(), "{key} {variant} {local:?}");
        for piece in &pieces {
            assert!(piece.top > piece.bottom && !piece.tris.is_empty(), "{key} {variant} {local:?}");
            assert!(piece.tris.iter().flatten().flatten().all(|n| n.is_finite()), "{key} {variant} {local:?}");
        }
        // These starter parts are designed to meet at faces. Disjoint bounding boxes
        // also rule out collisions for the chamfered pieces, without running a boolean cut.
        let shapes = f.shapes(&values);
        assert_eq!(shapes.len(), pieces.len(), "{key} {variant} {local:?}");
        for (i, a) in shapes.iter().enumerate() {
            for b in &shapes[..i] {
                assert!(
                    (0..3).any(|axis| a.max[axis].min(b.max[axis]) - a.min[axis].max(b.min[axis]) <= 1e-6),
                    "{key} {variant} {local:?}: parts {} and {} overlap",
                    a.index,
                    b.index
                );
            }
        }
        for (name, material) in &finishes {
            assert!(pieces.iter().any(|p| p.material == *material), "{key} {variant} {name} {local:?}");
        }
        if has_symbol {
            assert!(!f.marks(&values)?.is_empty(), "{key} {variant} {local:?}");
        }
    }
    Ok(cases.len())
}

#[test]
fn starter_objects_have_stable_fields_limits_and_rebuild_from_project_data() {
    let mut cases = 0;
    let mut s = Session::new();
    for key in ["oas.studio-table", "oas.shelf", "oas.rebated-door", "oas.transom-window"] {
        let name = s.model.library_key(key).unwrap().unwrap();
        let f = &s.model.objects[name];
        assert_eq!(f.library_id, key);
        f.check(&|n| s.model.materials.contains_key(n)).unwrap();
        for variant in f.types.keys() {
            cases += check_sizes_and_materials(&s.model, key, variant, f.category.hosted()).unwrap();
            let vals = f.values(variant, &Default::default()).unwrap();
            assert!(!f.pieces(&vals).unwrap().is_empty());
            if f.category.hosted() {
                assert!(!f.marks(&vals).unwrap().is_empty())
            }
        }
    }
    assert_eq!(cases, 248);
    let id =
        s.execute("object_place", &json!({"object":"oas.shelf","at":[0,0],"values":{"width":1450,"thickness":22}})).unwrap()["id"].clone();
    assert!(s.execute("object_edit", &json!({"id":id,"values":{"thickness":19}})).is_err());
    assert!(s.execute("object_edit", &json!({"id":id,"values":{"width":1801}})).is_err());
    assert!(s.execute("object_edit", &json!({"id":id,"values":{"Width":900,"width":1200}})).is_err());
    assert_eq!(s.execute("object_info", &json!({"id":id})).unwrap()["local"]["Width"], 1450);
    let (model, warnings) = Model::read(&s.model.to_json().unwrap()).unwrap();
    assert!(warnings.is_empty());
    assert_eq!(model.objects["Wall Shelf"], s.model.objects["Wall Shelf"]);
}

#[test]
fn replacement_tracks_shared_fields_by_guid_across_renames_and_refuses_a_name_collision() {
    let mut s = Session::new();
    let code = "6f1c2a3b-4d5e-4f60-8a71-92b3c4d5e6f7";
    let span = "11112222-3333-4444-8555-666677778888";
    let other = "41112222-3333-4444-8555-666677778888";
    for (name, label, tag, guid) in [("Source", "Code", "Tag", code), ("Target", "Code", "Марка", code), ("Other", "Lot", "Tag", other)]
    {
        s.execute(
            "object",
            &json!({"name":name,"library_id":format!("studio.{name}"),"types":{"Base":{}},
            "parameters":[{"name":label,"kind":"text","value":"","instance":true,"shared":guid,"input":{"id":"code"}},
                          {"name":tag,"kind":"text","value":"","instance":true,"input":{"id":"tag"}},
                          {"name":"Span","kind":"length","value":750,"shared":span}],
            "forms":[{"profile":[[0,0],["Span",0],["Span",300],[0,300]],"to":40}]}),
        )
        .unwrap();
    }
    let placed =
        s.execute("object_place", &json!({"object":"Source","at":[0,0],"values":{"Code":"B-04","Tag":"Ш-02","Span":890}})).unwrap();
    let id = placed["id"].as_u64().unwrap();
    let identity = s.model.guid(id);
    let before = s.model.to_json().unwrap();
    let conflict = json!({"ids":[id],"object":"Other"});
    let warning = s.execute("object_replace", &conflict).unwrap();
    assert_eq!(warning["changes"][0]["unmapped"], json!(["Code"]));
    assert!(s.execute("object_replace", &json!({"ids":[id],"object":"Other","apply":true})).is_err());
    assert_eq!(s.model.to_json().unwrap(), before);
    let result = s.execute("object_replace", &json!({"ids":[id],"object":"Target","apply":true})).unwrap();
    assert_eq!(result["unmapped"], 0);
    let (back, skipped) = Model::read(&s.model.to_archive_json().unwrap()).unwrap();
    assert!(skipped.is_empty());
    assert_eq!(back.guid(id), identity);
    let placement = element_json(&back, id);
    assert_eq!(placement["values"]["Марка"], "Ш-02");
    assert_eq!(placement["values"]["Code"], "B-04");
    assert_eq!(placement["values"]["Span"], 890.);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.model.to_json().unwrap(), before);
}

#[test]
fn replace_in_one_step_uses_source_identity_and_retains_dimensions() {
    let mut s = Session::new();
    let source = "0ec2c5bd-3637-4c45-87df-826c8bd94f03";
    for (name, key, field) in [("Recovered", format!("pln.{source}.0000"), "Width"), ("Actual", format!("gsm.{source}"), "Span")] {
        s.execute(
            "object",
            &json!({"name":name,"library_id":key,"types":{"Base":{}},
            "parameters":[{"name":field,"value":800,"input":{"id":"width","role":"width"}}],
            "forms":[{"profile":[[0,0],[field,0],[field,300],[0,300]],"to":40}]}),
        )
        .unwrap();
    }
    let ids: Vec<_> = (0..2)
        .map(|i| {
            s.execute("object_place", &json!({"object":"Recovered","at":[i*2000,0],"values":{"width":900+i*100}})).unwrap()["id"].clone()
        })
        .collect();
    let before = s.model.to_json().unwrap();
    let preview = s.execute("object_replace", &json!({"ids":ids})).unwrap();
    assert_eq!(preview["changes"][0]["edit"]["values"]["Span"], 900);
    assert_eq!(s.model.to_json().unwrap(), before);
    s.execute("object_replace", &json!({"ids":ids,"apply":true})).unwrap();
    for (i, id) in ids.iter().enumerate() {
        let current = s.execute("object_info", &json!({"id":id})).unwrap();
        assert_eq!(current["object"], "Actual");
        assert_eq!(current["local"]["Span"], 900 + i * 100);
    }
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.model.to_json().unwrap(), before);
}

#[test]
fn saving_an_incomplete_project_preserves_the_original_and_its_object_guids() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new();
    let id = s.execute("object_place", &json!({"object":"oas.studio-table","at":[0,0],"values":{"width":1660}})).unwrap()["id"].to_string();
    let schedule = s
        .execute(
            "schedule",
            &json!({"name":"Furniture","category":"components",
        "fields":["Object","Width"],"sort":["Object"],
        "filters":[{"field":"Object","op":"equals","value":"Studio Table"}]}),
        )
        .unwrap()["id"]
        .to_string();
    let path = dir.path().join("source.arch");
    let copy = dir.path().join("copy.arch");
    let mut data: serde_json::Value = serde_json::from_str(&s.model.to_json().unwrap()).unwrap();
    data["unknown_object_settings"] = json!({"retained_in_original":1});
    let guid = data["elements"][&id]["guid"].clone();
    let bytes = serde_json::to_vec(&data).unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let reply = s.execute("open", &json!({"path":path,"discard_current":true})).unwrap();
    assert_eq!(reply["left_out_count"], 1);
    assert!(s.execute("save", &json!({})).is_err());
    assert!(s.execute("save", &json!({"path":path})).is_err());
    s.execute("save", &json!({"path":copy})).unwrap();
    s.execute("save", &json!({})).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert!(s.execute("open", &json!({"path":copy})).unwrap().get("left_out").is_none());
    let reopened: serde_json::Value = serde_json::from_str(&s.model.to_json().unwrap()).unwrap();
    assert_eq!(reopened["elements"][&id]["guid"], guid);
    let table = &reopened["elements"][&schedule];
    assert_eq!(table["fields"][0]["name"], "Object");
    assert_eq!(table["sort"][0]["field"], "Object");
    assert_eq!(table["filters"][0]["field"], "Object");
    assert_eq!(reopened["elements"][&id]["values"], data["elements"][&id]["values"]);
    assert!(reopened.get("families").is_none());
}

#[test]
fn compact_archive_embeds_placed_and_customized_objects_and_restores_every_part_id() {
    let mut s = Session::new();
    s.execute("object_place", &json!({"object":"oas.studio-table","at":[0,0]})).unwrap();
    let size = s.model.objects["Wall Shelf"].types.keys().next().unwrap().clone();
    s.execute("object_edit", &json!({"object":"oas.shelf","variant":size,"values":{"width":1450},"shared":true})).unwrap();
    let text = s.model.to_archive_json().unwrap();
    let mut data: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(data["format"], 25);
    assert!(data.get("families").is_none());
    assert!(data["objects"]["Studio Table"]["inputs"].is_array());
    assert!(data["objects"]["Wall Shelf"]["variants"].is_object());
    assert!(data["objects"]["Chair"].is_null());
    assert_eq!(data["catalog_refs"]["Chair"]["id"], "oas.chair");
    assert!(text.len() < s.model.to_json().unwrap().len());
    let (restored, omitted) = Model::read(&text).unwrap();
    assert!(omitted.is_empty(), "{omitted:?}");
    assert_eq!(s.model.to_json().unwrap(), restored.to_json().unwrap());
    let revision = data["catalog_refs"]["Chair"]["revision"].take();
    data["catalog_refs"]["Chair"]["revision"] = json!("unknown");
    let (missing, omitted) = Model::read(&data.to_string()).unwrap();
    assert!(omitted.iter().any(|e| e.contains("Chair")));
    assert!(!missing.objects.contains_key("Chair"));
    assert!(missing.library_in_step());
    let mut copy: serde_json::Value = serde_json::from_str(&missing.to_archive_json().unwrap()).unwrap();
    assert_eq!(copy["catalog_refs"], data["catalog_refs"]);
    assert_eq!(copy["library"], data["library"]);
    let mut invalid = data.clone();
    invalid["catalog_refs"]["Chair"]["parts"][0] = data["catalog_refs"]["Chair"]["parts"][1].clone();
    assert!(Model::read(&invalid.to_string()).is_err());
    let mut growing = missing.clone();
    growing.next_id = data["catalog_refs"]["Chair"]["parts"][0][0].as_u64().unwrap();
    let reserved = growing.next_id;
    assert!(growing.fresh_id() > reserved);
    let (mut reopened, warnings) = Model::read(&missing.to_json().unwrap()).unwrap();
    assert_eq!(warnings, omitted);
    assert_eq!(reopened.to_archive_json().unwrap(), missing.to_archive_json().unwrap());
    copy["catalog_refs"]["Chair"]["revision"] = revision;
    let (available, warnings) = Model::read(&copy.to_string()).unwrap();
    assert!(warnings.is_empty());
    assert_eq!(available.to_json().unwrap(), restored.to_json().unwrap());
    reopened.objects.insert("Chair".into(), restored.objects["Chair"].clone());
    reopened.sync_library();
    assert!(reopened.catalog_refs.is_empty());
    assert!(Model::read(&reopened.to_archive_json().unwrap()).unwrap().1.is_empty());
}

#[test]
fn the_inputs_choose_what_a_form_is_made_of() {
    let mut s = Session::new();
    let object = |formula: &str| {
        json!({"name":"Post","category":"generic","types":{"A":{}},
            "parameters":[{"name":"Width","instance":true,"value":400}, {"name":"Painted","kind":"yesno","instance":true,"value":true},
                {"name":"Finish","kind":"material","instance":true,"value":"Brick"}, {"name":"Body","kind":"material","value":"Concrete"}],
            "locals":[{"name":"Bare","kind":"material","formula":"if(Width > 500, Body, 0)"},
                {"name":"Coat","kind":"material","formula":formula}],
            "forms":[{"profile":[[0,0],["Width",0],["Width",100],[0,100]],"to":100,"material":"Coat"}]})
    };
    s.execute("object", &object("if(Painted, Finish, Bare)")).unwrap();
    let made_of = |s: &Session, sizes: serde_json::Value| {
        let f = &s.model.objects["Post"];
        let pieces = f.pieces(&f.values("A", &serde_json::from_value(sizes).unwrap()).unwrap()).unwrap();
        pieces[0].material.clone()
    };
    let named = |s: &Session, name: &str| s.model.objects["Post"].parameters.iter().find(|p| p.name == name).unwrap().value.clone();
    assert_eq!(json!(made_of(&s, json!({}))), named(&s, "Finish"));
    assert_eq!(made_of(&s, json!({"Painted":false})), "");
    assert_eq!(json!(made_of(&s, json!({"Painted":false,"Width":600}))), named(&s, "Body"));
    // A choice is no material's name, and a new name of an input reaches it.
    s.execute("component", &json!({"object":"Post","at":[0,0]})).unwrap();
    s.model.check().unwrap();
    assert!(!s.model.objects["Post"].materials().contains(&"Coat"));
    let mut renamed = s.model.objects["Post"].clone();
    renamed.rename_parameter("Finish", "Paint");
    assert_eq!(serde_json::to_value(&renamed.locals[1].formula).unwrap(), "if(Painted, Paint, Bare)");
    for (bad, why) in [
        ("if(Painted, Finish, Width)", "`Width` isn't a parameter that holds a material"),
        ("if(Painted, Finish, 1)", "or 0 for none"),
        ("if(Painted, Finish)", "or 0 for none"),
        ("Coat", "`Coat` isn't a parameter that holds a material"),
        ("if(Finish, Body, 0) + 1", "or 0 for none"),
        ("if(Depth > 1, Body, 0)", "Depth"),
    ] {
        let error = s.execute("object", &object(bad)).unwrap_err();
        assert!(error.contains(why), "{bad}: {error}");
    }
}

#[test]
fn an_object_says_whether_its_plan_draws_its_forms_beside_its_symbols() {
    use openarchistudio_core::render::{self, Prim};
    let mut s = Session::new();
    let object = |forms: serde_json::Value| {
        json!({"name":"Sign","category":"generic","types":{"A":{}},"options":{"plan_forms":forms},
            "parameters":[{"name":"Tilted","kind":"yesno","instance":true,"value":false}],
            "forms":[{"profile":[[0,0],[1000,0],[1000,1000],[0,1000]],"to":500}],
            "symbols":[{"line":[[100,100],[900,900]],"visible":"not(Tilted)"}]})
    };
    s.execute("object", &object(json!("Tilted"))).unwrap();
    let id = s.execute("component", &json!({"object":"Sign","at":[0,0]})).unwrap()["id"].as_u64().unwrap();
    let level = s.model.levels()[0].0;
    let view = render::View { scale: 0.2, cx: 500.0, cy: 500.0, width: 400, height: 400, angle: 0.0 };
    // Whether its square outline and its diagonal are drawn.
    let drawn = |s: &Session| {
        let d = render::draw(&s.model, level, view);
        let own = d.prims.iter().zip(&d.owners).filter(|(_, o)| **o == Some(id)).map(|(p, _)| p);
        let sides: Vec<bool> = own
            .filter_map(|p| match p {
                Prim::Line { pts, .. } => Some(pts.windows(2).any(|w| (w[0].0 - w[1].0).abs() > 1.0 && (w[0].1 - w[1].1).abs() > 1.0)),
                _ => None,
            })
            .collect();
        [sides.contains(&false), sides.contains(&true)]
    };
    assert_eq!(drawn(&s), [false, true]);
    s.execute("object_edit", &json!({"id":id,"values":{"Tilted":true}})).unwrap();
    assert_eq!(drawn(&s), [true, false]);
    // Without its say, both are drawn.
    s.execute("object_edit", &json!({"id":id,"values":{"Tilted":false}})).unwrap();
    s.execute("object", &object(json!(null))).unwrap();
    assert_eq!(drawn(&s), [true, true]);
    assert!(s.execute("object", &object(json!("Leaning"))).unwrap_err().contains("plan_forms"));
    // The name of the parameter it reads may change.
    s.execute("object", &object(json!("Tilted"))).unwrap();
    let mut f = s.model.objects["Sign"].clone();
    f.rename_parameter("Tilted", "Leaning");
    assert_eq!(f.options_json()["plan_forms"], "Leaning");
}

#[test]
fn plan_points_report_only_active_source_ids_in_model_coordinates() {
    let mut s = Session::new();
    s.execute(
        "object_load",
        &json!({"objects":[{
            "name":"Bracket","category":"generic","variants":{"A":{}},
            "inputs":[{"name":"Extra","kind":"yesno","value":false,"instance":true}],
            "plan":[{"line":[[0,0],[100,0]]}],
            "plan_points":[{"at":[10,20],"source_id":7,"visible":"Extra"},{"at":[90,15],"source_id":8},{"at":[0,0]}]
        }]}),
    )
    .unwrap();
    let id = s.execute("object_place", &json!({"object":"Bracket","at":[1000,2000],"mirrored":true})).unwrap()["id"].clone();
    let info = |s: &mut Session| s.execute("object_info", &json!({"id":id})).unwrap()["plan_points"].clone();
    let fixed = info(&mut s);
    assert_eq!(fixed, json!([{"at":[1090.0,1985.0],"source_id":8},{"at":[1000.0,2000.0]}]));
    s.execute("object_edit", &json!({"id":id,"values":{"Extra":true}})).unwrap();
    let all = info(&mut s);
    assert_eq!(all[0], json!({"at":[1010.0,1980.0],"source_id":7}));
    assert_eq!(&all.as_array().unwrap()[1..], fixed.as_array().unwrap());
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(info(&mut s), fixed);
    s.execute("redo", &json!({})).unwrap();
    assert_eq!(info(&mut s), all);
    let (reopened, skipped) = Model::read(&s.model.to_archive_json().unwrap()).unwrap();
    assert!(skipped.is_empty());
    assert_eq!(json!(reopened.object_plan_points(id.as_u64().unwrap())), all);
}

#[test]
fn plan_grips_use_local_axes_and_keep_the_insertion_point() {
    use openarchistudio_core::geom::P2;
    let mut s = Session::new();
    let placed = s
        .execute("object_place", &json!({"object":"oas.shelf","variant":"900 × 300","at":[1000,2000],"angle":90,"mirrored":true}))
        .unwrap();
    let id = placed["id"].as_u64().unwrap();
    let handles = s.model.object_plan_grips(id);
    assert_eq!(handles.len(), 3);
    let depth = handles.iter().find(|h| h.input == "depth").unwrap();
    assert!((depth.at - P2(700., 2000.)).dot(depth.at - P2(700., 2000.)) < 1e-8);
    let (length, _, back) = depth.preview(P2(-76., 50.));
    assert_eq!(length, 380.);
    assert_eq!(back, P2(1000., 2000.));
    assert_eq!(depth.preview(P2(-900., 0.)).0, 600.);
    assert_eq!(depth.preview(P2(900., 0.)).0, 150.);
    s.execute("object_edit", &json!({"id":id,"values":{"depth":length}})).unwrap();
    let (reopened, skipped) = Model::read(&s.model.to_archive_json().unwrap()).unwrap();
    assert!(skipped.is_empty());
    let handles = reopened.object_plan_grips(id);
    let width = handles.iter().find(|h| h.input == "width" && h.outward.1 > 0.).unwrap();
    assert_eq!(width.preview(P2(0., 51.)).0, 1000.);
    assert_eq!(width.at, P2(810., 2450.));
    assert_eq!(s.execute("object_info", &json!({"id":id})).unwrap()["grips"].as_array().unwrap().len(), 3);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.model.object_plan_grips(id).iter().find(|h| h.input == "depth").unwrap().value, 300.);
}

#[test]
fn opening_jamb_edits_fit_imported_details_without_changing_the_variant() {
    let mut s = Session::new();
    s.execute(
        "object",
        &json!({
            "name":"Lantern","library_id":"pln.lantern.sample","category":"window","types":{"Base":{}},
            "parameters":[
                {"name":"Width","value":1600,"input":{"id":"a"}},
                {"name":"Height","value":1900,"input":{"id":"b"}},
                {"name":"Inset","value":540,"input":{"id":"inset","hidden":"1","max_expr":"Rise - 100"}},
                {"name":"Rise","value":650,"input":{"id":"rise","hidden":"1","max_expr":"Width / 2"}},
                {"name":"Rail","value":300,"input":{"id":"rail","hidden":"1","max_expr":"Height / 2"}}
            ],
            "forms":[{"plane":"xz","profile":[["-Width / 2",0],["Width / 2",0],[0,"Height"]],"from":0,"to":40}]
        }),
    )
    .unwrap();
    let wall = s.execute("wall", &json!({"points":[[0,0],[9000,0]],"height":3500})).unwrap()["ids"][0].clone();
    let [id, other] = [2300, 6200]
        .map(|offset| s.execute("object_place", &json!({"object":"Lantern","wall":wall,"offset":offset})).unwrap()["id"].as_u64().unwrap());
    let original = element_json(&s.model, id);
    let neighbour = element_json(&s.model, other);
    for edit in [
        json!({"id":id,"keep_head":true,"values":{"a":1400}}),
        json!({"id":id,"keep_head":true,"jamb":"end","values":{"b":1700}}),
        json!({"id":id,"keep_head":true,"values":{"b":0}}),
    ] {
        assert!(s.execute("object_edit", &edit).is_err());
        assert_eq!(element_json(&s.model, id), original);
    }
    let before = original["sill"].as_f64().unwrap();
    s.execute("object_edit", &json!({"id":id,"keep_head":true,"values":{"b":1700}})).unwrap();
    assert_eq!(element_json(&s.model, id)["sill"], before + 200.);
    s.execute("object_edit", &json!({"id":id,"keep_head":true,"values":{"b":null}})).unwrap();
    assert_eq!(element_json(&s.model, id), original);
    assert!(s.execute("object_edit", &json!({"id":id,"values":{"a":1000,"rise":600}})).is_err());
    s.execute("object_edit", &json!({"id":id,"jamb":"end","values":{"a":1000}})).unwrap();
    let info = s.execute("object_info", &json!({"id":id})).unwrap();
    assert_eq!(info["local"]["Rise"], 500.);
    assert_eq!(info["local"]["Inset"], 400.);
    assert!(info["local"].get("Rail").is_none());
    assert_eq!(element_json(&s.model, other), neighbour);
    let (model, skipped) = Model::read(&s.model.to_archive_json().unwrap()).unwrap();
    assert!(skipped.is_empty());
    assert_eq!(element_json(&model, id), element_json(&s.model, id));
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(element_json(&s.model, id), original);
}

#[test]
fn opening_jamb_edits_keep_the_opposite_edge_and_validate_as_one_change() {
    let mut s = Session::new();
    let wall = s.execute("wall", &json!({"points":[[4000,6000],[4000,0]],"height":3500})).unwrap()["ids"][0].clone();
    let [id, neighbour] = [2200, 3700].map(|offset| {
        s.execute(
            "object_place",
            &json!({"object":"oas.transom-window","variant":"1500 × 1700","wall":wall,
                "offset":offset,"sill":800,"flip_hand":true,"flip_facing":true}),
        )
        .unwrap()["id"]
            .as_u64()
            .unwrap()
    });
    let before = s.model.to_json().unwrap();
    let other = element_json(&s.model, neighbour);
    let info = s.execute("object_info", &json!({"id":id})).unwrap();
    let handles = &info["grips"];
    assert_eq!(handles[0]["jamb"], "start");
    assert_eq!(handles[1]["jamb"], "end");
    assert_eq!(handles[0]["centered"], false);
    assert_eq!(handles[0]["max"], 3000.);
    assert_eq!(handles[1]["max"], 1500.);
    for edit in [
        json!({"id":id,"jamb":"end","values":{"width":1700}}),
        json!({"id":id,"jamb":"left","values":{"width":1400}}),
        json!({"id":id,"jamb":"start","values":{"height":1800}}),
        json!({"id":id,"jamb":"start","values":{"width":1400,"height":1800}}),
        json!({"id":id,"jamb":"start","values":{"width":1400},"shared":true}),
    ] {
        assert!(s.execute("object_edit", &edit).is_err(), "{edit}");
    }
    assert_eq!(s.model.to_json().unwrap(), before);
    let fixed = s.model.object_plan_grips(id)[1].at;
    let width = handles[0]["input"].as_str().unwrap();
    s.execute("object_edit", &json!({"id":id,"jamb":handles[0]["jamb"],"values":{(width):1700}})).unwrap();
    let edited = element_json(&s.model, id);
    assert_eq!(edited["offset"], 2100.);
    assert_eq!(edited["sill"], 800.);
    assert_eq!(edited["flip_facing"], true);
    assert_eq!(edited["flip_hand"], true);
    assert_eq!(s.model.object_plan_grips(id)[1].at, fixed);
    assert_eq!(element_json(&s.model, neighbour), other);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.model.to_json().unwrap(), before);
    // Typing the same input without choosing a jamb keeps the insertion point.
    s.execute("object_edit", &json!({"id":id,"values":{(width):1400}})).unwrap();
    assert_eq!(element_json(&s.model, id)["offset"], 2200.);
    s.execute("object_edit", &json!({"id":id,"jamb":"start","values":{(width):null}})).unwrap();
    assert_eq!(element_json(&s.model, id)["offset"], 2150.);
    assert_eq!(s.model.object_plan_grips(id)[0].value, 1500.);
    assert!(s.execute("object_info", &json!({"id":id})).unwrap()["local"].get("Width").is_none());
}

#[test]
fn opening_jamb_edits_keep_the_far_edge_with_a_mirrored_insertion_offset() {
    let mut s = Session::new();
    s.execute(
        "object",
        &json!({"name":"Offset pane","library_id":"local.offset-pane","category":"window","types":{"Base":{}},
            "ref_planes":[{"name":"Insert","start":[120,0,0],"end":[120,1000,0],"up":[0,0,1000],"defines_origin":true}],
            "parameters":[{"name":"Width","value":1000,
                "input":{"id":"span","role":"width","min":500,"max":1800,"grip":{"origin":"center","step":10}}},
                {"name":"Height","value":1200}],
            "forms":[{"plane":"xz","profile":[["-(Width) / 2",0],["Width / 2",0],["Width / 2","Height"],["-(Width) / 2","Height"]],
                "from":-30,"to":30}]}),
    )
    .unwrap();
    let wall = s.execute("wall", &json!({"points":[[0,0],[7200,0]],"height":3500})).unwrap()["ids"][0].clone();
    for (offset, hand) in [(2000., false), (5000., true)] {
        let id = s
            .execute("object_place", &json!({"object":"local.offset-pane","wall":wall,"offset":offset,"sill":800,"flip_hand":hand}))
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        let centre = offset + if hand { 120. } else { -120. };
        let original = s.model.object_plan_grips(id);
        assert_eq!(original[0].at.0, centre - 500.);
        assert_eq!(original[1].at.0, centre + 500.);
        for (index, sign) in [(0, -1.), (1, 1.)] {
            let grip = s.model.opening_jamb_grip(id, sign).unwrap();
            s.execute("object_edit", &grip.jamb_edit(id, sign, 1200.)).unwrap();
            let moved = s.model.object_plan_grips(id);
            assert_eq!(moved[1 - index].at, original[1 - index].at);
            assert_eq!(moved[index].at.0, original[index].at.0 + sign * 200.);
            assert_eq!(element_json(&s.model, id)["offset"], offset + sign * 100.);
            s.execute("undo", &json!({})).unwrap();
        }
    }
}

#[test]
fn library_validation_reserves_only_the_first_accepted_definition() {
    let mut s = Session::new();
    let before = s.model.to_json().unwrap();
    let valid = json!({"name":"Rail","category":"generic","variants":{"A":{}},
        "body":[{"profile":[[0,0],[100,0],[100,20],[0,20]],"to":80}]});
    let mut invalid = valid.clone();
    invalid["body"][0]["to"] = json!("NoSuchInput");
    let objects = json!([invalid, valid, valid]);
    assert!(s.execute("object_load", &json!({"objects":objects})).is_err());
    assert_eq!(s.model.to_json().unwrap(), before);
    let load = s.execute("object_load", &json!({"objects":objects,"skip_failed":true})).unwrap();
    assert_eq!(load["loaded"], json!(["Rail"]));
    assert_eq!(load["skipped"].as_array().unwrap().len(), 2);
    assert!(load["skipped"][0]["issues"][0].as_str().unwrap().contains("NoSuchInput"));
    assert!(load["skipped"][1]["issues"][0].as_str().unwrap().contains("multiple definitions"));
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.model.to_json().unwrap(), before);
}

#[test]
fn library_validation_delivers_each_inventory_row_and_error_in_source_order() {
    use openarchistudio_core::files;
    use serde_json::Value;
    let s = Session::new();
    let mut report = files::starter_collection(&s.model).unwrap();
    let rows = report["entries"].as_array_mut().unwrap();
    rows[0]["features"] = json!({});
    rows[1]["definition"] = json!({});
    rows[2].as_object_mut().unwrap().remove("definition");
    rows[9]["definition"] = Value::Null;
    let mut serial = rows.clone();
    let mut expected = Vec::new();
    for row in &mut serial {
        let result = row.get("definition").is_some().then(|| files::check_library_entry(&s.model, row, &Value::Null));
        expected.push((row["path"].clone(), result.map(|r| r.map(|f| f.library_id))));
    }
    let thread = std::thread::current().id();
    let mut received = Vec::new();
    files::check_library_entries(&s.model, rows, &Value::Null, None, |row, result| {
        assert_eq!(std::thread::current().id(), thread);
        received.push((row["path"].clone(), result.map(|r| r.map(|f| f.library_id))));
        Ok(())
    })
    .unwrap();
    assert_eq!(received, expected);
    assert_eq!(*rows, serial);
    assert!(rows[0]["features"]["initial"].is_object());
    assert!(matches!(received[1].1, Some(Err(_))));
    assert!(received[2].1.is_none());
    assert!(matches!(received[9].1, Some(Err(_))));
}

#[test]
fn library_validation_stops_delivery_on_cancel_or_the_first_consumer_error() {
    use openarchistudio_core::files;
    use std::sync::atomic::{AtomicBool, Ordering};
    let s = Session::new();
    for interrupt in [false, true] {
        let stop = AtomicBool::new(false);
        let mut rows = vec![json!({"definition":{}}); 16];
        let mut delivered = 0;
        let result = files::check_library_entries(&s.model, &mut rows, &json!({}), Some(&stop), |_, validation| {
            assert!(matches!(validation, Some(Err(_))));
            delivered += 1;
            if interrupt {
                stop.store(true, Ordering::Relaxed);
                Ok(())
            } else {
                Err(format!("row {delivered}"))
            }
        });
        assert_eq!(result.unwrap_err(), if interrupt { "cancelled" } else { "row 1" });
        assert_eq!(delivered, 1);
    }
}

#[test]
fn starter_collection_keeps_project_materials_after_a_drawing_language_change() {
    use openarchistudio_core::language::Language;
    for (original, drawings) in [(Language::English, "ru"), (Language::Russian, "de")] {
        let mut s = Session::new();
        s.model = std::sync::Arc::new(Model::new_in("Studio", original));
        let materials = s.model.materials.clone();
        s.execute("language", &json!({"code":drawings})).unwrap();
        let result = s.execute("library_import", &json!({"collection":"starter"})).unwrap();
        assert_eq!(result["skipped"], json!([]));
        assert_eq!(result["loaded"].as_array().unwrap().len(), 20);
        assert_eq!(s.model.materials, materials);
        let name = s.model.library_key("oas.three-drawers").unwrap().unwrap();
        assert!(s.model.objects[name].materials().contains(&original.word("Timber")));
    }
}

#[test]
fn starter_collection_needs_no_external_reader_and_uses_project_materials() {
    use openarchistudio_core::language::Language;
    let mut s = Session::new();
    s.model = std::sync::Arc::new(Model::new_in("Проба", Language::Russian));
    let p = json!({"collection":"starter"});
    let n = s.model.objects.len();
    let preview = s.execute("library_scan", &p).unwrap();
    assert_eq!(preview["totals"]["converted"], 20, "{}", preview["totals"]);
    assert_eq!(s.model.objects.len(), n);
    let response = s.execute("library_import", &p).unwrap();
    assert_eq!(response["loaded"].as_array().unwrap().len(), 20);
    assert_eq!(s.model.objects.len(), n + 20);
    assert!(s.execute("library_import", &json!({"collection":"starter","paths":[]})).is_err());
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.model.objects.len(), n);
}
