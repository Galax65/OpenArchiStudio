//! Native project files and the extensions accepted for opening and linking older models.
use std::path::{Path, PathBuf};

/// A project's, which Save As offers first.
pub const PROJECT: &str = "arch";
/// A project's backup, the recovery copy autosave keeps.
pub const BACKUP: &str = "bimb";
pub const TEMPLATE: &str = "bimt";
pub const FAMILY: &str = "bimf";
/// A project's assets taken out to share: materials, fill types and patterns, line patterns and styles, and pictures
/// (`bima.rs`).
pub const ASSETS: &str = "bima";
/// A technical standard of the project's, taken out to share or brought back (`standards.rs`).
pub const STANDARD: &str = "bimstd";

/// Older project files can be opened, but Save As always suggests the native extension.
pub const LEGACY: [&str; 3] = ["bimc", "bimcraft", "revcraft"];
/// A family before the short names.
pub const OLD_FAMILY: &str = "json";

/// Every extension a project is read under, the default first.
pub const PROJECTS: [&str; 6] = [PROJECT, TEMPLATE, BACKUP, LEGACY[0], LEGACY[1], LEGACY[2]];
/// Native models and IFC files offered by the project and link dialogs.
pub const MODELS: [&str; 7] = [PROJECT, TEMPLATE, BACKUP, LEGACY[0], LEGACY[1], LEGACY[2], "ifc"];
/// What Save As offers: a project or a template.
pub const SAVED: [&str; 2] = [PROJECT, TEMPLATE];
/// What a family dialog lists, the one Save Family writes first.
pub const FAMILIES: [&str; 2] = [FAMILY, OLD_FAMILY];

fn has<S: AsRef<str>>(path: &Path, extensions: &[S]) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| extensions.iter().any(|x| e.eq_ignore_ascii_case(x.as_ref())))
}

/// Whether `path` is named as a project of any of its names.
pub fn is_project(path: &Path) -> bool {
    has(path, &PROJECTS)
}

pub fn is_legacy_project(path: &Path) -> bool {
    has(path, &LEGACY)
}

/// Whether `path` is named as a family at sight. A `.json` is not: it may be anything, and one that holds a project opens as one.
pub fn is_family(path: &Path) -> bool {
    has(path, &[FAMILY])
}

/// The file name a dialog offers for `stem`: no path in it, and `.ext`.
pub fn file_name(stem: &str, ext: &str) -> String {
    format!("{}.{ext}", stem.replace(['/', '\\'], "-"))
}

/// `path` as typed in a save dialog: kept if it ends in one of `extensions`, else with the first.
pub fn named<S: AsRef<str>>(path: PathBuf, extensions: &[S]) -> PathBuf {
    match extensions.first() {
        Some(first) if !has(&path, extensions) => path.with_extension(first.as_ref()),
        _ => path,
    }
}
