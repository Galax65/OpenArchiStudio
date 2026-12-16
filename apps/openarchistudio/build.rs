//! Embed the OpenArchiStudio icon in the Windows executable.

#[path = "../../packaging/windows/icon.rs"]
mod icon;

fn main() -> Result<(), String> {
    // With full DWARF, the debug executable exceeds the Windows loader's 2 GiB image limit.
    // Keep the debug info in the object files but omit it from the MinGW desktop binary.
    if std::env::var("TARGET").as_deref() == Ok("x86_64-pc-windows-gnu") && std::env::var("PROFILE").as_deref() == Ok("debug") {
        println!("cargo:rustc-link-arg-bin=OpenArchiStudio=-Wl,--strip-debug");
    }
    icon::embed()
}
