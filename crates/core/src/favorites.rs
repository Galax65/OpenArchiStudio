//! Favorites: materials and objects kept for every project, in a file of the user's own, so a
//! texture made once is at hand in the next project. A material is kept with the pictures its
//! texture is made of, an object with the materials it's made of, so each comes into a project whole.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fills::{FillPattern, Paint};
use crate::model::{MAX_TEXT, Material, Model};
use crate::object::ObjectDefinition;
use crate::texture::{MAX_IMAGES, Picture};
use crate::titleblock::TitleBlock;

/// Favorites of each kind one file may hold, and how large the file may be, bytes.
pub const MAX_FAVORITES: usize = 500;
const MAX_FILE: u64 = 256 << 20;

/// A material with its named fills and all pictures used directly or through a fill.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialEntry {
    pub material: Material,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fill_patterns: BTreeMap<String, FillPattern>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub images: BTreeMap<String, Picture>,
}

/// A favorite object: itself, and the materials it's made of that the project it came from had.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectEntry {
    #[serde(alias = "family", serialize_with = "write_object")]
    pub object: ObjectDefinition,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub materials: BTreeMap<String, MaterialEntry>,
}

fn write_object<S: serde::Serializer>(object: &ObjectDefinition, writer: S) -> Result<S::Ok, S::Error> {
    use serde::ser::Error;
    let mut source = serde_json::to_value(object).map_err(S::Error::custom)?;
    openarchistudio_oas::encode_fields(&mut source).map_err(S::Error::custom)?;
    source.serialize(writer)
}

/// A favorite title block: itself, and the pictures its logos are, by id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TitleBlockEntry {
    pub title_block: TitleBlock,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub images: BTreeMap<String, Picture>,
}

/// What a favorites file holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Favorites {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub materials: BTreeMap<String, MaterialEntry>,
    #[serde(default, alias = "families")]
    pub objects: BTreeMap<String, ObjectEntry>,
    /// Title blocks an older version kept, from before title blocks were objects: each loads as a title block object, and
    /// one saved again is kept as an object. Left out of a file that has none, so a file of materials and objects is still one
    /// an older version reads.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub title_blocks: BTreeMap<String, TitleBlockEntry>,
}

/// Where the user's favorites are kept: where `OPENARCHISTUDIO_FAVORITES` says, else in the user's own configuration folder.
pub fn default_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("OPENARCHISTUDIO_FAVORITES").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(path));
    }
    let home = || std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from);
    let folder = if cfg!(target_os = "windows") {
        PathBuf::from(std::env::var_os("APPDATA").filter(|p| !p.is_empty())?).join("OpenArchiStudio")
    } else if cfg!(target_os = "macos") {
        home()?.join("Library").join("Application Support").join("OpenArchiStudio")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join(".config")))?
            .join("openarchistudio")
    };
    Some(folder.join("favorites.json"))
}

impl Favorites {
    /// The favorites in the file at `path`; none yet where there's no file.
    pub fn read(path: &Path) -> Result<Favorites, String> {
        let size = match std::fs::metadata(path) {
            Ok(m) => m.len(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Favorites::default()),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        if size >= MAX_FILE {
            return Err(format!("{} is too large ({size} bytes)", path.display()));
        }
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let favorites: Favorites = serde_json::from_str(&text).map_err(|e| format!("{} isn't a favorites file: {e}", path.display()))?;
        favorites.check().map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(favorites)
    }

    /// Whether it's sound: not more than a file may hold, names that are names, textures of pictures that are there.
    pub fn check(&self) -> Result<(), String> {
        if self.version > 2 {
            return Err(format!("unsupported favorites version {}", self.version));
        }
        if self.materials.len().max(self.objects.len()).max(self.title_blocks.len()) > MAX_FAVORITES {
            return Err(format!("it holds more than {MAX_FAVORITES} favorites of a kind"));
        }
        let entry = |who: &str, name: &str, e: &MaterialEntry| -> Result<(), String> {
            if name.trim().is_empty() || name.chars().count() > MAX_TEXT {
                return Err(format!("{who} `{name}`: a name is up to {MAX_TEXT} characters, and not empty"));
            }
            if e.images.len() > MAX_IMAGES {
                return Err(format!("{who} `{name}`: it holds more than {MAX_IMAGES} pictures"));
            }
            e.check_fills().map_err(|er| format!("{who} `{name}`: {er}"))?;
            if let Some(t) = &e.material.texture {
                t.check(&e.images).map_err(|er| format!("{who} `{name}`: texture: {er}"))?;
            }
            for f in [&e.material.cut_image, &e.material.surface_image].into_iter().flatten() {
                f.check_fill(&e.images).map_err(|er| format!("{who} `{name}`: image fill: {er}"))?;
            }
            Ok(())
        };
        for (name, m) in &self.materials {
            entry("material", name, m)?;
        }
        for (name, f) in &self.objects {
            if name.trim().is_empty() || name.chars().count() > MAX_TEXT {
                return Err(format!("object `{name}`: a name is up to {MAX_TEXT} characters, and not empty"));
            }
            f.object.check(&|m| f.materials.contains_key(m) || !m.is_empty()).map_err(|e| format!("object `{name}`: {e}"))?;
            for (n, m) in &f.materials {
                entry("material", n, m)?;
            }
        }
        for (name, e) in &self.title_blocks {
            if name.trim().is_empty() || name.chars().count() > MAX_TEXT {
                return Err(format!("title block `{name}`: a name is up to {MAX_TEXT} characters, and not empty"));
            }
            e.title_block.check(name)?;
            if e.images.len() > MAX_IMAGES {
                return Err(format!("title block `{name}`: it holds more than {MAX_IMAGES} pictures"));
            }
            if let Some(l) = e.title_block.logos.iter().find(|l| !e.images.contains_key(&l.image)) {
                return Err(format!("title block `{name}`: a logo is of picture `{}`, which the file doesn't hold", l.image));
            }
        }
        Ok(())
    }

    /// Written to `path`, whole or not at all: the folder made if need be.
    pub fn write(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty()) {
            std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        let part = path.with_extension("json.part");
        std::fs::write(&part, text).map_err(|e| format!("{}: {e}", part.display()))?;
        std::fs::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

impl MaterialEntry {
    pub fn of(m: &Model, name: &str) -> Option<MaterialEntry> {
        let material = m.materials.get(name)?.clone();
        let fill_patterns = material.fills().filter_map(|n| Some((n.clone(), m.fill_patterns.get(n)?.clone()))).collect();
        let mut entry = MaterialEntry { material, fill_patterns, images: BTreeMap::new() };
        entry.images = entry.picture_ids().filter_map(|id| Some((id.to_owned(), m.images.get(id)?.clone()))).collect();
        Some(entry)
    }

    pub(crate) fn picture_ids(&self) -> impl Iterator<Item = &str> {
        let fills = self.fill_patterns.values().filter_map(|p| p.paint.as_ref()?.picture());
        self.material.pictures().map(|t| t.image.as_str()).chain(fills)
    }

    fn check_fills(&self) -> Result<(), String> {
        for (name, pattern) in &self.fill_patterns {
            if !self.material.fills().any(|n| n == name) {
                return Err(format!("unexpected fill pattern {name}"));
            }
            pattern.check(name)?;
            if pattern.paint.as_ref().and_then(Paint::picture).is_some_and(|id| !self.images.contains_key(id)) {
                return Err(format!("missing image of fill pattern {name}"));
            }
        }
        Ok(())
    }

    /// Check before importing so the library browser can flag conflicts without changing the project.
    pub(crate) fn check_against(&self, m: &Model) -> Result<(), String> {
        self.check_fills()?;
        for name in self.material.fills() {
            match (m.fill_patterns.get(name), self.fill_patterns.get(name)) {
                (Some(a), Some(b)) if a != b => return Err(format!("conflicting fill pattern {name}")),
                (None, None) => return Err(format!("missing fill pattern {name}")),
                _ => {}
            }
        }
        Ok(())
    }

    /// Put into `m`'s library as `name`: its pictures first (the same one once, by its id), where there's room.
    pub fn bring_into(&self, m: &mut Model, name: &str) -> Result<(), String> {
        self.check_against(m)?;
        bring_pictures(&self.images, m)?;
        m.fill_patterns.extend(self.fill_patterns.clone());
        m.materials.insert(name.to_string(), self.material.clone());
        // The values of parameters this project hasn't stay behind.
        crate::materials::tidy(m);
        Ok(())
    }
}

/// `images` into `m`, the same one once (by its id), where there's room.
fn bring_pictures(images: &BTreeMap<String, Picture>, m: &mut Model) -> Result<(), String> {
    for (id, picture) in images {
        if !m.images.contains_key(id) && m.images.len() >= MAX_IMAGES {
            return Err(format!("the project holds {} pictures already; take one away first", m.images.len()));
        }
        m.images.insert(id.clone(), picture.clone());
    }
    Ok(())
}

impl ObjectEntry {
    /// Object `name` of `m`, with the materials it's made of that `m`'s library has.
    pub fn of(m: &Model, name: &str) -> Option<ObjectEntry> {
        let object = m.objects.get(name)?.clone();
        let materials = object.materials().into_iter().filter_map(|n| Some((n.to_string(), MaterialEntry::of(m, n)?))).collect();
        Some(ObjectEntry { object, materials })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("openarchistudio-fav-{name}-{}", std::process::id()))
    }

    #[test]
    fn favorites_are_written_whole_and_read_back_and_a_missing_file_has_none() {
        let path = scratch("rw").join("deep").join("favorites.json");
        assert_eq!(Favorites::read(&path), Ok(Favorites::default()));
        let m = Model::new("x");
        let mut f = Favorites { version: 2, ..Favorites::default() };
        f.materials.insert("Mine".into(), MaterialEntry::of(&m, "Brick").unwrap());
        f.objects.insert("Table".into(), ObjectEntry::of(&m, "Table").unwrap());
        f.write(&path).unwrap();
        let data: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(data["objects"]["Table"]["object"]["variants"].is_object());
        assert!(data.get("families").is_none());
        assert!(!path.with_extension("json.part").exists(), "no part of it left behind");
        assert_eq!(Favorites::read(&path).unwrap(), f);
        // An object brings the materials it's made of; a material of a pattern, no pictures.
        assert!(f.objects["Table"].materials.contains_key("Timber") && f.materials["Mine"].images.is_empty());
        std::fs::remove_dir_all(scratch("rw")).unwrap();
    }

    #[test]
    fn a_file_that_isnt_one_or_holds_more_than_it_may_is_refused_and_never_crashes_it() {
        let path = scratch("bad");
        std::fs::create_dir_all(&path).unwrap();
        let file = path.join("favorites.json");
        for (text, says) in [
            ("not json", "isn't a favorites file"),
            (r#"{"materials": {"": {"material": {"color": [1, 2, 3]}}}}"#, "name"),
            (
                r#"{"materials": {"X": {"material": {"color": [1, 2, 3], "texture": {"kind": "image", "size": [10, 10], "image": "nope"}}}}}"#,
                "picture",
            ),
            (r#"{"materials": {"X": {"material": {"color": [1, 2, 3], "texture": {"kind": "brick", "size": [0, 10]}}}}}"#, "tile"),
            (r#"{"extra": 1}"#, "unknown field"),
            (r#"{"families": {"F": {"family": {"types": {}}}}}"#, "type"),
        ] {
            std::fs::write(&file, text).unwrap();
            let e = Favorites::read(&file).unwrap_err();
            assert!(e.contains(says), "{text}: {e}");
        }
        // More than a kind may hold.
        let mut many = Favorites::default();
        for i in 0..=MAX_FAVORITES {
            many.materials.insert(
                format!("M{i}"),
                MaterialEntry { material: Material::default(), fill_patterns: BTreeMap::new(), images: BTreeMap::new() },
            );
        }
        assert!(many.check().unwrap_err().contains("more than"));
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn a_favorite_comes_into_another_project_with_its_pictures_once() {
        let mut from = Model::new("a");
        let png = {
            let rgba: Vec<u8> = (0..16).flat_map(|_| [10, 200, 30, 255]).collect();
            tiny_skia::Pixmap::from_vec(rgba, tiny_skia::IntSize::from_wh(4, 4).unwrap()).unwrap().encode_png().unwrap()
        };
        let picture = Picture::import("grass", &png).unwrap();
        let id = picture.id();
        from.images.insert(id.clone(), picture);
        let mut texture = crate::texture::Texture::new(crate::texture::Kind::Image);
        texture.image = id.clone();
        let paint = Paint::Image { source: "grass".into(), size: [400., 400.], angle: 0., picture: Some(id.clone()) };
        from.fill_patterns.insert("Grass tile".into(), FillPattern { paint: Some(paint), ..Default::default() });
        from.materials.insert("Grass".into(), Material { surface_pattern: Some("Grass tile".into()), ..Material::default() });
        let mut tiled = MaterialEntry::of(&from, "Grass").unwrap();
        assert_eq!(tiled.images.keys().collect::<Vec<_>>(), [&id]);
        tiled.images.clear();
        assert!(tiled.check_fills().is_err());
        from.materials.get_mut("Grass").unwrap().texture = Some(texture);
        let entry = MaterialEntry::of(&from, "Grass").unwrap();
        assert_eq!(entry.images.keys().collect::<Vec<_>>(), [&id]);
        let mut into = Model::new("b");
        let before = into.images.len();
        entry.bring_into(&mut into, "Lawn").unwrap();
        entry.bring_into(&mut into, "Meadow").unwrap();
        assert_eq!((into.images.len(), into.materials["Lawn"] == into.materials["Meadow"]), (before + 1, true));
        assert_eq!(into.fill_patterns["Grass tile"], from.fill_patterns["Grass tile"]);
        into.sync_library();
        assert_eq!(into.check(), Ok(()));
        // No room for another picture, and it says so.
        let mut full = Model::new("c");
        for k in full.images.len()..MAX_IMAGES {
            let rgba: Vec<u8> = (0..4).flat_map(|_| [k as u8, (k >> 8) as u8, 0, 255]).collect();
            let png = tiny_skia::Pixmap::from_vec(rgba, tiny_skia::IntSize::from_wh(2, 2).unwrap()).unwrap().encode_png().unwrap();
            let p = Picture::import("x", &png).unwrap();
            full.images.insert(p.id(), p);
        }
        assert_eq!(full.images.len(), MAX_IMAGES);
        assert!(entry.bring_into(&mut full, "Lawn").unwrap_err().contains("pictures already"));
    }
}
