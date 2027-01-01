//! The `.oasassets` file: a project's assets taken out to share with another project, and brought in from one. It's a zip, as a
//! `.arch` is ([`crate::project_file`]): `assets.json` says what it holds, and each picture is a file of its own beside it,
//! `images/<id>.png` or `images/<id>.jpg`, the file as the project held it, byte for byte: a JPEG stays the JPEG it came in
//! as, and loses nothing a second time.
//!
//! `assets.json` is `{format, materials, fill_types, fill_patterns, line_patterns, line_styles, pictures}`: each kind by
//! name, an asset `{guid, value}` (its value as a project file writes it), a picture `{guid, name, file}`. What goes out
//! takes what it needs with it: a material its fill patterns and picture, a fill type its patterns, a line style its
//! line pattern.
//!
//! A file is read kindly: an asset this version can't read is left out and said, the rest comes in. A file of a newer
//! `format` is refused, and so is one past [`MAX_FILE`] or with more than [`MAX_ASSETS`] assets.

pub use crate::assets::KINDS;
use crate::assets::composite;
use crate::library::Entry;
use crate::library::Kind;
use crate::model::Guid;
use crate::model::{Layer, MAX_LAYERS, Model, RoofType, WallType};
use crate::texture::Picture;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// The version of the file this writes; one of a newer is refused.
pub const FORMAT: u32 = 1;

/// The entry that says what it holds.
pub const ENTRY: &str = "assets.json";

/// The largest `.oasassets` read, bytes.
pub const MAX_FILE: u64 = 64 << 20;

/// The most assets of each kind a file may hold.
pub const MAX_ASSETS: usize = 10_000;

/// What a file says it holds.
#[derive(Default, Serialize, Deserialize)]
struct File {
    format: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    materials: BTreeMap<String, Asset>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    fill_types: BTreeMap<String, Asset>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    fill_patterns: BTreeMap<String, Asset>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    line_patterns: BTreeMap<String, Asset>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    line_styles: BTreeMap<String, Asset>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pictures: BTreeMap<String, PictureAsset>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    wall_layers: BTreeMap<String, Asset>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    floor_layers: BTreeMap<String, Asset>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    roof_layers: BTreeMap<String, Asset>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    ceiling_layers: BTreeMap<String, Asset>,
}

/// An asset: its GUID, and what a project file writes of it.
#[derive(Serialize, Deserialize)]
struct Asset {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    guid: Option<Guid>,
    value: Value,
}

/// A picture: its GUID, the name it came in with, and its file in the zip.
#[derive(Serialize, Deserialize)]
struct PictureAsset {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    guid: Option<Guid>,
    name: String,
    file: String,
}

/// Which assets of each kind: by kind, the names, or none for all of that kind. An empty selection is every asset.
pub type Selection = BTreeMap<String, Option<BTreeSet<String>>>;

/// What to do with an asset whose name the project has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Existing {
    /// Keep the project's, and what names it uses it.
    Skip,
    /// Put the file's in its place.
    Replace,
    /// Bring the file's in under a free name, ` 2`, ` 3`…
    Rename,
}

impl Existing {
    pub const NAMES: &str = "skip (the default: keep the project's), replace or rename (` 2`, ` 3`…)";

    pub fn parse(s: &str) -> Option<Existing> {
        Some(match s {
            "skip" => Existing::Skip,
            "replace" => Existing::Replace,
            "rename" => Existing::Rename,
            _ => return None,
        })
    }
}

fn kind_of(kind: &str) -> Kind {
    crate::assets::library_kind(kind).unwrap_or(Kind::Picture)
}

/// Whether `sel` takes asset `name` of `kind`: an empty selection takes everything, else only the kinds it names.
fn chosen(sel: &Selection, kind: &str, name: &str) -> bool {
    sel.is_empty() || sel.get(kind).is_some_and(|names| names.as_ref().is_none_or(|n| n.contains(name)))
}

/// The assets of `m` that `sel` chooses, with what they need: as `(kind, name)`.
fn closure(m: &Model, sel: &Selection) -> BTreeSet<(&'static str, String)> {
    let mut out = BTreeSet::new();
    for kind in KINDS {
        for name in crate::assets::names(m, kind) {
            if chosen(sel, kind, &name) {
                out.insert((kind, name));
            }
        }
    }
    // Stacks -> building materials -> finishes -> fills and images.
    let mut needs = Vec::new();
    for (kind, name) in &out {
        if let Some(category) = composite(kind) {
            for layer in m.type_layers(category, name) {
                if !layer.material.is_empty() {
                    needs.push(("materials", layer.material.clone()));
                }
            }
        }
    }
    out.extend(needs.drain(..));
    for (kind, name) in &out {
        if *kind == "materials"
            && let Some(b) = m.materials.get(name).and_then(|x| x.building.as_ref())
        {
            needs.push(("materials", b.finish.clone()));
        }
    }
    out.extend(needs.drain(..));
    for (kind, name) in &out {
        match *kind {
            "materials" => {
                if let Some(x) = m.materials.get(name) {
                    needs.extend(x.fills().map(|p| ("fill_patterns", p.clone())));
                    needs.extend(x.pictures().map(|tx| ("pictures", tx.image.clone())));
                }
            }
            "fill_types" => {
                if let Some(x) = m.region_types.get(name) {
                    needs.extend([&x.foreground, &x.background].into_iter().flatten().map(|p| ("fill_patterns", p.clone())));
                }
            }
            "line_styles" => {
                if let Some(p) = m.line_styles.get(name).and_then(|x| x.pattern.as_ref()) {
                    needs.push(("line_patterns", p.clone()));
                }
            }
            _ => {}
        }
    }
    out.extend(needs);
    out
}

/// The `.oasassets` of the assets of `m` that `sel` chooses, with what they need; and how many of each kind it holds.
pub fn export(m: &Model, sel: &Selection) -> Result<(Vec<u8>, BTreeMap<&'static str, usize>), String> {
    let take = closure(m, sel);
    let mut file = File { format: FORMAT, ..File::default() };
    let mut images: Vec<(String, Vec<u8>)> = Vec::new();
    let mut counts: BTreeMap<&'static str, usize> = KINDS.iter().map(|k| (*k, 0)).collect();
    for (kind, name) in &take {
        let guid = m.library.guid(&kind_of(kind), name);
        let value = match *kind {
            "materials" => m.materials.get(name).map(serde_json::to_value),
            "fill_types" => m.region_types.get(name).map(serde_json::to_value),
            "fill_patterns" => m.fill_patterns.get(name).map(serde_json::to_value),
            "line_patterns" => m.line_patterns.get(name).map(serde_json::to_value),
            "line_styles" => m.line_styles.get(name).map(serde_json::to_value),
            "wall_layers" | "floor_layers" | "roof_layers" | "ceiling_layers" => {
                // A stack carries no reference into the source project's part registry.
                let mut layers = m.type_layers(composite(kind).ok_or("unknown composite")?, name).to_vec();
                for l in &mut layers {
                    (l.id, l.guid) = (0, Guid::default());
                }
                Some(serde_json::to_value(layers))
            }
            _ => {
                let Some(p) = m.images.get(name) else { continue };
                let entry = format!("images/{name}.{}", p.extension());
                images.push((entry.clone(), p.file().to_vec()));
                file.pictures.insert(name.clone(), PictureAsset { guid, name: p.name().to_string(), file: entry });
                *counts.entry(kind).or_default() += 1;
                continue;
            }
        };
        let Some(value) = value else { continue };
        let asset = Asset { guid, value: value.map_err(|e| e.to_string())? };
        let to = match *kind {
            "materials" => &mut file.materials,
            "fill_types" => &mut file.fill_types,
            "fill_patterns" => &mut file.fill_patterns,
            "line_patterns" => &mut file.line_patterns,
            "wall_layers" => &mut file.wall_layers,
            "floor_layers" => &mut file.floor_layers,
            "roof_layers" => &mut file.roof_layers,
            "ceiling_layers" => &mut file.ceiling_layers,
            _ => &mut file.line_styles,
        };
        to.insert(name.clone(), asset);
        *counts.entry(kind).or_default() += 1;
    }
    let json = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    let mut entries: Vec<(&str, &[u8], bool)> = vec![(ENTRY, json.as_bytes(), true)];
    entries.extend(images.iter().map(|(n, b)| (n.as_str(), b.as_slice(), false)));
    Ok((crate::project_file::zip_files(&entries)?, counts))
}

/// What an import did: each asset's `(kind, name)` added, replaced, skipped, renamed `(kind, from, to)`, or left out with why.
#[derive(Default)]
pub struct Imported {
    pub added: Vec<(&'static str, String)>,
    pub replaced: Vec<(&'static str, String)>,
    pub skipped: Vec<(&'static str, String)>,
    pub renamed: Vec<(&'static str, String, String)>,
    pub left_out: Vec<(&'static str, String, String)>,
}

impl Imported {
    pub fn json(&self) -> Value {
        let pairs = |v: &[(&str, String)]| v.iter().map(|(k, n)| json!({"kind": k, "name": n})).collect::<Vec<_>>();
        json!({
            "added": pairs(&self.added),
            "replaced": pairs(&self.replaced),
            "skipped": pairs(&self.skipped),
            "renamed": self.renamed.iter().map(|(k, a, b)| json!({"kind": k, "from": a, "to": b})).collect::<Vec<_>>(),
            "left_out": self.left_out.iter().map(|(k, n, why)| json!({"kind": k, "name": n, "why": why})).collect::<Vec<_>>(),
        })
    }
}

/// The assets of the `.oasassets` `bytes` that `sel` chooses, brought into `m`; a name `m` has, as `existing` says.
pub fn import(m: &mut Model, bytes: &[u8], sel: &Selection, existing: Existing) -> Result<Imported, String> {
    if bytes.len() as u64 > MAX_FILE {
        return Err(format!("it's {} bytes; an assets file is up to {MAX_FILE}", bytes.len()));
    }
    let files: BTreeMap<String, Vec<u8>> = crate::project_file::unzip_files(bytes, MAX_FILE * 4)?.into_iter().collect();
    let json = files.get(ENTRY).ok_or_else(|| format!("it is a zip without an `{ENTRY}`: not an OpenArchiStudio assets file"))?;
    let raw: Value = serde_json::from_slice(json).map_err(|e| format!("its `{ENTRY}` isn't JSON: {e}"))?;
    let format = raw.get("format").and_then(Value::as_u64).ok_or_else(|| format!("its `{ENTRY}` has no `format`"))?;
    if format > u64::from(FORMAT) {
        return Err(format!(
            "it is an assets file of format {format}, newer than this OpenArchiStudio reads ({FORMAT}): update OpenArchiStudio"
        ));
    }
    let file: File = serde_json::from_value(raw).map_err(|e| format!("its `{ENTRY}`: {e}"))?;
    for (kind, n) in [
        ("materials", file.materials.len()),
        ("fill_types", file.fill_types.len()),
        ("fill_patterns", file.fill_patterns.len()),
        ("line_patterns", file.line_patterns.len()),
        ("line_styles", file.line_styles.len()),
        ("pictures", file.pictures.len()),
        ("wall_layers", file.wall_layers.len()),
        ("floor_layers", file.floor_layers.len()),
        ("roof_layers", file.roof_layers.len()),
        ("ceiling_layers", file.ceiling_layers.len()),
    ] {
        if n > MAX_ASSETS {
            return Err(format!("it holds {n} {kind}; an assets file holds up to {MAX_ASSETS} of each"));
        }
    }
    let expanded = selected_materials(&file, sel);
    let sel = &expanded;
    let mut out = Imported::default();
    // What each of the file's names goes by here, by kind, for the assets that name them.
    let mut here: BTreeMap<&'static str, BTreeMap<String, String>> = BTreeMap::new();

    // Pictures first: a picture is known by its pixels, so one the project holds is the project's.
    for (key, p) in &file.pictures {
        if !chosen(sel, "pictures", key) && !needed(&file, "pictures", key, sel) {
            continue;
        }
        let Some(png) = files.get(&p.file) else {
            out.left_out.push(("pictures", key.clone(), format!("its file `{}` isn't in the zip", p.file)));
            continue;
        };
        match Picture::from_file(&p.name, png.clone()) {
            Ok(picture) => {
                let id = picture.id();
                here.entry("pictures").or_default().insert(key.clone(), id.clone());
                if m.images.contains_key(&id) {
                    out.skipped.push(("pictures", id));
                } else {
                    m.images.insert(id.clone(), picture);
                    keep_guid(m, &Kind::Picture, &id, p.guid);
                    out.added.push(("pictures", id));
                }
            }
            Err(why) => out.left_out.push(("pictures", key.clone(), why)),
        }
    }
    // Then what others need, then what needs them.
    for kind in [
        "fill_patterns",
        "line_patterns",
        "fill_types",
        "line_styles",
        "materials",
        "wall_layers",
        "floor_layers",
        "roof_layers",
        "ceiling_layers",
    ] {
        let assets = match kind {
            "materials" => &file.materials,
            "fill_types" => &file.fill_types,
            "fill_patterns" => &file.fill_patterns,
            "line_patterns" => &file.line_patterns,
            "wall_layers" => &file.wall_layers,
            "floor_layers" => &file.floor_layers,
            "roof_layers" => &file.roof_layers,
            "ceiling_layers" => &file.ceiling_layers,
            _ => &file.line_styles,
        };
        let mut entries: Vec<_> = assets.iter().collect();
        if kind == "materials" {
            entries.sort_by_key(|(_, a)| a.value.get("building").is_some());
        }
        let mut names: BTreeSet<String> = match composite(kind) {
            Some(category) => m.type_names(category).into_iter().map(str::to_owned).collect(),
            None => crate::assets::names(m, kind).into_iter().collect(),
        };
        for (name, asset) in entries {
            if !chosen(sel, kind, name) && !needed(&file, kind, name, sel) {
                continue;
            }
            let mut value = asset.value.clone();
            rename_refs(kind, &mut value, &here);
            let taken = names.contains(name);
            let to = match (taken, existing) {
                (false, _) => name.clone(),
                (true, Existing::Skip) => {
                    here.entry(kind).or_default().insert(name.clone(), name.clone());
                    out.skipped.push((kind, name.clone()));
                    continue;
                }
                (true, Existing::Replace) => name.clone(),
                (true, Existing::Rename) => (2..).map(|k| format!("{name} {k}")).find(|n| !names.contains(n)).unwrap_or_default(),
            };
            if let Err(why) = put(m, kind, &to, value) {
                out.left_out.push((kind, name.clone(), why));
                continue;
            }
            names.insert(to.clone());
            here.entry(kind).or_default().insert(name.clone(), to.clone());
            if !taken {
                keep_guid(m, &kind_of(kind), &to, asset.guid);
                out.added.push((kind, to));
            } else if existing == Existing::Replace {
                out.replaced.push((kind, to));
            } else {
                keep_guid(m, &kind_of(kind), &to, asset.guid);
                out.renamed.push((kind, name.clone(), to));
            }
        }
    }
    m.sync_library();
    Ok(out)
}

/// Expand a partial import as well as a partial export. An absent selection means everything.
fn selected_materials(file: &File, sel: &Selection) -> Selection {
    let mut expanded = sel.clone();
    if sel.is_empty() || matches!(sel.get("materials"), Some(None)) {
        return expanded;
    }
    let names = expanded.entry("materials".to_owned()).or_default().get_or_insert_with(BTreeSet::new);
    for (kind, stacks) in [
        ("wall_layers", &file.wall_layers),
        ("floor_layers", &file.floor_layers),
        ("roof_layers", &file.roof_layers),
        ("ceiling_layers", &file.ceiling_layers),
    ] {
        for (name, stack) in stacks {
            if chosen(sel, kind, name)
                && let Some(layers) = stack.value.as_array()
            {
                names.extend(layers.iter().filter_map(|l| l.get("material")?.as_str().map(str::to_owned)));
            }
        }
    }
    let finishes: Vec<_> =
        names.iter().filter_map(|n| file.materials.get(n)?.value.pointer("/building/finish")?.as_str().map(str::to_owned)).collect();
    names.extend(finishes);
    expanded
}

/// Whether asset `name` of `kind` is one that an asset `sel` chooses from `file` needs.
fn needed(file: &File, kind: &str, name: &str, sel: &Selection) -> bool {
    if sel.is_empty() {
        return true;
    }
    let names = |v: &Value, keys: &[&str]| keys.iter().any(|k| v.get(*k).and_then(Value::as_str) == Some(name));
    match kind {
        "fill_patterns" => {
            file.materials.iter().any(|(n, a)| {
                chosen(sel, "materials", n)
                    && (names(&a.value, &["cut_pattern", "surface_pattern"])
                        || ["cut_background", "surface_background"].iter().any(|k| a.value.get(*k).is_some_and(|v| names(v, &["fill"]))))
            }) || file.fill_types.iter().any(|(n, a)| chosen(sel, "fill_types", n) && names(&a.value, &["foreground", "background"]))
        }
        "line_patterns" => file.line_styles.iter().any(|(n, a)| chosen(sel, "line_styles", n) && names(&a.value, &["pattern"])),
        "pictures" => file.materials.iter().any(|(n, a)| {
            chosen(sel, "materials", n)
                && ["texture", "cut_image", "surface_image"].iter().any(|k| a.value.get(*k).is_some_and(|v| names(v, &["image"])))
        }),
        _ => false,
    }
}

/// The names asset `value` of `kind` holds of others, as they go by here.
fn rename_refs(kind: &str, value: &mut Value, here: &BTreeMap<&'static str, BTreeMap<String, String>>) {
    let swap = |v: Option<&mut Value>, of: &str| {
        if let Some(Value::String(n)) = v
            && let Some(to) = here.get(of).and_then(|m| m.get(n.as_str()))
        {
            n.clone_from(to);
        }
    };
    match kind {
        "materials" => {
            swap(value.get_mut("cut_pattern"), "fill_patterns");
            swap(value.get_mut("surface_pattern"), "fill_patterns");
            swap(value.pointer_mut("/building/finish"), "materials");
            for key in ["cut_background", "surface_background"] {
                swap(value.get_mut(key).and_then(|t| t.get_mut("fill")), "fill_patterns");
            }
            for key in ["texture", "cut_image", "surface_image"] {
                swap(value.get_mut(key).and_then(|t| t.get_mut("image")), "pictures");
            }
        }
        "fill_types" => {
            swap(value.get_mut("foreground"), "fill_patterns");
            swap(value.get_mut("background"), "fill_patterns");
        }
        _ if composite(kind).is_some() => {
            if let Some(layers) = value.as_array_mut() {
                for l in layers {
                    swap(l.get_mut("material"), "materials");
                }
            }
        }
        "line_styles" => swap(value.get_mut("pattern"), "line_patterns"),
        _ => {}
    }
}

/// Asset `value` of `kind` put in `m` as `name`; or why it can't be read.
fn put(m: &mut Model, kind: &str, name: &str, value: Value) -> Result<(), String> {
    let why = |e: serde_json::Error| format!("this OpenArchiStudio can't read it: {e}");
    match kind {
        "materials" => {
            let mut x: crate::model::Material = serde_json::from_value(value).map_err(why)?;
            if let Some(b) = &x.building {
                let finish =
                    m.materials.get(&b.finish).filter(|f| f.building.is_none()).ok_or_else(|| format!("missing finish {}", b.finish))?;
                x.follow_finish(finish);
            } else {
                for follower in m.materials.values_mut().filter(|mat| mat.building.as_ref().is_some_and(|b| b.finish == name)) {
                    follower.follow_finish(&x);
                }
            }
            m.materials.insert(name.to_string(), x);
        }
        "fill_types" => {
            m.region_types.insert(name.to_string(), serde_json::from_value(value).map_err(why)?);
        }
        "fill_patterns" => {
            m.fill_patterns.insert(name.to_string(), serde_json::from_value(value).map_err(why)?);
        }
        "line_patterns" => {
            m.line_patterns.insert(name.to_string(), serde_json::from_value(value).map_err(why)?);
        }
        _ if composite(kind).is_some() => {
            let category = composite(kind).ok_or("unknown composite")?;
            let mut layers: Vec<Layer> = serde_json::from_value(value).map_err(why)?;
            if layers.is_empty() || layers.len() > MAX_LAYERS {
                return Err("invalid number of layers".into());
            }
            let old = m.type_layers(category, name);
            for (i, l) in layers.iter_mut().enumerate() {
                (l.id, l.guid) = old.get(i).map(|p| (p.id, p.guid)).unwrap_or_default();
                if !l.material.is_empty() && !m.materials.contains_key(&l.material) {
                    return Err(format!("missing material {}", l.material));
                }
            }
            let thickness = layers.iter().map(|l| l.thickness).sum();
            // Only transfer the build-up. Retain the host's own geometry and settings.
            let (total, stack) = match category {
                "wall" => {
                    let t = m.types.wall.entry(name.into()).or_insert_with(|| WallType {
                        thickness,
                        layers: Vec::new(),
                        framing: None,
                        wall_section: None,
                        curtain: None,
                    });
                    if t.curtain.is_some() {
                        return Err("a curtain wall has no layer stack".into());
                    }
                    (&mut t.thickness, &mut t.layers)
                }
                "floor" => {
                    let t = m.types.floor.entry(name.into()).or_default();
                    (&mut t.thickness, &mut t.layers)
                }
                "roof" => {
                    let t = m.types.roof.entry(name.into()).or_insert_with(|| RoofType { thickness, layers: Vec::new(), framing: None });
                    (&mut t.thickness, &mut t.layers)
                }
                _ => {
                    let t = m.types.ceiling.entry(name.into()).or_default();
                    (&mut t.thickness, &mut t.layers)
                }
            };
            (*total, *stack) = (thickness, layers);
        }
        _ => {
            m.line_styles.insert(name.to_string(), serde_json::from_value(value).map_err(why)?);
        }
    }
    Ok(())
}

/// The library entry of `name` of `kind`, new to `m`, given the file's GUID where the project has no entry of that GUID.
fn keep_guid(m: &mut Model, kind: &Kind, name: &str, guid: Option<Guid>) {
    let Some(g) = guid else { return };
    if m.library.id(kind, name).is_some() || m.library.by_guid(g).is_some() {
        return;
    }
    let id = m.fresh_library_id();
    // ponytail: an entry that can't go in leaves the name to `sync_library`, which gives it a GUID of its own.
    let _ = m.library.insert(id, Entry { kind: kind.clone(), name: name.to_string(), guid: g });
}
