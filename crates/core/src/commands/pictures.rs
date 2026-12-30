//! Pictures of a view and what a schedule, a takeoff and an object's preview show.

use super::*;

/// An object drawn on its own: its `type` standing in a model of its own — in a wall `wall_thickness`
/// mm thick if it's a door's or a window's, on a floor of its own footprint if it isn't — and that
/// model drawn by [`render_view`]. Nothing of this project's is touched and nothing is left in it:
/// what a preview costs the project is nothing, no element and no undo step.
pub(super) fn object_preview(s: &mut Session, p: &Value) -> R {
    let c = "render";
    let query = string(c, p, "object")?.ok_or_else(|| bad(c, "`object` is required to preview a variant"))?;
    let name = s.model.library_key(&query)?.ok_or_else(|| bad(c, format!("there's no object `{query}`")))?.to_owned();
    let object = s.model.objects[&name].clone();
    let ty = string(c, p, "variant")?.unwrap_or_else(|| object.types.keys().next().cloned().unwrap_or_default());
    if ty.is_empty() {
        return Err(bad(c, format!("object `{name}` has no variant to draw")));
    }
    if !object.types.contains_key(&ty) {
        let types: Vec<&str> = object.types.keys().map(String::as_str).collect();
        return Err(bad(c, format!("object `{name}` has no variant `{ty}` (available options include {})", types.join(", "))));
    }
    let mut mode = string(c, p, "mode")?.unwrap_or_else(|| "3d".into());
    if !matches!(mode.as_str(), "3d" | "plan" | "elevation") {
        return Err(bad(c, format!("`mode` is 3d, plan or elevation, not `{mode}`")));
    }
    // An annotation object (and a title block) is a drawing: its preview is the plan, at its own millimetres.
    if object.is_paper() {
        mode = "plan".into();
    }
    let wall = num(c, p, "wall_thickness")?.unwrap_or_else(|| {
        if object.category.hosted() {
            s.model.preview_walls(&name, None).get(&ty).copied().unwrap_or(crate::object::DEFAULT_WALL)
        } else {
            crate::object::DEFAULT_WALL
        }
    });
    if wall <= 0.0 || wall >= MAX_COORD {
        return Err(bad(c, format!("`wall_thickness` must be mm above zero and up to {MAX_COORD}, got {wall}")));
    }
    // What its type comes to, so the host is sized to the opening it makes.
    let values = object.values_in(&ty, &BTreeMap::new(), wall).map_err(|e| bad(c, format!("object `{name}` variant `{ty}`: {e}")))?;
    let number = |what: &str| match values.get(what) {
        Some(crate::object::Val::Number(x)) => Some(*x),
        _ => None,
    };
    // A model of its own, holding the project's materials so what's drawn looks as it would here.
    let mut scratch = Session::new();
    {
        let m = scratch.model_mut();
        m.preview_library(&s.model);
        // The preview stands the object at its own size: an annotation's paper scaling is a view's, not a preview's.
        let mut shown = object.clone();
        if shown.is_paper() {
            shown.scale_with_view = false;
        }
        // A title block is shown on its paper as an annotation symbol is, until sheets take it (stage 2 of the title block
        // objects plan).
        if shown.paper(&ty).is_some() {
            shown.category = crate::object::Category::Annotation;
            (shown.drawing_area, shown.folding_marks) = (None, true);
        }
        m.objects.insert(name.clone(), shown);
        m.adopt_materials();
    }
    let made = |r: R, what: &str| r.map_err(|e| bad(c, format!("{what}: {e}")));
    if object.category.hosted() {
        // A wall as thick as asked, long and tall enough for the opening to stand whole in it.
        let width = number(crate::object::WIDTH).unwrap_or(1000.0);
        let height = number(crate::object::HEIGHT).unwrap_or(2100.0);
        let span = (width * 2.0 + 1000.0).max(4000.0);
        let sill = if object.category == crate::object::Category::Window { number(crate::object::SILL).unwrap_or(900.) } else { 0. };
        let tall = (height + sill.max(0.) + 900.).max(3000.);
        made(
            scratch.execute("type", &json!({"category": "wall", "name": "Object Preview Wall", "thickness": wall})),
            "a wall of that thickness",
        )?;
        made(
            scratch.execute(
                "wall",
                &json!({"points": [[-span / 2.0, 0.0], [span / 2.0, 0.0]], "type": "Object Preview Wall", "height": tall}),
            ),
            "a wall for it to stand in",
        )?;
        let kind = if object.category == crate::object::Category::Door { "door" } else { "window" };
        made(scratch.execute(kind, &json!({"at": [0.0, 0.0], "object": name, "variant": ty})), "the opening")?;
    } else if let Some(P2(w, h)) = object.paper(&ty) {
        // A title block on a sheet of its own paper, its 0,0 the paper's corner.
        made(
            scratch.execute(
                "sheet",
                &json!({"number": "PREVIEW", "name": "Title Block Preview", "size": format!("{w} x {h}"), "title_block": "none"}),
            ),
            "a sheet of its paper",
        )?;
        made(
            scratch.execute("annotation", &json!({"object": name, "variant": ty, "sheet": "PREVIEW", "at": [0.0, 0.0]})),
            "the title block",
        )?;
    } else if object.is_paper() {
        // Its symbols on a sheet of paper, where a millimetre of the object is a millimetre of the sheet.
        made(
            scratch
                .execute("sheet", &json!({"number": "PREVIEW", "name": "Annotation Preview", "size": "100 x 100", "title_block": "none"})),
            "a sheet",
        )?;
        let [lo, _hi] = crate::object::annotation::bounds(&object, &values).ok().flatten().unwrap_or([P2(0.0, 0.0), P2(100.0, 50.0)]);
        made(
            scratch.execute("annotation", &json!({"object": name, "variant": ty, "sheet": "PREVIEW", "at": [30.0 - lo.0, 40.0 - lo.1]})),
            "the annotation",
        )?;
    } else {
        // A floor over its own footprint, so it stands on something and the picture has a ground.
        let mut box_ = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for shape in object.shapes(&values) {
            box_[0] = box_[0].min(shape.min[0]);
            box_[1] = box_[1].min(shape.min[1]);
            box_[2] = box_[2].max(shape.max[0]);
            box_[3] = box_[3].max(shape.max[1]);
        }
        if !box_[0].is_finite() || box_[2] < box_[0] || box_[3] < box_[1] {
            box_ = [-1000.0, -1000.0, 1000.0, 1000.0];
        }
        // The component stands by its insertion point, its object's origin, at the project's (O1).
        let [ox, oy, _] = object.origin();
        box_ = [box_[0] - ox, box_[1] - oy, box_[2] - ox, box_[3] - oy];
        let pad = 500.0;
        let (x0, y0, x1, y1) = (box_[0] - pad, box_[1] - pad, box_[2] + pad, box_[3] + pad);
        made(scratch.execute("floor", &json!({"boundary": [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]})), "a floor under it")?;
        made(scratch.execute("component", &json!({"object": name, "variant": ty, "at": [0.0, 0.0]})), "the component")?;
    }
    // What the picture is of, without what the preview doesn't take: `render` draws this model,
    // from where the mode asks.
    let mut q = p.clone();
    if let Some(o) = q.as_object_mut() {
        for key in ["object", "variant", "mode", "wall_thickness", "ceiling", "eye_elevation"] {
            o.remove(key);
        }
        match mode.as_str() {
            "plan" => {
                for key in ["view", "azimuth", "elevation"] {
                    o.remove(key);
                }
                if object.is_paper() {
                    o.insert("view".into(), json!("PREVIEW"));
                }
            }
            // Front-on: as seen from the north (+y), level with the model.
            "elevation" => {
                o.insert("view".into(), json!("{3D}"));
                o.insert("azimuth".into(), json!(90.0));
                o.insert("elevation".into(), json!(0.0));
            }
            _ => {
                o.insert("view".into(), json!("{3D}"));
            }
        }
    }
    let mut reply = render_view(&mut scratch, &q)?;
    reply["view"] = json!(name);
    reply["kind"] = json!(format!("object {mode} preview"));
    reply["object"] = json!(name);
    reply["variant"] = json!(ty);
    reply["mode"] = json!(mode);
    Ok(reply)
}

pub(super) fn render_view(s: &mut Session, p: &Value) -> R {
    let c = "render";
    // Object previews use a temporary project and leave the open project untouched.
    if ["object", "variant", "mode", "wall_thickness"].iter().any(|k| p.get(*k).is_some_and(|v| !v.is_null())) {
        return object_preview(s, p);
    }
    // What its links build is in the picture.
    let seen = s.seen();
    let m = &*seen;
    let side = |key: &str, default: usize| count_opt(c, p, key, default).map(|n| n.clamp(16, 8192) as u32);
    let (w, h) = (side("width", 1600)?, side("height", 1000)?);
    let (w3, h3) = (w.min(view3d::MAX_SIDE), h.min(view3d::MAX_SIDE));
    let view = p.get("view");
    // A 3D view: the default `{3D}`, or any view named or id'd as one (a camera view made with `camera`). Its own camera
    // stands the picture where it looks from; the default fitted over the model when it has none.
    let three_d = match view {
        Some(Value::String(v)) if v.eq_ignore_ascii_case("{3D}") || v.eq_ignore_ascii_case("3D") => Some(m.default_3d()),
        Some(Value::String(v)) if Guid::parse(v).is_none() => {
            m.elements.iter().find_map(|(id, e)| matches!(e, Element::View3D(v3) if v3.name == *v).then_some(*id)).map(Some)
        }
        Some(v) => v
            .as_u64()
            .or_else(|| serde_json::from_value::<Guid>(v.clone()).ok().and_then(|g| m.elements.id(g)))
            .filter(|id| matches!(m.elements.get(id), Some(Element::View3D(_))))
            .map(Some),
        _ => None,
    };
    // A 3D document owns its projection and its annotations. The orbit
    // renderer would drop both its isolation and its drawing elements.
    if let Some(Some(id)) = three_d
        && let Some(Element::View3D(v)) = m.elements.get(id)
        && v.document.is_some()
    {
        let d =
            sheet::draw_view(m, id, v.graphics.scale.unwrap_or(100.)).ok_or_else(|| bad(c, format!("{} has nothing to draw", v.name)))?;
        if let Some(path) = string(c, p, "path")?
            && ext(Path::new(&path)) == "svg"
        {
            write_plan(&d, Path::new(&path))?;
            return Ok(with_notes(
                json!({"path":path,"width":d.view.width,"height":d.view.height,"view":v.name,"kind":"3D document"}),
                &d.notes,
            ));
        }
        let info = with_notes(json!({"width":w,"height":h,"view":v.name,"kind":"3D document"}), &d.notes);
        return png_reply(c, p, render::fitted_png(&d, w, h)?, info);
    }
    if let Some(three) = three_d {
        let (azimuth, elevation) = (num(c, p, "azimuth")?.unwrap_or(view3d::AZIMUTH), num(c, p, "elevation")?.unwrap_or(view3d::ELEVATION));
        // As the view asked for says: what it hides, its filters and template, its section box.
        let look = Look::of_3d_view(m, three);
        let scene = view3d::Scene::for_look(m, &look);
        let look = scene.look_in_stories(&look);

        // Through the view's lens, if it's in perspective, and from as high as the eye is put.
        let held = three.and_then(|v| match m.elements.get(v) {
            Some(Element::View3D(v3)) => Some(v3.clone()),
            _ => None,
        });
        let lens = held.as_ref().and_then(View3D::lens);
        let name = held.as_ref().map_or_else(|| "{3D}".to_string(), |v| v.name.clone());
        let camera = held.as_ref().and_then(|v| v.camera);
        // A camera view is seen from its eye at its target through its lens; the default is fitted over the model.
        let fitted = held
            .as_ref()
            .and_then(|v| view3d::placed_camera(v, w3, h3))
            .unwrap_or_else(|| scene.fit_from(view3d::Camera { lens, ..scene.fit_in(azimuth, elevation, w3, h3, &look) }, &look));
        let cam = match (num(c, p, "eye_elevation")?, lens) {
            (Some(z), Some(_)) if z.is_finite() && z.abs() <= MAX_COORD => fitted.with_eye_elevation(z),
            (Some(z), Some(_)) => return Err(bad(c, format!("`eye_elevation`: {z} mm is not a usable height"))),
            (Some(_), None) => return Err(bad(c, "a parallel 3D view has no eye to raise: turn it to perspective first (`perspective`)")),
            (None, _) => fitted,
        };
        let mut image = scene.render_in(&cam, &[], &look);
        // What its section box cuts, filled.
        if look.section_box().is_some()
            && let Some(source) = view3d::CapSource::for_look_cancellable(m, &look, &|| false)
        {
            image.capped(&cam, &source.caps_in(m, three.or_else(|| m.default_3d()), &look), &[], &look);
        }
        // Its background where nothing is drawn.
        if let Some(v) = &held {
            crate::view3d::background::paint(&v.background, &mut image, &m.images, &cam);
        }
        // Its dimensions, over the picture.
        if let Some(v) = three {
            crate::dims3d::paint(&mut image, &crate::dims3d::marks(m, v, &cam, &look, crate::dims3d::SCREEN));
        }
        let png = image.png().map_err(|e| bad(c, e))?;
        return png_reply(
            c,
            p,
            png,
            json!({"width": w3, "height": h3, "view": name, "kind": "3D view", "azimuth": cam.azimuth, "elevation": cam.elevation,
                "lens": lens, "eye_elevation": cam.eye_elevation(), "eye": camera.map(|c| c.eye), "target": camera.map(|c| c.target)}),
        );
    }
    // A section or elevation, by name or id.
    let named = |id: &Id, v: &Section| view.and_then(Value::as_str) == Some(v.name.as_str()) || view.and_then(Value::as_u64) == Some(*id);
    let cut = m.elements.iter().find_map(|(id, e)| match e {
        Element::Section(v) | Element::Elevation(v) if named(id, v) => Some((*id, v.name.clone(), e.category())),
        _ => None,
    });
    if let Some((id, name, kind)) = cut {
        let (png, notes) =
            render::section_png_noted(m, id, render::saved_window(m, id, w3, h3).unwrap_or_else(|| render::section_fit(m, id, w3, h3)))
                .map_err(|e| bad(c, e))?;
        return png_reply(c, p, png, with_notes(json!({"width": w3, "height": h3, "view": name, "kind": kind}), &notes));
    }
    // A rebar detail, by name or id: drawn as a sheet draws it, at its scale.
    let detail = m.elements.iter().find_map(|(id, e)| match e {
        Element::RebarDetail(rd) if view.and_then(Value::as_str) == Some(rd.name.as_str()) || view.and_then(Value::as_u64) == Some(*id) => {
            Some((*id, rd.name.clone(), rd.scale))
        }
        _ => None,
    });
    if let Some((id, name, scale)) = detail {
        let d = sheet::draw_view(m, id, scale).ok_or_else(|| bad(c, format!("{name} has nothing to draw")))?;
        let info = with_notes(json!({"width": d.view.width, "height": d.view.height, "view": name, "kind": "rebar detail"}), &d.notes);
        return png_reply(c, p, render::png(&d)?, info);
    }
    // A detail view, by name or id: a fragment of a plan, a section or an elevation.
    let callout = m.elements.iter().find_map(|(id, e)| match e {
        Element::DetailView(v) if view.and_then(Value::as_str) == Some(v.name.as_str()) || view.and_then(Value::as_u64) == Some(*id) => {
            Some((*id, v.name.clone()))
        }
        _ => None,
    });
    if let Some((id, name)) = callout {
        let fitted = render::detail_fit(m, id, w, h);
        let kind = if m.plan_level(id).is_some() { "detail plan" } else { "detail section" };
        return match string(c, p, "path")? {
            Some(path) if ext(Path::new(&path)) == "svg" && m.plan_level(id).is_some() => {
                let d = render::detail(m, id, fitted);
                let path = PathBuf::from(path);
                write_plan(&d, &path)?;
                Ok(with_notes(json!({"path": path, "width": w, "height": h, "view": name, "kind": kind}), &d.notes))
            }
            _ if m.plan_level(id).is_some() => {
                let d = render::detail(m, id, fitted);
                png_reply(
                    c,
                    p,
                    render::png(&d).map_err(|e| bad(c, e))?,
                    with_notes(json!({"width": w, "height": h, "view": name, "kind": kind}), &d.notes),
                )
            }
            _ => {
                let (png, notes) = render::section_png_noted(m, id, fitted).map_err(|e| bad(c, e))?;
                png_reply(c, p, png, with_notes(json!({"width": w, "height": h, "view": name, "kind": kind}), &notes))
            }
        };
    }
    // A sheet, by number, name or id, unless a level is called that.
    let level = match view {
        None => true,
        Some(Value::String(n)) => m.levels().iter().any(|(_, l)| l.name == *n),
        Some(v) => v.as_u64().is_some_and(|id| m.level(id).is_some()),
    };
    let paper_of = if level {
        None
    } else {
        view.and_then(|v| v.as_u64().or_else(|| m.sheet_numbered(v.as_str()?))).and_then(|id| {
            let sh = m.sheet(id)?;
            Some((id, sh.number.clone(), sh.paper()?))
        })
    };
    if let Some((id, number, size)) = paper_of {
        let d = sheet::draw(m, id).ok_or_else(|| bad(c, format!("sheet {number} can't be drawn")))?;
        let info = with_notes(json!({"width": d.view.width, "height": d.view.height, "view": number, "kind": "sheet"}), &d.notes);
        if let Some(path) = string(c, p, "path")?.filter(|path| ext(Path::new(path)) == "pdf") {
            std::fs::write(&path, pdf::pdf(&[(&d, size)])).map_err(|e| bad(c, format!("{path}: {e}")))?;
            return Ok(with_notes(json!({"path": path, "view": info["view"], "kind": "sheet"}), &d.notes));
        }
        return png_reply(c, p, render::png(&d)?, info);
    }
    let (level, plan) = plan_param(c, m, p, "view")?;
    let plan = plan.unwrap_or(level);
    let name = m.view_name(plan).unwrap_or_default();
    let (d, kind) = match flag(c, p, "ceiling")? {
        true => (render::ceiling_plan(m, plan, w, h), "ceiling plan"),
        false => (render::plan(m, plan, w, h), "plan"),
    };
    match string(c, p, "path")? {
        Some(path) => {
            let path = PathBuf::from(path);
            write_plan(&d, &path)?;
            Ok(with_notes(json!({"path": path, "width": w, "height": h, "view": name, "kind": kind}), &d.notes))
        }
        None => {
            Ok(with_notes(json!({"pngBase64": base64(&render::png(&d)?), "width": w, "height": h, "view": name, "kind": kind}), &d.notes))
        }
    }
}

/// `reply` with what the drawing could not draw as asked (`notes`), when it could not.
pub(super) fn with_notes(mut reply: Value, notes: &[String]) -> Value {
    if !notes.is_empty() {
        reply["notes"] = json!(notes);
    }
    reply
}

pub(super) fn schedule(s: &mut Session, p: &Value) -> R {
    let c = "schedule";
    // A steel template is this same call, a schedule of bars, with its fields, filters and sort filled in where the call gives none.
    let template = choice(c, p, "template", &["steel_list", "steel_summary", "materials_summary"], "")?;
    if template == "materials_summary" {
        return quantities::materials_summary(s, p);
    }
    if !template.is_empty() {
        let m = &s.model;
        if string(c, p, "category")?.is_some_and(|k| category(&k) != "rebar") {
            return Err(bad(c, format!("`{template}` is a schedule of rebars")));
        }
        let host = if absent(p.get("host")) { None } else { Some(element_id(c, m, &p["host"])?) };
        let level = if absent(p.get("level")) { None } else { Some(level_param(c, m, p, "level")?) };
        let level = level.and_then(|l| match m.elements.get(l) {
            Some(Element::Level(l)) => Some(l.name.clone()),
            _ => None,
        });
        let t = crate::steel::template(m, template, host, level.as_deref(), choice(c, p, "show", &["count", "weight", "both"], "both")?);
        let mut q = p.as_object().cloned().unwrap_or_default();
        for key in ["template", "host", "level", "show"] {
            q.remove(key);
        }
        q.entry("name").or_insert_with(|| json!(t.name));
        q.insert("category".into(), json!("rebar"));
        q.entry("fields").or_insert_with(|| serde_json::to_value(&t.fields).unwrap_or_default());
        q.entry("filters").or_insert_with(|| serde_json::to_value(&t.filters).unwrap_or_default());
        q.entry("sort").or_insert_with(|| serde_json::to_value(&t.sort).unwrap_or_default());
        q.entry("grouped").or_insert_with(|| json!(true));
        return schedule(s, &Value::Object(q));
    }
    let m = &s.model;
    let name = string(c, p, "name")?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    let cat = match string(c, p, "category")? {
        Some(k) if !schedule::categories().contains(&category(&k).as_str()) && category(&k) != schedule::MULTI => {
            return Err(bad(
                c,
                format!("`{k}` isn't a category schedules are of; there are: {}, {}", schedule::categories().join(", "), schedule::MULTI),
            ));
        }
        k => k.map(|k| category(&k)),
    };
    let builtin = schedule::builtin(name.as_deref(), cat.as_deref());
    let found = name.as_deref().and_then(|n| schedule::named(m, n)).or_else(|| builtin.and_then(|(_, n)| schedule::named(m, n)));
    let mut sc = match (found, builtin, &name, &cat) {
        (Some(id), ..) => match m.elements.get(id) {
            Some(Element::Schedule(sc)) => sc.clone(),
            _ => return Err(bad(c, format!("element {id} isn't a schedule"))),
        },
        (None, Some((of, n)), _, _) => Schedule { name: m.language.word(n).to_string(), of: of.to_string(), ..Schedule::default() },
        (None, None, Some(n), Some(k)) => Schedule { name: n.clone(), of: k.clone(), ..Schedule::default() },
        (None, None, Some(n), None) => return Err(bad(c, format!("there's no schedule `{n}`; a new one needs `category` too"))),
        (None, None, None, Some(k)) => Schedule { of: k.clone(), ..Schedule::default() },
        (None, None, None, None) => return Err(bad(c, "`name` or `category` is required")),
    };
    // A schedule that stands for one every project has is its category's standard from then on, renamed or not.
    if builtin.is_some() {
        sc.standard = true;
    }
    if let Some(k) = cat.as_deref().filter(|k| *k != category(&sc.of)) {
        return Err(bad(c, format!("`{}` schedules {}s, not {k}s; make another for those", sc.name, sc.of)));
    }
    // Each given, replaced whole: a field or a sort field by its name alone, or in full.
    let named = |key: &str, by: &str| -> Result<Option<Value>, String> {
        match p.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Array(list)) => {
                Ok(Some(Value::Array(list.iter().map(|v| if v.is_string() { json!({by: v}) } else { v.clone() }).collect())))
            }
            Some(v) => Err(bad(c, format!("`{key}` is a list, not {v}"))),
        }
    };
    fn read<T: serde::de::DeserializeOwned>(key: &str, v: Value) -> Result<T, String> {
        serde_json::from_value(v).map_err(|e| bad("schedule", format!("`{key}`: {e}")))
    }
    let mut changed = false;
    // A multi-category one's categories, as elements name theirs; `[]`, every built one.
    if let Some(v) = p.get("categories").filter(|v| !v.is_null()) {
        let given: Vec<String> = read("categories", v.clone())?;
        (sc.categories, changed) = (given.iter().map(|k| category(k)).collect(), true);
    }
    if let Some(v) = named("fields", "name")? {
        (sc.fields, changed) = (read("fields", v)?, true);
    }
    if let Some(v) = named("filters", "field")? {
        (sc.filters, changed) = (read("filters", v)?, true);
    }
    if let Some(v) = named("sort", "field")? {
        (sc.sort, changed) = (read("sort", v)?, true);
    }
    if let Some(v) = p.get("grouped").filter(|v| !v.is_null()) {
        (sc.grouped, changed) = (v.as_bool().ok_or_else(|| bad(c, format!("`grouped` is true or false, not {v}")))?, true);
    }
    // A new one is made whatever it's given.
    let changed = changed || (found.is_none() && builtin.is_none());
    let id = match (found, changed) {
        (Some(id), true) => {
            s.model_mut().elements.insert(id, Element::Schedule(sc.clone()));
            Some(id)
        }
        (None, true) if !sc.name.is_empty() => Some(s.model_mut().insert(Element::Schedule(sc.clone()))),
        (None, true) => None,
        (id, false) => id,
    };
    let m = &s.model;
    // Sound before its table is made; and a file only for one the model keeps.
    crate::schedule::check(m, &sc).map_err(|e| bad(c, e))?;
    let t = crate::schedule::table(m, &sc).map_err(|e| bad(c, e))?;
    if let Some(path) = string(c, p, "path")? {
        if changed {
            m.check().map_err(|e| bad(c, e))?;
        }
        // A workbook for a path ending .xlsx, else CSV.
        let bytes = if path.to_lowercase().ends_with(".xlsx") {
            let sheet = if sc.name.is_empty() { category(&sc.of) } else { sc.name.clone() };
            crate::schedule::to_xlsx(&t, &sheet)
        } else {
            crate::schedule::to_csv(&t).into_bytes()
        };
        std::fs::write(&path, bytes).map_err(|e| bad(c, format!("{path}: {e}")))?;
    }
    let columns: Vec<String> = t.columns.iter().map(|col| crate::schedule::heading(Units::Millimetres, col)).collect();
    let available: Vec<String> = crate::schedule::fields(m, &category(&sc.of)).into_iter().map(|(n, _)| n).collect();
    let mut out = json!({"id": id, "name": sc.name, "category": category(&sc.of), "columns": columns, "rows": t.rows, "elements": t.ids, "available": available});
    if category(&sc.of) == schedule::MULTI {
        out["categories"] = json!(schedule::listed(&sc));
    }
    if let Some(totals) = t.totals {
        out["totals"] = json!(totals);
    }
    Ok(out)
}

/// A takeoff's reply: what a `takeoff` or `refresh_takeoff` call returns.
pub(super) fn takeoff_reply(m: &Model, id: Option<Id>, sc: &Schedule, ev: &crate::takeoff::Eval) -> Value {
    let spec = sc.takeoff.clone().unwrap_or_default();
    let categories: Vec<String> = if spec.categories.is_empty() {
        crate::takeoff::CATEGORIES.iter().map(|c| (*c).to_string()).collect()
    } else {
        spec.categories.clone()
    };
    let table = ev.table();
    let columns: Vec<String> = table.columns.iter().map(|col| schedule::heading(m.units, col)).collect();
    json!({
        "id": id,
        "name": sc.name,
        "category": sc.category(),
        "categories": categories,
        "by": spec.by.name(),
        "waste": spec.waste,
        "columns": columns,
        "rows": ev.rows.iter().map(crate::takeoff::Row::json).collect::<Vec<Value>>(),
        "totals": ev.total(),
        "warnings": ev.warnings,
    })
}

/// The takeoff `id`, or the one named `name`, and its spec.
pub(super) fn found_takeoff(c: &str, m: &Model, p: &Value) -> Result<Option<(Id, Schedule)>, String> {
    let found = match p.get("id").filter(|v| !absent(Some(v))) {
        Some(v) => Some(element_id(c, m, v)?),
        None => string(c, p, "name")?.as_deref().and_then(|n| schedule::named(m, n)),
    };
    let Some(id) = found else { return Ok(None) };
    match m.elements.get(id) {
        Some(Element::Schedule(sc)) if sc.takeoff.is_some() => Ok(Some((id, sc.clone()))),
        Some(Element::Schedule(_)) => Err(bad(c, format!("element {id} is a schedule, not a material takeoff"))),
        Some(e) => Err(bad(c, format!("element {id} is a {}, not a material takeoff", e.category()))),
        None => Err(bad(c, format!("there's no element {id}"))),
    }
}

pub(super) fn takeoff(s: &mut Session, p: &Value) -> R {
    let c = "takeoff";
    only(c, p, &["id", "name", "category", "categories", "by", "waste", "level", "path"])?;
    let m = &s.model;
    let found = found_takeoff(c, m, p)?;
    let mut spec = found.as_ref().map(|(_, sc)| sc.takeoff.clone().unwrap_or_default()).unwrap_or_default();
    // What it counts: `category` names one, `categories` a list; none, all of them, and on an existing takeoff what it has.
    let mut named: Option<Vec<String>> = None;
    if let Some(v) = p.get("categories").filter(|v| !absent(Some(v))) {
        let list = v
            .as_array()
            .filter(|a| a.len() <= crate::takeoff::CATEGORIES.len())
            .ok_or_else(|| bad(c, format!("`categories` is a list of up to {} names", crate::takeoff::CATEGORIES.len())))?;
        let mut out = Vec::new();
        for v in list {
            let k = v.as_str().map(category).filter(|k| crate::takeoff::CATEGORIES.contains(&k.as_str()));
            out.push(k.ok_or_else(|| bad(c, format!("`categories` takes {}, got {v}", crate::takeoff::CATEGORIES.join(", "))))?);
        }
        named = Some(out);
    }
    if let Some(k) = string(c, p, "category")? {
        let k = category(&k);
        if !crate::takeoff::CATEGORIES.contains(&k.as_str()) {
            return Err(bad(c, format!("`category` takes {}, got `{k}`", crate::takeoff::CATEGORIES.join(", "))));
        }
        if let Some(list) = &named
            && list.len() != 1
        {
            return Err(bad(c, "give `category` or `categories`, not both"));
        }
        named = Some(vec![k]);
    }
    if let Some(list) = named {
        spec.categories = list;
    }
    if let Some(by) = string(c, p, "by")? {
        spec.by = crate::takeoff::By::from_name(&by).ok_or_else(|| bad(c, format!("`by` is material, layer or type, not `{by}`")))?;
    }
    if let Some(waste) = num(c, p, "waste")? {
        if !(0.0..=crate::takeoff::MAX_WASTE).contains(&waste) {
            return Err(bad(c, format!("`waste` is a percent from 0 to {}, not {waste}", crate::takeoff::MAX_WASTE)));
        }
        spec.waste = waste;
    }
    if !absent(p.get("level")) {
        spec.level = Some(level_param(c, m, p, "level")?);
    }
    let name = string(c, p, "name")?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    let mut sc = match &found {
        Some((_, sc)) => sc.clone(),
        None => {
            Schedule { name: name.clone().unwrap_or_else(|| crate::takeoff::free_name(m)), of: "takeoff".into(), ..Schedule::default() }
        }
    };
    if let Some(name) = name {
        sc.name = name;
    }
    if sc.name.trim().is_empty() {
        return Err(bad(c, "a takeoff needs a `name`"));
    }
    sc.takeoff = Some(spec.clone());
    let id = match found {
        Some((id, _)) => {
            s.model_mut().elements.insert(id, Element::Schedule(sc.clone()));
            id
        }
        None => s.model_mut().insert(Element::Schedule(sc.clone())),
    };
    let m = &s.model;
    schedule::check(m, &sc).map_err(|e| bad(c, e))?;
    let ev = crate::takeoff::eval(m, &spec).map_err(|e| bad(c, e))?;
    let path = string(c, p, "path")?;
    if let Some(path) = &path {
        bars::write_table(c, path, &ev.table(), &sc.name)?;
    }
    let mut out = takeoff_reply(m, Some(id), &sc, &ev);
    out["path"] = path.map_or(Value::Null, Value::String);
    Ok(out)
}

pub(super) fn refresh_takeoff(s: &mut Session, p: &Value) -> R {
    let c = "refresh_takeoff";
    only(c, p, &["id", "name", "path"])?;
    let name = string(c, p, "name")?;
    if p.get("id").is_none() && name.is_none() {
        return Err(bad(c, "`id` or `name` is required"));
    }
    let m = &s.model;
    let Some((id, sc)) = found_takeoff(c, m, p)? else {
        return Err(bad(c, "there's no such material takeoff; `takeoff` makes one"));
    };
    let Some(spec) = &sc.takeoff else {
        return Err(bad(c, format!("element {id} isn't a material takeoff")));
    };
    let ev = crate::takeoff::eval(m, spec).map_err(|e| bad(c, e))?;
    let path = string(c, p, "path")?;
    if let Some(path) = &path {
        bars::write_table(c, path, &ev.table(), &sc.name)?;
    }
    let mut out = takeoff_reply(m, Some(id), &sc, &ev);
    out["path"] = path.map_or(Value::Null, Value::String);
    Ok(out)
}

/// A list of category names, as `key` gives them: each as views draw it.
pub(super) fn drawn_categories(c: &str, p: &Value, key: &str) -> Result<Vec<String>, String> {
    let list = match p.get(key) {
        v if absent(v) => return Ok(Vec::new()),
        Some(Value::Array(a)) if a.len() <= graphics::MAX_ENTRIES => a,
        Some(v) => return Err(bad(c, format!("`{key}` is a list of categories, [\"walls\", \"rooms\"…], not {v}"))),
        None => return Ok(Vec::new()),
    };
    list.iter()
        .map(|v| v.as_str().ok_or_else(|| bad(c, format!("`{key}`: {v} is not a category"))).and_then(|n| drawn_category(c, n)))
        .collect()
}

/// The category `given` names, if views draw it.
pub(super) fn drawn_category(c: &str, given: &str) -> Result<String, String> {
    let name = category(given);
    if graphics::drawn(&name) {
        Ok(name)
    } else {
        Err(bad(
            c,
            format!(
                "`{given}` isn't a category views draw; there are: {}",
                graphics::MODEL
                    .iter()
                    .chain(&graphics::ANNOTATION)
                    .chain(&graphics::SCANS)
                    .chain(&graphics::IMPORTED)
                    .copied()
                    .chain([graphics::COMPONENT])
                    .chain(graphics::SUBCATEGORIES.iter().map(|s| s.key))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ))
    }
}

/// A list of element ids, as `key` gives them: elements of the model that views draw.
pub(super) fn drawn_elements(c: &str, m: &Model, p: &Value, key: &str) -> Result<Vec<Guid>, String> {
    let list = match p.get(key) {
        v if absent(v) => return Ok(Vec::new()),
        Some(Value::Array(a)) if a.len() <= graphics::MAX_ENTRIES => a,
        Some(v) => return Err(bad(c, format!("`{key}` is a list of element ids, not {v}"))),
        None => return Ok(Vec::new()),
    };
    list.iter()
        .map(|v| {
            serde_json::from_value::<Guid>(v.clone())
                .map_err(|_| bad(c, format!("`{key}`: {v} is not an element id or GUID")))
                .and_then(|id| drawn_element(c, m, id))
        })
        .collect()
}

/// `id`'s GUID if it's an element views draw.
pub(super) fn drawn_element(c: &str, m: &Model, id: impl Key) -> Result<Guid, String> {
    match m.elements.get(id) {
        None => Err(bad(c, format!("no element {id}"))),
        Some(e) if !graphics::draws(m, e) => {
            Err(bad(c, format!("element {} is a {}, and views don't draw those", m.shown(id), e.category())))
        }
        Some(_) => Ok(m.guid(id)),
    }
}

/// `over` merged into what `key` of `from` holds, as JSON Merge Patch does: the override that comes
/// of it.
pub(super) fn merged_override(c: &str, what: &str, from: Option<&Override>, patch: &Value) -> Result<Override, String> {
    let mut now = serde_json::to_value(from.cloned().unwrap_or_default()).unwrap_or_default();
    merge(&mut now, patch);
    serde_json::from_value(now).map_err(|e| bad(c, format!("{what}: {e}")))
}

/// A view owns its sun. An explicit patch may copy only the angles while keeping
/// the target's shadow visibility, strength and outline.
pub(super) fn edited_sun(c: &str, p: &Value, mut sun: graphics::Sun) -> Result<graphics::Sun, String> {
    if let Some(patch) = p.get("sun") {
        if patch.is_null() {
            return Ok(Default::default());
        }
        let mut now = json!(sun);
        merge(&mut now, patch);
        sun = serde_json::from_value(now).map_err(|e| bad(c, format!("sun: {e}")))?;
        sun.check().map_err(|e| bad(c, e))?;
    }
    Ok(sun)
}

/// The changes `p` asks of graphics `g`, made: hiding and showing categories and elements,
/// overrides, filters and the template to follow. Whether it changed any. A template's are its
/// categories' and its filters' alone.
pub(super) fn edit_graphics(c: &str, m: &Model, p: &Value, g: &mut Graphics, of_template: bool) -> Result<(), String> {
    let given = |k: &str| !absent(p.get(k));
    if of_template && ["zoom", "zoom_fit", "zoom_ignore", "rotation"].iter().any(|k| p.get(k).is_some()) {
        return Err(bad(c, "the initial window belongs to an individual view"));
    }
    let views_own = ["hide_elements", "show_elements", "elements", "layers", "orientation"];
    if of_template && let Some(k) = views_own.iter().find(|k| given(k)).or(p.get("template").map(|_| &"template")) {
        return Err(bad(c, format!("`{k}` is a view's own; a template holds categories, filters, a phase and design options")));
    }
    // The template the view will follow once this call is done: one named, or none, in the same call, rules.
    let template_then = match p.get("template") {
        Some(Value::Null) => None,
        Some(Value::String(n)) => Some(n.clone()),
        _ => g.template.clone(),
    };
    let controlled = template_then.as_ref().and_then(|n| m.view_templates.get(n));
    let follows = |group: Group| controlled.filter(|t| t.controls.contains(&group)).map(|_| template_then.clone().unwrap_or_default());
    let touches_categories = ["hide", "show", "categories"].iter().any(|k| given(k));
    let touches_filters = given("filters");
    let touches_phase = p.get("phase").is_some() || p.get("phase_filter").is_some();
    let touches_options = given("options");
    if !flag(c, p, "reset")? {
        for (touches, group, what) in [
            (touches_categories, Group::Categories, "categories"),
            (touches_filters, Group::Filters, "filters"),
            (touches_phase, Group::Phase, "phase and phase filter"),
            (touches_options, Group::Options, "design options"),
            (p.get("background_grid").is_some(), Group::BackgroundGrid, "background grids"),
        ] {
            if touches && let Some(t) = follows(group) {
                return Err(bad(
                    c,
                    format!("its {what} follow view template `{t}`; change the template, or `template: null` to stop following it"),
                ));
            }
        }
    }
    if flag(c, p, "reset")? {
        *g = Graphics::default();
    }
    if of_template && (p.get("model_options").is_some() || p.get("view_code").is_some() || p.get("view_name_from_source").is_some()) {
        return Err(bad(c, "model view options and view ID belong to a view"));
    }
    if let Some(value) = p.get("model_options") {
        g.model_options_id = serde_json::from_value(value.clone()).map_err(|_| bad(c, "expected a combination GUID or null"))?;
        m.model_options.check_id(g.model_options_id).map_err(|e| bad(c, e))?;
    }
    if p.get("view_name_from_source").is_some() {
        g.view_name_from_source = flag(c, p, "view_name_from_source")?;
    }
    if let Some(value) = p.get("stories_3d") {
        if of_template {
            return Err(bad(c, "stories_3d belongs to an individual 3D view"));
        }
        g.stories_3d = serde_json::from_value(value.clone()).map_err(|e| bad(c, format!("stories_3d: {e}")))?;
    }
    if let Some(value) = p.get("dimension_format") {
        if of_template {
            return Err(bad(c, "dimension format belongs to an individual view"));
        }
        g.dimension_format = serde_json::from_value(value.clone()).map_err(|e| bad(c, format!("dimension_format: {e}")))?;
    }
    if let Some(value) = p.get("view_code") {
        g.view_code = serde_json::from_value(value.clone()).map_err(|_| bad(c, "expected a view ID or null"))?;
    }
    if let Some(v) = p.get("zoom") {
        g.zoom = serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("zoom: {e}")))?;
    }
    if let Some(a) = angle_param(c, p, "rotation")? {
        g.rotation = a;
    }
    if let Some(fit) = optional_flag(c, p, "zoom_fit")? {
        g.zoom_fit = fit;
    }
    if let Some(ignore) = optional_flag(c, p, "zoom_ignore")? {
        g.zoom_ignore = ignore;
    }
    match p.get("orientation") {
        v if absent(v) => {}
        Some(Value::String(o)) if o == "project_north" || o == "project" => g.orientation = graphics::Orientation::ProjectNorth,
        Some(Value::String(o)) if o == "true_north" || o == "true" => g.orientation = graphics::Orientation::TrueNorth,
        Some(v) => return Err(bad(c, format!("`orientation` is project_north or true_north, not {v}"))),
        None => {}
    }
    if let Some(value) = p.get("structure") {
        if of_template {
            return Err(bad(c, "structural display belongs to an individual view"));
        }
        g.structure = serde_json::from_value(value.clone()).map_err(|e| bad(c, format!("structure: {e}")))?;
    }
    if let Some(patch) = p.get("projection") {
        if patch.is_null() {
            g.projection = Default::default();
        } else {
            let mut now = json!(g.projection);
            merge(&mut now, patch);
            g.projection = serde_json::from_value(now).map_err(|e| bad(c, format!("projection: {e}")))?;
        }
    }
    g.sun = edited_sun(c, p, g.sun)?;
    if let Some(patch) = p.get("background_grid") {
        if patch.is_null() {
            g.background_grid = Default::default();
        } else if patch.is_object() {
            let mut now = serde_json::to_value(g.background_grid).map_err(|e| bad(c, e))?;
            merge(&mut now, patch);
            g.background_grid = serde_json::from_value(now).map_err(|e| bad(c, format!("background grid: {e}")))?;
        } else {
            return Err(bad(c, "`background_grid` is an object, or null to restore defaults"));
        }
    }
    for name in drawn_categories(c, p, "hide")? {
        let o = g.categories.entry(name).or_default();
        (o.hidden, o.shown) = (true, false);
    }
    // A subcategory off unless shown is shown by saying so.
    for name in drawn_categories(c, p, "show")? {
        let o = g.categories.entry(name.clone()).or_default();
        // Rooms are off in a 3D view unless shown there; shown, a plan draws them as it would.
        (o.hidden, o.shown) = (false, graphics::off_unless_shown(&name) || graphics::OFF_IN_3D.contains(&name.as_str()));
        g.categories.retain(|_, o| !o.is_empty());
    }
    for id in drawn_elements(c, m, p, "hide_elements")? {
        g.elements.entry(id).or_default().hidden = true;
    }
    for id in drawn_elements(c, m, p, "show_elements")? {
        if let Some(o) = g.elements.get_mut(&id) {
            o.hidden = false;
        }
        g.elements.retain(|_, o| !o.is_empty());
    }
    match p.get("categories") {
        v if absent(v) => {}
        Some(Value::Object(o)) if o.len() <= graphics::MAX_ENTRIES => {
            for (name, patch) in o {
                let name = drawn_category(c, name)?;
                let over = if patch.is_null() {
                    Override::default()
                } else {
                    merged_override(c, &format!("category `{name}`"), g.categories.get(&name), patch)?
                };
                if over.is_empty() {
                    g.categories.remove(&name)
                } else {
                    g.categories.insert(name, over)
                };
            }
        }
        Some(v) => return Err(bad(c, format!("`categories` is {{category: override}}, not {v}"))),
        None => {}
    }
    match p.get("layers") {
        v if absent(v) => {}
        Some(Value::Object(o)) if o.len() <= crate::cad::MAX_CADS => {
            for (cad, hidden) in o {
                let Some(drawing) = m.cads.get(cad) else {
                    return Err(bad(c, format!("`layers`: the project has no CAD drawing `{cad}` (see `elements` of category cadimport)")));
                };
                let names: BTreeSet<String> = match hidden {
                    Value::Null => BTreeSet::new(),
                    Value::Array(a) if a.len() <= crate::model::MAX_HIDDEN => a
                        .iter()
                        .map(|v| {
                            v.as_str().map(str::to_string).ok_or_else(|| bad(c, format!("`layers`: `{cad}` lists layers by name, not {v}")))
                        })
                        .collect::<Result<_, _>>()?,
                    v => return Err(bad(c, format!("`layers`: `{cad}` is a list of the layers to hide, or null, not {v}"))),
                };
                if let Some(n) = names.iter().find(|n| !drawing.dxf().layers.iter().any(|l| &l.name == *n)) {
                    return Err(bad(c, format!("`layers`: `{cad}` has no layer `{n}` (see `cad_layers`)")));
                }
                if names.is_empty() {
                    g.layers.remove(cad);
                } else {
                    g.layers.insert(cad.clone(), names);
                }
            }
        }
        Some(v) => return Err(bad(c, format!("`layers` is {{drawing: [layer, …] | null}}, not {v}"))),
        None => {}
    }
    match p.get("elements") {
        v if absent(v) => {}
        Some(Value::Object(o)) if o.len() <= graphics::MAX_ENTRIES => {
            for (key, patch) in o {
                let id = Guid::parse(key).ok_or_else(|| bad(c, format!("`elements`: `{key}` is not an element id or GUID")))?;
                let id = drawn_element(c, m, id)?;
                let over = if patch.is_null() {
                    Override::default()
                } else {
                    merged_override(c, &format!("element {}", m.shown(id)), g.elements.get(&id), patch)?
                };
                if over.is_empty() {
                    g.elements.remove(&id)
                } else {
                    g.elements.insert(id, over)
                };
            }
        }
        Some(v) => return Err(bad(c, format!("`elements` is {{id: override}}, not {v}"))),
        None => {}
    }
    match p.get("filters") {
        v if absent(v) => {}
        Some(Value::Array(a)) if a.len() <= graphics::MAX_APPLIED => {
            g.filters = a
                .iter()
                .map(|f| serde_json::from_value(f.clone()).map_err(|e| bad(c, format!("filter {f}: {e}"))))
                .collect::<Result<_, _>>()?;
        }
        Some(v) => {
            return Err(bad(
                c,
                format!("`filters` is [{{filter, hidden?, projection?, cut?, …}}, …] (up to {}), not {v}", graphics::MAX_APPLIED),
            ));
        }
        None => {}
    }
    match p.get("template") {
        None => {}
        Some(Value::Null) => g.template = None,
        Some(Value::String(n)) => g.template = Some(n.clone()),
        Some(v) => return Err(bad(c, format!("`template` is a view template's name, or null, not {v}"))),
    }
    // The phase it shows, and its phase filter: a name, or null for the last, and for every status as its category.
    for (key, slot) in [("phase", &mut g.phase), ("phase_filter", &mut g.phase_filter)] {
        match p.get(key) {
            None => {}
            Some(Value::Null) => *slot = None,
            Some(Value::String(n)) => *slot = Some(n.clone()),
            Some(v) => return Err(bad(c, format!("`{key}` is a name, or null, not {v}"))),
        }
    }
    // The design option it shows of each set, null taking a choice back.
    match p.get("options") {
        v if absent(v) => {}
        Some(Value::Object(o)) if o.len() <= phasing::MAX_OPTION_SETS => {
            for (set, option) in o {
                match option {
                    Value::Null => {
                        g.options.remove(set);
                    }
                    Value::String(n) => {
                        g.options.insert(set.clone(), n.clone());
                    }
                    v => return Err(bad(c, format!("`options`: set `{set}`'s option is a name, or null, not {v}"))),
                }
            }
        }
        Some(v) => return Err(bad(c, format!("`options` is {{set: option}}, not {v}"))),
        None => {}
    }
    Ok(())
}

/// A view's settings as the `graphics` command and the `template` command tell them: the
/// categories hidden and overridden, and the filters applied.
pub(super) fn graphics_reply(g: &Graphics) -> Value {
    let hidden: Vec<&String> = g.categories.iter().filter(|(_, o)| o.hidden).map(|(k, _)| k).collect();
    json!({
        "model_options": g.model_options_id, "view_code": g.view_code, "view_name_from_source":g.view_name_from_source,
        "stories_3d":g.stories_3d,
        "dimension_format": g.dimension_format,
        "hidden": hidden, "categories": g.categories, "filters": g.filters, "layers": g.layers,
        "phase": g.phase, "phase_filter": g.phase_filter, "options": g.options,
        "scale": g.scale, "detail": g.detail, "visual_style": g.style, "structure":g.structure,
        "zoom":g.zoom, "rotation":g.rotation, "zoom_fit":g.zoom_fit, "zoom_ignore":g.zoom_ignore,
        "background_grid": g.background_grid, "orientation": g.orientation, "projection":g.projection, "sun":g.sun,
    })
}
