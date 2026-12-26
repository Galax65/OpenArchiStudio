//! Native shared object inputs. A GUID identifies one name and kind across
//! objects and projects. Groups and editability travel with the definition.

use crate::ids::Guid;
use crate::model::MAX_TEXT;
use crate::object::Category;
use crate::object::Kind;
use crate::object::nameable;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;

/// The largest file read or written, bytes.
pub const MAX_FILE: u64 = 4 << 20;

/// The longest description, in characters.
pub const MAX_DESCRIPTION: usize = 1024;

pub const EXTENSION: &str = "oasshared";

const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileGroup {
    pub id: u32,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub guid: Guid,
    pub name: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<Category>,
    pub group: u32,
    pub visible: bool,
    pub description: String,
    pub modifiable: bool,
}

impl Definition {
    fn check(&self) -> Result<(), String> {
        if (self.kind == Kind::ObjectVariant) != self.of.is_some() {
            return Err(format!("shared parameter `{}`: specify `of` only and always for a variant", self.name));
        }
        if !nameable(&self.name) {
            return Err(format!(
                "shared parameter `{}`: a name starts with a letter and holds letters, digits, `_` and spaces, up to {MAX_TEXT}",
                self.name
            ));
        }
        field_ok("description", &self.description, MAX_DESCRIPTION, true).map_err(|e| format!("shared parameter `{}`: {e}", self.name))?;
        if self.guid.pending().is_some() || self.guid.is_nil() {
            return Err(format!("shared parameter `{}`: its GUID is xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx, not {}", self.name, self.guid));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedFile {
    pub oasshared: u32,
    pub groups: Vec<FileGroup>,
    pub parameters: Vec<Definition>,
}

impl Default for SharedFile {
    fn default() -> Self {
        Self { oasshared: VERSION, groups: Vec::new(), parameters: Vec::new() }
    }
}

fn field_ok(what: &str, text: &str, most: usize, empty: bool) -> Result<(), String> {
    if !empty && text.trim().is_empty() {
        return Err(format!("no {what}"));
    }
    if text.chars().any(char::is_control) {
        return Err(format!("its {what} holds a control character"));
    }
    if text.chars().count() > most {
        return Err(format!("its {what} is longer than {most} characters"));
    }
    Ok(())
}

impl SharedFile {
    fn check(&self) -> Result<(), String> {
        if self.oasshared != VERSION {
            return Err(format!("unsupported OASSHARED version {}", self.oasshared));
        }
        let mut ids = BTreeSet::new();
        let mut groups = BTreeSet::new();
        for group in &self.groups {
            field_ok("group name", &group.name, MAX_TEXT, false)?;
            if group.id == 0 || !ids.insert(group.id) || !groups.insert(&group.name) {
                return Err(format!("invalid or duplicate group `{}` ({})", group.name, group.id));
            }
        }
        let mut guids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for p in &self.parameters {
            p.check()?;
            if !ids.contains(&p.group) {
                return Err(format!("shared parameter `{}`: unknown group {}", p.name, p.group));
            }
            if !guids.insert(p.guid) || !names.insert(&p.name) {
                return Err(format!("duplicate shared parameter `{}` or GUID {}", p.name, p.guid));
            }
        }
        Ok(())
    }

    fn check_path(path: &Path) -> Result<(), String> {
        if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case(EXTENSION)) {
            return Err(format!("{}: expected an .{EXTENSION} file", path.display()));
        }
        Ok(())
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        Self::check_path(path)?;
        let at = path.display();
        let size = std::fs::metadata(path).map_err(|e| format!("{at}: {e}"))?.len();
        if size > MAX_FILE {
            return Err(format!("{at} is too large ({size} bytes; a shared parameters file is at most {MAX_FILE})"));
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path).and_then(|f| f.take(MAX_FILE + 1).read_to_end(&mut bytes)).map_err(|e| format!("{at}: {e}"))?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(format!("{at} is too large (a shared parameters file is at most {MAX_FILE} bytes)"));
        }
        let file: Self = serde_json::from_slice(&bytes).map_err(|e| format!("{at}: {e}"))?;
        file.check().map_err(|e| format!("{at}: {e}"))?;
        Ok(file)
    }

    pub fn write(&self, path: &Path) -> Result<(), String> {
        Self::check_path(path)?;
        self.check()?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(format!("{}: it would be larger than {MAX_FILE} bytes", path.display()));
        }
        crate::project_file::write(path, &bytes)
    }

    /// Its group named `name`.
    pub fn group(&self, name: &str) -> Option<&FileGroup> {
        self.groups.iter().find(|g| g.name == name)
    }

    /// A new group named `name`, numbered after the highest: its number.
    pub fn add_group(&mut self, name: &str) -> Result<u32, String> {
        field_ok("name", name, MAX_TEXT, false).map_err(|e| format!("a group: {e}"))?;
        if self.group(name).is_some() {
            return Err(format!("the file has a group `{name}` already"));
        }
        let id =
            self.groups.iter().map(|g| g.id).max().unwrap_or(0).checked_add(1).ok_or("the file's groups are numbered as far as they go")?;
        self.groups.push(FileGroup { id, name: name.to_string() });
        Ok(id)
    }

    /// A new parameter: a name an object parameter can have, one the file hasn't, a GUID it hasn't, in a group it has.
    pub fn add(&mut self, p: Definition) -> Result<(), String> {
        p.check()?;
        if let Some(q) = self.parameters.iter().find(|q| q.guid == p.guid) {
            return Err(format!("the file has GUID {} already, as `{}`", p.guid, q.name));
        }
        if let Some(q) = self.parameters.iter().find(|q| q.name == p.name) {
            return Err(format!("the file has a parameter `{}` already, as {}", p.name, q.guid));
        }
        if !self.groups.iter().any(|g| g.id == p.group) {
            return Err(format!("the file has no group {}", p.group));
        }
        self.parameters.push(p);
        Ok(())
    }
}
