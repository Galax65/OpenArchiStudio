//! What the window runs by name ([`Target`]), its own actions that Find lists ([`ACTIONS`]), and a chord written as the core's table
//! (`shortcuts`) writes it. No toolkit but the key itself, tested without a window.

use openarchistudio_core::engine;
use openarchistudio_core::shortcuts;
use openarchistudio_i18n::msg;

use crate::lang::t;

/// What the window can be asked to run (`App::run_target`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// A core command, by id (`wall`, `undo`): a tool, a form or an immediate command, as this window has it.
    Command(&'static str),
    /// One of the window's own actions, by its English label ([`ACTIONS`]).
    Desktop(&'static str),
}

/// The window's own actions, by their English labels: Find lists each, and `App::run_target` does it.
pub const ACTIONS: &[&str] = &[
    msg!("Modify"),
    msg!("3D View"),
    msg!("Zoom to Fit"),
    msg!("Fly Mode"),
    msg!("Wireframe"),
    msg!("Hidden Line"),
    msg!("Shaded"),
    msg!("Hide Element"),
    msg!("Hide Category"),
    msg!("Temporary Hide Element"),
    msg!("Temporary Hide Category"),
    msg!("Temporary Isolate Element"),
    msg!("Temporary Isolate Category"),
    msg!("Reset Temporary Hide/Isolate"),
    msg!("Reveal Hidden Elements"),
    msg!("Create Similar"),
    msg!("Select All Instances"),
    msg!("Convert to Sketch"),
    msg!("Separate Storeys"),
    msg!("Alignment Guides"),
    msg!("Snap to Endpoints"),
    msg!("Snap to Midpoints"),
    msg!("Snap to Intersections"),
    msg!("Snap to Centres"),
    msg!("Snap to Perpendiculars"),
    msg!("Snap to Quadrants"),
    msg!("Snap to Tangents"),
    msg!("Snap to Nearest"),
    msg!("Snaps Off"),
    msg!("Turn Snap Override Off"),
    msg!("Keyboard Shortcuts"),
];

/// A chord as the core's table writes it (`Ctrl+Shift+Z`, `F3`, `Delete`), for the key that was pressed: None for a key that is not
/// one a chord names.
pub fn written(key: &rune::Key, mods: rune::Mods) -> Option<String> {
    use rune::Key;
    let name = match key {
        Key::Command(c) if !c.is_control() && !c.is_whitespace() => c.to_ascii_uppercase().to_string(),
        Key::Function(n) => format!("F{n}"),
        Key::Delete => "Delete".to_string(),
        _ => return None,
    };
    let mut parts: Vec<&str> = Vec::new();
    if mods.cmd {
        parts.push("Ctrl");
    }
    if mods.shift {
        parts.push("Shift");
    }
    if mods.alt {
        parts.push("Alt");
    }
    parts.push(&name);
    Some(parts.join("+"))
}

/// The words of what a chord's action does, in English: a command's label, or the window's own action named.
fn action_label(action: &str) -> &str {
    if let Some(id) = action.strip_prefix("cmd.") {
        return engine::find(id).map_or(id, |c| c.label);
    }
    match action {
        "ui.find" => "Find",
        "ui.settings" => "Settings",
        "ui.settings.shortcuts" => "Keyboard Shortcuts",
        "ui.palette.properties" => "Properties",
        "ui.palette.browser" => "Project Browser",
        "ui.file.save_as" => "Save As",
        "ui.file.export_pdf" => "Export",
        "ui.view.home" => "Home",
        "ui.view.zoom_fit" => "Zoom to Fit",
        "ui.view.3d" => "3D View",
        "ui.view.plan" => "Plan",
        "ui.view.alignment_guides" => "Alignment Guides",
        "ui.tool.mirror_draw" => msg!("Mirror Draw Axis"),
        other => other,
    }
}

/// Keyboard Shortcuts' text: the chords, each with what it does in the interface's words. The list is read-only: egui's dialog also rebinds
/// a key, which is a profile's job here when profiles come.
pub fn listing() -> String {
    let mut out = String::new();
    for (action, keys) in shortcuts::CHORDS {
        out.push_str(&format!("{}  {}\n", keys.join(", "), t(action_label(action))));
    }
    out
}

#[cfg(test)]
mod tests;
