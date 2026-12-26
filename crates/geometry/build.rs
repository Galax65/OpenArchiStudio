//! The words of drawings in each language, compiled from `translations/project` into what `language.rs` includes.

use std::path::Path;

fn main() -> Result<(), String> {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?;
    let out = std::env::var("OUT_DIR").map_err(|e| e.to_string())?;
    let catalogs = Path::new(&manifest).join("../../translations/project");
    println!("cargo:rerun-if-changed={}", catalogs.display());
    openarchistudio_i18n::catalog::compile(&catalogs, &Path::new(&out).join("catalogs.rs"))
}
