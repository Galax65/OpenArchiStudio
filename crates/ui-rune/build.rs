//! Compile the interface catalogs and embed the Windows icon.

use std::{env, path::Path};

#[path = "../../packaging/windows/icon.rs"]
mod icon;

fn main() -> Result<(), String> {
    let root = env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?;
    let out = env::var("OUT_DIR").map_err(|e| e.to_string())?;
    openarchistudio_i18n::catalog::compile(&Path::new(&root).join("../../translations/ui"), &Path::new(&out).join("catalogs.rs"))?;
    icon::embed()
}
