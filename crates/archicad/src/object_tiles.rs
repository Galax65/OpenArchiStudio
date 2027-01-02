//! Pictures selected by local surfaces of placed parts. Resolve them after
//! the project surfaces, before turning the translations into native objects.
//! Missing artwork must never suppress a valid solid or an editable colour.
use super::*;
use openarchistudio_core::engine::PlacedParts;
use openarchistudio_core::model::Material;
use openarchistudio_core::texture::{Kind, MAX_IMAGES, MAX_SIDE, Picture, Texture, TileReference};

pub(super) type Pictures = BTreeMap<String, Vec<u8>>;

fn label(key: &str) -> String {
    match key.strip_prefix("\0gsm:").and_then(|s| s.rsplit_once(':')) {
        Some((_, id)) => format!("Picture {id}"),
        None => key.to_owned(),
    }
}

#[derive(Default)]
struct Images {
    names: BTreeMap<String, String>,
    decoded: BTreeMap<String, Picture>,
}

impl Images {
    fn add(&mut self, model: &Model, name: String, picture: Picture) {
        let id = picture.id();
        if self.decoded.get(&id).or_else(|| model.images.get(&id)).is_some_and(|p| p.file() != picture.file()) {
            return;
        }
        self.names.insert(name, id.clone());
        self.decoded.entry(id).or_insert(picture);
    }

    fn surface(&self, tile: &Value) -> Option<(String, Material)> {
        let leaf = tile["file"].as_str()?;
        let image = self.names.get(leaf)?.clone();
        let size: [f64; 2] = serde_json::from_value(tile["size"].clone()).ok()?;
        let color: [u8; 3] = serde_json::from_value(tile["color"].clone()).ok()?;
        let leaf = label(leaf);
        let use_alpha = tile["use_alpha"] == true;
        let reference = TileReference { name: leaf.clone(), size, angle: 0. };
        let texture = Texture { kind: Kind::Image, size, angle: 0., offset: [0.; 2], image: image.clone(), use_alpha };
        texture.check(&self.decoded).ok()?;
        let [w, h] = size;
        let [r, g, b] = color;
        let alpha = if use_alpha { " α" } else { "" };
        let name = format!("{leaf} · {w}x{h} mm · #{r:02x}{g:02x}{b:02x}{alpha} · {image}");
        if !reference.valid() || name.len() > openarchistudio_core::model::MAX_TEXT {
            return None;
        }
        Some((name, Material { color, texture: Some(texture), texture_reference: Some(reference), ..Material::default() }))
    }
}

/// A material choice is atomic. An unknown arm, an integer list loosened
/// for another placement or a name conflict leaves the entire choice as RGB.
fn attach(def: &mut Value, group: &Value, ordinal: usize, images: &Images) -> Option<BTreeMap<String, Material>> {
    let input = group["input"].as_str()?;
    let tiles = group["tiles"].as_array()?;
    let mut surfaces = BTreeMap::new();
    let mut parameters = Vec::new();
    let mut formula = String::from("0");
    let mut seen = std::collections::BTreeSet::new();
    if tiles.is_empty() || tiles.len() > 32 || (input.is_empty() && tiles.len() != 1) {
        return None;
    }
    for (i, tile) in tiles.iter().enumerate().rev() {
        let (name, material) = images.surface(tile)?;
        let key = format!("Tile_{ordinal}_{}", i + 1);
        parameters.push(json!({"name":key,"kind":"material","value":name}));
        surfaces.insert(name, material);
        if input.is_empty() {
            formula = key;
        } else {
            let index = i32::try_from(tile["index"].as_i64()?).ok()?;
            if !seen.insert(index) {
                return None;
            }
            formula = format!("if(({input})=({index}),{key},{formula})");
        }
    }
    if !input.is_empty() {
        let selector = def["parameters"].as_array()?.iter().find(|p| p["name"] == input && p["kind"] == "integer")?;
        let covered = |value: &Value| value.as_f64().is_some_and(|x| seen.iter().any(|&i| x == f64::from(i)));
        let choices = selector["input"]["choices"].as_array()?;
        if choices.is_empty() || !covered(&selector["value"]) || !choices.iter().all(covered) {
            return None;
        }
    }
    let indices: Vec<usize> = serde_json::from_value(group["forms"].clone()).ok()?;
    if indices.is_empty()
        || !indices.iter().all(|&i| {
            let form = &def["forms"][i];
            form["material"] == "" && form["void"] != true && form["tint"]["rgb"].is_array()
        })
        || group["coordinates"].as_array().is_some_and(|maps| {
            indices.len() != maps.len()
                || indices.iter().zip(maps).any(|(&i, map)| !map.is_null() && !def["forms"][i]["texture_map"].is_null())
        })
    {
        return None;
    }
    if !input.is_empty() {
        let key = format!("TileChoice_{ordinal}");
        if def["locals"].is_null() {
            def["locals"] = json!([]);
        }
        def["locals"].as_array_mut()?.push(json!({"name":key,"kind":"material","formula":formula}));
        formula = key;
    }
    def["parameters"].as_array_mut()?.extend(parameters);
    for (n, i) in indices.into_iter().enumerate() {
        let form = &mut def["forms"][i];
        form["material"] = json!(formula);
        let coordinates = &group["coordinates"][n];
        if !coordinates.is_null() {
            form["texture_map"] = coordinates.clone();
        }
        if tiles.iter().any(|tile| tile["use_alpha"] == true) && !form["tint"]["transparency"].is_null() {
            form["tint"]["material_opacity"] = json!(true);
        }
    }
    Some(surfaces)
}

/// Reserve space for the entire choice before changing its definition, but
/// never publish assets of a translation rejected by the placement check.
#[derive(Default)]
pub(super) struct Pending {
    images: BTreeMap<String, Picture>,
    surfaces: BTreeMap<String, Material>,
    capacity: usize,
}

impl Pending {
    pub(super) fn has_surfaces(&self) -> bool {
        !self.surfaces.is_empty()
    }

    pub(super) fn install(mut self, model: &mut Model, objects: &ObjectDefinitions) {
        for name in objects.material_defaults() {
            if let Some(material) = self.surfaces.remove(name) {
                if let Some(t) = &material.texture
                    && let Some(pic) = self.images.remove(&t.image)
                {
                    model.images.insert(t.image.clone(), pic);
                }
                model.materials.insert(name.to_owned(), material);
            }
        }
    }
}

fn apply(pending: &mut Pending, model: &Model, row: &mut Value, images: &Images, coated: bool) -> Option<&'static str> {
    let groups = row["surface_tiles"].as_array()?;
    if row["whole"] != true || groups.is_empty() || !row["definition"]["parameters"].is_array() {
        return None;
    }
    let mut def = row["definition"].clone();
    let mut surfaces = BTreeMap::new();
    let mut skipped = None;
    for (i, group) in groups.iter().enumerate() {
        if let Some(selected) = attach(&mut def, group, i + 1, images) {
            surfaces.extend(selected);
        } else {
            skipped = Some("local surface picture or selector unresolved");
        }
    }
    if surfaces.is_empty() {
        return skipped;
    }
    if surfaces.iter().any(|(name, material)| model.materials.get(name).is_some_and(|m| m != material)) {
        return Some("local surface name conflict");
    }
    let mut new_images = BTreeMap::new();
    for material in surfaces.values() {
        let Some(id) = material.texture.as_ref().map(|t| &t.image) else { return Some("missing local texture") };
        let Some(pic) = images.decoded.get(id) else { return Some("missing local picture") };
        if !model.images.contains_key(id) && !pending.images.contains_key(id) {
            new_images.insert(id.clone(), pic.clone());
        }
    }
    if pending.images.len() + new_images.len() > pending.capacity {
        return Some("local surface pictures exceed remaining image budget");
    }
    if !library_objects::accepts_definition(&def, coated) {
        return Some("local surface choice exceeds object constraints");
    }
    pending.images.extend(new_images);
    pending.surfaces.extend(surfaces);
    row["definition"] = def;
    skipped
}

fn decode(model: &Model, files: Pictures, check: &impl Fn() -> Result<()>) -> Result<Images> {
    let mut images = Images::default();
    let side = ((4 << 20) / files.len().max(1)).isqrt().min(MAX_SIDE);
    for (name, bytes) in files {
        check()?;
        if (bytes.starts_with(b"\xff\xd8\xff") || bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
            && let Ok(picture) = embedded::picture(&label(&name), &bytes, side)
        {
            images.add(model, name, picture);
        }
    }
    Ok(images)
}

/// Package the same source pictures when a user brings in a part directly
/// from an LCF. The preview and the import both check the ordinary native
/// material entries, including their pictures, against the destination.
#[cfg(feature = "archicad")]
pub(super) fn read_sources(paths: &[std::path::PathBuf], settings: &Value, cancelled: &dyn Fn() -> bool) -> Result<Value> {
    let mut files = Pictures::new();
    let mut report = openarchistudio_objects::read_pictured_sources(paths, settings, cancelled, &mut files)?;
    if !files.is_empty() {
        let mut materials = report["materials"].take();
        let rows = report["entries"].as_array_mut().ok_or("missing object inventory")?;
        illustrate(rows, &mut materials, files, cancelled)?;
        report["materials"] = materials;
    }
    Ok(report)
}

#[cfg(feature = "archicad")]
pub(super) fn visit_sources(
    paths: &[std::path::PathBuf],
    settings: &Value,
    cancelled: &dyn Fn() -> bool,
    visit: &mut dyn FnMut(Value, &Value) -> Result<()>,
) -> Result<Value> {
    openarchistudio_objects::visit_pictured_sources(paths, settings, cancelled, |mut row, palette, files| {
        if files.is_empty() {
            return visit(row, palette);
        }
        let mut materials = palette.clone();
        illustrate(std::slice::from_mut(&mut row), &mut materials, files, cancelled)?;
        visit(row, &materials)
    })
}

#[cfg(feature = "archicad")]
fn illustrate(rows: &mut [Value], materials: &mut Value, files: Pictures, cancelled: &dyn Fn() -> bool) -> Result<()> {
    use openarchistudio_core::favorites::MaterialEntry;
    let check = || if cancelled() { Err("cancelled".into()) } else { Ok(()) };
    let model = Model::new("Library");
    let images = decode(&model, files, &check)?;
    let mut pending = Pending { capacity: MAX_IMAGES, ..Default::default() };
    for row in rows {
        check()?;
        let features = &mut row["features"];
        if features["surface_tiles"].is_null()
            || !features["plan"]["omitted"].is_null()
            || ["plan", "model"].iter().any(|key| !features[key]["interrupted"].is_null())
        {
            continue;
        }
        let tiles = features.as_object_mut().and_then(|f| f.remove("surface_tiles"));
        let mut candidate = json!({"surface_tiles":tiles,"whole":true});
        candidate["definition"] = row["definition"].take();
        if let Some(issue) = apply(&mut pending, &model, &mut candidate, &images, false)
            && let Some(issues) = row["issues"].as_array_mut()
        {
            issues.push(json!(issue));
        }
        row["definition"] = candidate["definition"].take();
    }
    for (name, material) in pending.surfaces {
        check()?;
        let id = &material.texture.as_ref().ok_or("missing surface texture")?.image;
        let picture = pending.images.get(id).ok_or("missing surface picture")?;
        let entry = MaterialEntry { images: BTreeMap::from([(id.clone(), picture.clone())]), material, fill_patterns: Default::default() };
        let saved = serde_json::to_value(entry).map_err(|e| e.to_string())?;
        if materials.get(&name).is_some_and(|present| present != &saved) {
            return Err("conflicting picture material".into());
        }
        materials[&name] = saved;
    }
    Ok(())
}

pub(super) fn prepare(
    model: &Model,
    parts: &mut PlacedParts,
    files: Pictures,
    reserved: usize,
    report: &mut Compatibility,
    coat: impl Fn(Id) -> Option<usize>,
    check: impl Fn() -> Result<()>,
) -> Result<Pending> {
    let capacity = MAX_IMAGES.saturating_sub(model.images.len()).saturating_sub(reserved);
    let mut pending = Pending { capacity, ..Default::default() };
    let images = decode(model, files, &check)?;
    for (row, placed) in parts.values_mut().flatten() {
        if !row["surface_tiles"].is_null() {
            check()?;
            if let Some(issue) = apply(&mut pending, model, row, &images, placed.keys().any(|&id| coat(id).is_some())) {
                for &id in placed.keys() {
                    report.partial(id, issue);
                }
            }
        }
    }
    Ok(pending)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_picture_alpha_and_editable_opacity_survive_a_round_trip() {
        use openarchistudio_core::object::{ObjectDefinition, Tint};
        let mut model = Model::new("Studio");
        let key = "\0gsm:notice:blue:12";
        let mut pixels = tiny_skia::Pixmap::new(2, 1).unwrap();
        pixels.data_mut()[..4].copy_from_slice(&[50, 80, 100, 255]);
        let png = pixels.encode_png().unwrap();
        let images = decode(&model, Pictures::from([(key.to_owned(), png.clone())]), &|| Ok(())).unwrap();
        let mut row = json!({
            "whole":true,"definition":{"category":"generic","library_id":"gsm.panel","types":{"Standard":{}},
            "parameters":[{"name":"Amount","kind":"number","value":70}],
            "forms":[{"profile":[[0,0],[40,0],[40,30],[0,30]],"from":0,"to":4,
                     "material":"","tint":{"rgb":[0,0,0],"transparency":"1-Amount/100"}}]},
            "surface_tiles":[{"input":"","forms":[0],"tiles":[
                {"file":key,"size":[1000,1500],"color":[0,0,0],"use_alpha":true}]}]
        });
        let mut pending = Pending { capacity: 1, ..Default::default() };
        assert_eq!(apply(&mut pending, &model, &mut row, &images, false), None);
        let mut selected = ObjectDefinitions::default();
        selected.place(None, (0, &row["definition"]), BTreeMap::new(), ("component", 1, json!({})));
        pending.install(&mut model, &selected);
        let def: ObjectDefinition = serde_json::from_slice(&serde_json::to_vec(&row["definition"]).unwrap()).unwrap();
        def.check(&|name| model.materials.contains_key(name)).unwrap();
        for value in [25, 100] {
            let settings = def.values("Standard", &BTreeMap::from([("Amount".into(), json!(value))])).unwrap();
            let piece = def.pieces(&settings).unwrap().remove(0);
            assert_eq!(piece.tint, Some(Tint::Color([0; 3], 100 - value)));
            let texture = model.materials[&piece.material].texture.as_ref().unwrap();
            assert!(texture.use_alpha);
            assert_eq!(model.images[&texture.image].file(), png.as_slice());
        }
    }

    #[test]
    fn part_picture_choice_requires_all_images_and_remains_editable_after_reload() {
        use openarchistudio_core::object::ObjectDefinition;
        let mut model = Model::new("Studio");
        let mut row = json!({
            "whole":true,"definition":{"category":"generic","library_id":"gsm.panel","types":{"Standard":{}},
            "parameters":[{"name":"Shade","kind":"integer","value":2,"input":{"id":"shade","choices":[2,5]}}],
            "forms":[{"profile":[[0,0],[40,0],[40,30],[0,30]],"from":0,"to":4,
                    "material":"","tint":{"rgb":[0.2,0.2,0.2]}}]},
            "surface_tiles":[{"input":"Shade","forms":[0],"tiles":[
                {"file":"navy","size":[800,900],"color":[51,51,51],"index":2},
                {"file":"linen","size":[1200,1100],"color":[51,51,51],"index":5}]}]
        });
        let mut images = Images::default();
        let sample = |name: &str, red| {
            let mut map = tiny_skia::Pixmap::new(2, 2).unwrap();
            map.fill(tiny_skia::Color::from_rgba8(red, 30, 40, 255));
            Picture::import(name, &map.encode_png().unwrap()).unwrap()
        };
        images.add(&model, "navy".into(), sample("navy", 10));
        let before = row.clone();
        let count = model.materials.len();
        let mut pending = Pending { capacity: 2, ..Default::default() };
        assert!(apply(&mut pending, &model, &mut row, &images, false).is_some());
        assert_eq!(row, before);
        assert_eq!(model.materials.len(), count);
        images.add(&model, "linen".into(), sample("linen", 210));
        row["definition"]["parameters"][0]["input"]["choices"] = json!([2, 5, 7]);
        let incomplete = row.clone();
        assert!(apply(&mut pending, &model, &mut row, &images, false).is_some());
        assert_eq!(row, incomplete);
        row = before;
        let issue = apply(&mut pending, &model, &mut row, &images, false);
        assert!(issue.is_none(), "{issue:?}");
        let mut selected = ObjectDefinitions::default();
        selected.place(None, (0, &row["definition"]), BTreeMap::new(), ("component", 1, json!({})));
        pending.install(&mut model, &selected);
        assert_eq!(model.materials.len(), count + 2);
        let def: ObjectDefinition = serde_json::from_slice(&serde_json::to_vec(&row["definition"]).unwrap()).unwrap();
        def.check(&|name| model.materials.contains_key(name)).unwrap();
        let piece = |shade| {
            let values = def.values("Standard", &BTreeMap::from([("Shade".into(), json!(shade))])).unwrap();
            def.pieces(&values).unwrap().remove(0)
        };
        let (a, b) = (piece(2), piece(5));
        assert_eq!(a.tris, b.tris);
        assert_ne!(a.material, b.material);
        for (name, file, mm) in [(&a.material, "navy", [800., 900.]), (&b.material, "linen", [1200., 1100.])] {
            let texture = model.materials[name].texture.as_ref().unwrap();
            texture.check(&model.images).unwrap();
            assert_eq!(texture.image, images.names[file]);
            assert_eq!(texture.size, mm);
        }
    }

    #[test]
    fn part_picture_reserves_sheet_slots_and_only_publishes_accepted_placements() {
        use library_objects::{Attributes, LibraryObjects, Stand};
        let jpeg = include_bytes!("../../formats/testdata/gradient.jpg");
        let original = json!({
            "whole":true,"definition":{"name":"Screen","category":"generic","library_id":"gsm.screen","types":{},
            "parameters":[],"forms":[{"profile":[[0,0],[40,0],[40,30],[0,30]],"from":0,"to":4,
                         "material":"","tint":{"rgb":[0.2,0.2,0.2]}}]},
            "surface_tiles":[{"input":"","forms":[0],"tiles":[{"file":"cloth","size":[800,900],"color":[51,51,51]}]}]
        });
        let none = HashMap::new();
        let attributes = Attributes { surfaces: &none, lines: &none, fills: &none };
        let size = [40., 30., 4.];
        let mut model = Model::new("Studio");
        let counts = (model.images.len(), model.materials.len());
        for (free, fits) in [(0, true), (1, false), (1, true)] {
            let mut parts =
                PlacedParts::from([(("guid".into(), "revision".into()), vec![(original.clone(), BTreeMap::from([(1, BTreeMap::new())]))])]);
            let mut report = Compatibility::default();
            let files = Pictures::from([("cloth".into(), jpeg.to_vec())]);
            let reserved = MAX_IMAGES - counts.0 - free;
            let pending = prepare(&model, &mut parts, files, reserved, &mut report, |_| None, || Ok(())).unwrap();
            if free == 0 {
                assert_eq!(parts.values().next().unwrap()[0].0, original);
                assert!(!report.partial.is_empty());
            } else {
                assert!(report.partial.is_empty());
            }
            let mut library = LibraryObjects::new(parts, |_| None, &Default::default());
            let mut selected = ObjectDefinitions::default();
            let bounds = (!fits).then_some([10., 50., 0., 30.]);
            let stand = Stand { at: [0.; 2], angle: 0., mirrored: false, size, bounds };
            let taken = library.take(1, &stand, None, &attributes);
            assert_eq!(taken.is_some(), fits);
            if let Some(taken) = taken {
                let def = library.definition(taken.definition);
                selected.place(None, (taken.definition, def), taken.values, ("component", 1, json!({})));
            }
            pending.install(&mut model, &selected);
            let extra = usize::from(free > 0 && fits);
            assert_eq!((model.images.len(), model.materials.len()), (counts.0 + extra, counts.1 + extra));
        }
        assert!(model.images.values().any(|picture| picture.file() == jpeg));
    }
}
