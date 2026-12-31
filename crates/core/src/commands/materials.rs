//! Materials, their patterns and textures, and paint.

use super::*;

/// A pattern a material shows, as `v` names it: one drawn in code, or one of the project's fill patterns.
pub(super) fn material_pattern(c: &str, m: &Model, key: &str, v: &Value) -> Result<(Pattern, Option<String>), String> {
    if let Ok(pattern) = serde_json::from_value::<Pattern>(v.clone()) {
        return Ok((pattern, None));
    }
    if let Some(n) = v.as_str().map(str::trim).filter(|n| m.fill_patterns.contains_key(*n)) {
        return Ok((Pattern::None, Some(n.to_string())));
    }
    let names: Vec<String> = Pattern::ALL.iter().map(|p| json!(p).as_str().unwrap_or_default().to_string()).collect();
    Err(bad(c, format!("`{key}`: {v} isn't a pattern: one of {}, or a fill pattern of the project's", names.join(", "))))
}

/// The colour `v` names for `key`, or none for null.
pub(super) fn material_colour(c: &str, key: &str, v: &Value) -> Result<Option<[u8; 3]>, String> {
    if v.is_null() {
        return Ok(None);
    }
    colour(v).map(Some).ok_or_else(|| bad(c, format!("`{key}` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {v}")))
}

pub(super) fn material(s: &mut Session, p: &Value) -> R {
    let c = "material";
    only(
        c,
        p,
        &[
            "name",
            "color",
            "transparency",
            "reflectance",
            "density",
            "building",
            "mass_per_m2",
            "cut",
            "cut_color",
            "cut_background",
            "cut_background_color",
            "surface",
            "surface_color",
            "surface_background",
            "surface_background_color",
            "cut_image",
            "surface_image",
            "texture",
            "parameters",
            "rename",
            "duplicate",
            "delete",
        ],
    )?;
    let name = string(c, p, "name")?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).ok_or_else(|| bad(c, "`name` is required"))?;
    let m = s.model_mut();
    if let Some(copy) = string(c, p, "duplicate")? {
        let copy = copy.trim().to_string();
        if copy.is_empty() {
            return Err(bad(c, "`duplicate` needs a name for the copy"));
        }
        let Some(mat) = m.materials.get(&name).cloned() else {
            return Err(bad(c, format!("the library has no `{name}` to duplicate")));
        };
        if m.materials.contains_key(&copy) {
            return Err(bad(c, format!("the library already has `{copy}`")));
        }
        m.materials.insert(copy.clone(), mat.clone());
        return Ok(json!({"name": copy, "material": mat}));
    }
    if flag(c, p, "delete")? {
        if !m.materials.contains_key(&name) {
            return Err(bad(c, format!("the library has no `{name}`")));
        }
        if let Some((cat, n, ..)) = m.layered_types().find(|(.., l)| l.iter().any(|l| l.material == name)) {
            return Err(bad(c, format!("`{name}` is in {cat} type `{n}`'s layers; take it out of them first")));
        }
        if let Some(user) = m.material_user(&name) {
            return Err(bad(c, format!("`{name}` is in {user}; take it out of it first")));
        }
        m.materials.remove(&name);
        prune_images(m);
        return Ok(json!({"deleted": name}));
    }
    let mut mat = m.materials.get(&name).cloned().unwrap_or_default();
    match p.get("building") {
        None => {}
        Some(Value::Null) => mat.building = None,
        // Over what it has, or over a new one's defaults.
        Some(patch @ Value::Object(_)) => {
            let mut now = json!(mat.building.clone().unwrap_or_else(|| BuildingMaterial::new(String::new())));
            merge(&mut now, patch);
            mat.building = Some(serde_json::from_value(now).map_err(|e| bad(c, format!("building: {e}")))?);
        }
        Some(v) => return Err(bad(c, format!("`building` is {{priority?, finish?, …}} or null, not {v}"))),
    }
    if let Some(patch) = p.get("reflectance") {
        if let Some(b) = &mat.building {
            return Err(bad(c, format!("edit reflectance on the linked surface {}", b.finish)));
        }
        if !patch.is_null() {
            if !patch.is_object() {
                return Err(bad(c, "reflectance must be an object or null"));
            }
            only(c, patch, &["ambient", "diffuse", "specular"])?;
        }
        let mut now = json!(mat.reflectance);
        merge(&mut now, patch);
        mat.reflectance = serde_json::from_value(now).map_err(|e| bad(c, format!("reflectance: {e}")))?;
    }
    match p.get("texture") {
        None => {}
        Some(Value::Null) => mat.texture = None,
        Some(Value::Object(o)) => {
            let mut t = texture_param(c, m, o, mat.texture.clone(), "texture")?;
            if t.kind == texture::Kind::Image
                && mat.texture.is_none()
                && let Some(reference) = &mat.texture_reference
            {
                if o.get("size").is_none_or(Value::is_null) {
                    t.size = reference.size;
                }
                if o.get("angle").is_none_or(Value::is_null) {
                    t.angle = reference.angle;
                }
            }
            mat.texture = Some(t);
        }
        Some(v) => {
            return Err(bad(c, format!("`texture` is {{kind, size?, angle?, offset?, path?, image?, use_alpha?}} or null, not {v}")));
        }
    }
    // A picture in place of the patterns: a texture of kind `image`, from a smaller file.
    for (key, slot) in [("cut_image", &mut mat.cut_image), ("surface_image", &mut mat.surface_image)] {
        match p.get(key) {
            None => {}
            Some(Value::Null) => *slot = None,
            Some(Value::Object(o)) => {
                if let Some(k) = o.keys().find(|k| !["size", "angle", "offset", "path", "image"].contains(&k.as_str())) {
                    return Err(bad(c, format!("`{key}`: `{k}` isn't one of size, angle, offset, path, image")));
                }
                let mut o = o.clone();
                o.insert("kind".into(), json!("image"));
                *slot = Some(texture_param(c, m, &o, slot.take(), key)?);
            }
            Some(v) => return Err(bad(c, format!("`{key}` is {{size?, angle?, offset?, path?, image?}} or null, not {v}"))),
        }
    }
    if let Some(v) = p.get("color").filter(|v| !v.is_null()) {
        mat.color = colour(v).ok_or_else(|| bad(c, format!("`color` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {v}")))?;
    }
    if let Some(v) = p.get("transparency").filter(|v| !v.is_null()) {
        mat.transparency = v
            .as_u64()
            .filter(|t| *t <= 100)
            .and_then(|t| u8::try_from(t).ok())
            .ok_or_else(|| bad(c, format!("`transparency` is a whole percent, 0 to 100, not {v}")))?;
    }
    // What a material takeoff weighs it by, kg/m³ and, for a sheet, kg/m²: null or 0, not known.
    for (key, slot, max) in
        [("density", &mut mat.density, crate::takeoff::MAX_DENSITY), ("mass_per_m2", &mut mat.mass_per_m2, crate::takeoff::MAX_MASS_PER_M2)]
    {
        if let Some(v) = p.get(key).filter(|v| !v.is_null()) {
            *slot = v
                .as_f64()
                .filter(|x| x.is_finite() && (0.0..=max).contains(x))
                .ok_or_else(|| bad(c, format!("`{key}` is a number from 0 to {max}, not {v}")))?;
        }
    }
    // A pattern drawn in code by its name, or one of the project's fill patterns.
    for (key, slot, fill) in [("cut", &mut mat.cut, &mut mat.cut_pattern), ("surface", &mut mat.surface, &mut mat.surface_pattern)] {
        if let Some(v) = p.get(key).filter(|v| !v.is_null()) {
            (*slot, *fill) = material_pattern(c, m, key, v)?;
        }
    }
    for (key, slot) in [("cut_color", &mut mat.cut_color), ("surface_color", &mut mat.surface_color)] {
        if let Some(v) = p.get(key) {
            *slot = material_colour(c, key, v)?;
        }
    }
    // What shows behind the foreground: `none` or null takes it away, and its colour may come before its pattern.
    for (key, tint, slot) in [
        ("cut_background", "cut_background_color", &mut mat.cut_background),
        ("surface_background", "surface_background_color", &mut mat.surface_background),
    ] {
        if let Some(v) = p.get(key) {
            let (pattern, fill) = if v.is_null() { (Pattern::None, None) } else { material_pattern(c, m, key, v)? };
            *slot = (pattern != Pattern::None || fill.is_some()).then(|| PatternLayer {
                pattern,
                fill,
                color: slot.as_ref().and_then(|l| l.color),
            });
        }
        if let Some(v) = p.get(tint) {
            let color = material_colour(c, tint, v)?;
            match slot {
                Some(layer) => layer.color = color,
                None if color.is_some() => *slot = Some(PatternLayer { color, ..PatternLayer::default() }),
                None => {}
            }
        }
    }
    match p.get("parameters") {
        None | Some(Value::Null) => {}
        Some(Value::Object(values)) => crate::materials::set_values(m, &mut mat, values).map_err(|e| bad(c, e))?,
        Some(v) => return Err(bad(c, format!("`parameters` is {{name: value}}, not {v}"))),
    }
    let name = match string(c, p, "rename")? {
        Some(to) => {
            let to = to.trim().to_string();
            if to.is_empty() {
                return Err(bad(c, "`rename` needs a name"));
            }
            if to != name && m.materials.contains_key(&to) {
                return Err(bad(c, format!("the library already has `{to}`")));
            }
            m.materials.remove(&name);
            m.library.renamed(&LibKind::Material, &name, &to);
            m.layers_mut().filter(|l| l.material == name).for_each(|l| l.material.clone_from(&to));
            m.rename_material_in_objects(&name, &to);
            for item in m.materials.values_mut() {
                if let Some(b) = &mut item.building
                    && b.finish == name
                {
                    b.finish.clone_from(&to);
                }
            }
            to
        }
        None => name,
    };
    // A building material that names no surface keeps the look it has, as a surface of its own. What showed this material's look
    // shows that surface's, because only a surface can be a finish.
    if let Some(mut building) = mat.building.take() {
        if building.finish.is_empty() {
            let word = m.language.word("Surface");
            let next = std::iter::once(format!("{name} ({word})"))
                .chain((2..).map(|n| format!("{name} ({word} {n})")))
                .find(|n| !m.materials.contains_key(n))
                .ok_or_else(|| bad(c, "no free surface name"))?;
            m.materials.insert(next.clone(), mat.clone());
            building.finish = next;
        }
        let surface = m
            .materials
            .get(&building.finish)
            .filter(|x| building.finish != name && x.building.is_none())
            .ok_or_else(|| bad(c, "choose an existing surface"))?;
        mat.follow_finish(surface);
        // An explicit replacement and an automatically named surface follow the same rule.
        for item in m.materials.values_mut() {
            if let Some(other) = &mut item.building
                && other.finish == name
            {
                other.finish.clone_from(&building.finish);
                item.follow_finish(&mat);
            }
        }
        mat.building = Some(building);
    } else {
        for item in m.materials.values_mut() {
            if item.building.as_ref().is_some_and(|b| b.finish == name) {
                item.follow_finish(&mat);
            }
        }
    }
    m.materials.insert(name.clone(), mat.clone());
    prune_images(m);
    Ok(json!({"name": name, "material": mat}))
}

/// Take unused pictures and their PDF page data out of the project.
pub(super) fn prune_images(m: &mut Model) {
    let used = m.used_pictures();
    m.images.retain(|id, _| used.contains(id));
    if m.pdfs.keys().any(|id| !m.images.contains_key(id)) {
        m.pdfs.retain(|id, _| m.images.contains_key(id));
    }
}

/// Two numbers, `[a, b]`, or one for both.
pub(super) fn pair(c: &str, key: &str, v: &Value) -> Result<[f64; 2], String> {
    let n = |x: &Value| {
        x.as_f64().filter(|x| x.is_finite()).ok_or_else(|| bad(c, format!("texture `{key}` is [a, b] numbers, or one, not {v}")))
    };
    match v {
        Value::Array(a) if a.len() == 2 => Ok([n(&a[0])?, n(&a[1])?]),
        v => n(v).map(|x| [x, x]),
    }
}

/// A material's texture as the JSON `p` says over its `old` one: kind, size, angle, offset, and for a picture the file to take
/// into the project (`path`) or the project's own picture (`image`). `what` is `texture`, or the image fill it is
/// (`cut_image`, `surface_image`), whose picture comes from a smaller file and is kept smaller.
pub(super) fn texture_param(c: &str, m: &mut Model, p: &Map<String, Value>, old: Option<Texture>, what: &str) -> Result<Texture, String> {
    if let Some(k) = p.keys().find(|k| !["kind", "size", "angle", "offset", "path", "image", "use_alpha"].contains(&k.as_str())) {
        return Err(bad(c, format!("texture: `{k}` isn't one of kind, size, angle, offset, path, image, use_alpha")));
    }
    let fill = what != "texture";
    let (max_bytes, side) = if fill { (texture::FILL_MAX_BYTES, texture::FILL_MAX_SIDE) } else { (texture::MAX_BYTES, texture::MAX_SIDE) };
    let kinds: Vec<&str> = Kind::ALL.iter().map(|k| k.name()).collect();
    let kind = match p.get("kind").filter(|v| !v.is_null()) {
        Some(v) => serde_json::from_value::<Kind>(v.clone())
            .map_err(|_| bad(c, format!("texture `kind`: {v} isn't one of {}", kinds.join(", "))))?,
        None => old.as_ref().map(|t| t.kind).ok_or_else(|| bad(c, format!("a texture needs a `kind`: one of {}", kinds.join(", "))))?,
    };
    // Over the old one while it's of this kind; else a new one at its natural size.
    let mut t = old.filter(|t| t.kind == kind).unwrap_or_else(|| Texture::new(kind));
    if let Some(v) = p.get("use_alpha").filter(|v| !v.is_null()) {
        t.use_alpha = v.as_bool().ok_or_else(|| bad(c, "texture `use_alpha` must be true or false"))?;
        if fill && t.use_alpha {
            return Err(bad(c, "only a surface texture can use an alpha mask"));
        }
    }
    if let Some(v) = p.get("size").filter(|v| !v.is_null()) {
        t.size = pair(c, "size", v)?;
    }
    if let Some(v) = p.get("offset").filter(|v| !v.is_null()) {
        t.offset = pair(c, "offset", v)?;
    }
    if let Some(v) = p.get("angle").filter(|v| !v.is_null()) {
        t.angle = v.as_f64().ok_or_else(|| bad(c, format!("texture `angle` is a number of degrees, not {v}")))?;
    }
    match (kind, p.get("path").filter(|v| !v.is_null()), p.get("image").filter(|v| !v.is_null())) {
        (Kind::Image, Some(path), _) => {
            let path = PathBuf::from(path.as_str().ok_or_else(|| bad(c, format!("texture `path` is a file's path, not {path}")))?);
            let len = std::fs::metadata(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?.len();
            if len > max_bytes as u64 {
                return Err(bad(
                    c,
                    format!("{} is too large ({len} bytes); {what} takes a file of up to {} MB", path.display(), max_bytes >> 20),
                ));
            }
            let bytes = std::fs::read(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
            let stem = path.file_stem().map_or_else(|| "picture".into(), |s| s.to_string_lossy().into_owned());
            let picture = Picture::import_within(&stem, &bytes, side).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
            let (id, (w, h)) = (picture.id(), picture.size());
            if !m.images.contains_key(&id) && m.images.len() >= texture::MAX_IMAGES {
                return Err(bad(
                    c,
                    format!("the project holds {} pictures already; take a texture or an image fill of one away first", m.images.len()),
                ));
            }
            m.images.insert(id.clone(), picture);
            t.image = id;
            // A new picture covers a tile a metre across, as tall as its proportions make it.
            if p.get("size").is_none_or(Value::is_null) {
                t.size = [1000.0, 1000.0 * h as f64 / w.max(1) as f64];
            }
        }
        (Kind::Image, None, Some(image)) => {
            t.image = image.as_str().ok_or_else(|| bad(c, format!("texture `image` is a picture's id, not {image}")))?.to_string();
        }
        (Kind::Image, None, None) if t.image.is_empty() => {
            return Err(bad(c, "a texture of a picture needs its file, `path`, or one of the project's, `image`"));
        }
        (Kind::Image, None, None) => {}
        (_, None, None) => t.image.clear(),
        _ => return Err(bad(c, "only a texture of kind `image` takes a `path` or an `image`")),
    }
    t.check(&m.images).map_err(|e| bad(c, format!("{what}: {e}")))?;
    Ok(t)
}

pub(super) fn paint(s: &mut Session, p: &Value) -> R {
    let c = "paint";
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    let face = string(c, p, "face")?;
    let material = match p.get("material") {
        None => return Err(bad(c, "`material` is required: a material's name, or null to take the paint off")),
        Some(Value::Null) => None,
        Some(Value::String(n)) => Some(n.trim().to_string()),
        Some(v) => return Err(bad(c, format!("`material` is a material's name, or null, not {v}"))),
    };
    if let Some(n) = material.as_ref().filter(|n| !m.materials.contains_key(*n)) {
        return Err(bad(c, format!("the library has no `{n}`; add it with `material`")));
    }
    let m = s.model_mut();
    for &id in &ids {
        let e = m.elements.get_mut(id).ok_or_else(|| bad(c, format!("no element {id}")))?;
        let (category, faces) = (e.category(), paint::faces(e.category()));
        let Some(params) = e.params_mut().filter(|_| !faces.is_empty()) else {
            return Err(bad(c, format!("{category} {id} has no face to paint")));
        };
        let touched: Vec<&str> = match face.as_deref() {
            Some(f) if faces.contains(&f) => vec![f],
            Some(f) => return Err(bad(c, format!("a {category} has no face `{f}`; its faces are {}", faces.join(", ")))),
            None => faces.to_vec(),
        };
        let mut now = params.get(paint::KEY).and_then(Value::as_object).cloned().unwrap_or_default();
        for f in touched {
            match &material {
                Some(n) => now.insert(f.to_string(), json!(n)),
                None => now.remove(f),
            };
        }
        if now.is_empty() {
            params.remove(paint::KEY);
        } else {
            params.insert(paint::KEY.into(), Value::Object(now));
        }
    }
    Ok(json!({"painted": ids}))
}
