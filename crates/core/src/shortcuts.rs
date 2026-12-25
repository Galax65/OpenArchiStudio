//! The desktop's chords as data a front end matches what is pressed against. Rune reads them; the egui window has its own profile
//! (`crates/ui-egui/src/shortcuts.rs`).

/// The chords the OpenArchiStudio profile starts with, by the action each runs. Ctrl is the platform's primary modifier (Cmd on a Mac).
pub const CHORDS: &[(&str, &[&str])] = &[
    ("cmd.save", &["Ctrl+S"]),
    ("ui.file.save_as", &["Ctrl+Shift+S"]),
    ("cmd.open", &["Ctrl+O"]),
    ("cmd.new", &["Ctrl+N"]),
    ("ui.find", &["Ctrl+K"]),
    ("ui.settings", &["Ctrl+,"]),
    ("ui.settings.shortcuts", &["Ctrl+Shift+K"]),
    ("ui.palette.properties", &["Ctrl+1"]),
    ("ui.palette.browser", &["Ctrl+2"]),
    ("ui.file.export_pdf", &["Ctrl+P"]),
    ("ui.view.home", &["Ctrl+D"]),
    ("cmd.undo", &["Ctrl+Z"]),
    ("cmd.redo", &["Ctrl+Shift+Z", "Ctrl+Y"]),
    ("cmd.delete", &["Delete"]),
    ("cmd.copy", &["Ctrl+Shift+D"]),
    ("cmd.rotate", &["Ctrl+R"]),
    ("cmd.mirror", &["Ctrl+M"]),
    ("ui.tool.mirror_draw", &["Ctrl+Shift+M"]),
    ("cmd.offset", &["Ctrl+Shift+O"]),
    ("cmd.corner", &["Ctrl+T"]),
    ("cmd.split", &["Ctrl+Shift+T"]),
    ("cmd.align", &["Ctrl+Shift+A"]),
    ("ui.view.zoom_fit", &["Ctrl+0"]),
    ("ui.view.3d", &["F3"]),
    ("ui.view.plan", &["F2"]),
    ("ui.view.alignment_guides", &["F8"]),
];

/// The action a chord names (`Ctrl+Z`, `F3`, `Delete`), as an action id: `cmd.<command id>` or `ui.<area>.<action>`. A chord is
/// written as the shortcuts dialog writes it: modifiers in the order Ctrl, Shift, Alt, then the key.
pub fn chord(written: &str) -> Option<&'static str> {
    CHORDS.iter().find(|(_, keys)| keys.iter().any(|k| k.eq_ignore_ascii_case(written))).map(|(action, _)| *action)
}

#[cfg(test)]
mod tests;
