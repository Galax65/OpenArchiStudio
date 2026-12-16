//! Embed the OpenArchiStudio icon in the Windows executable.

#[path = "../../packaging/windows/icon.rs"]
mod icon;

fn main() -> Result<(), String> {
    icon::embed()
}
