//! The window's keys, driven as a person drives it, headless: the chords of the core's table, letters that do nothing by themselves, and
//! the keys a dialog has.

use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::{on_key, poll, view};
use crate::app::App;
use crate::views::ViewKind;

fn window() -> Runtime<App> {
    let mut rt = Runtime::new(App::sample(), view, (1280.0, 800.0), Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    rt.poll = Some(poll);
    for _ in 0..3 {
        rt.frame(0.0);
    }
    rt
}

fn press(rt: &mut Runtime<App>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    for _ in 0..2 {
        rt.frame(0.0);
    }
}

fn type_letters(rt: &mut Runtime<App>, letters: &str) {
    for c in letters.chars() {
        press(rt, Key::Text(c.to_string()), Mods::default());
    }
}

fn ctrl() -> Mods {
    Mods { cmd: true, ..Mods::default() }
}

#[test]
fn letters_typed_with_no_field_open_do_nothing() {
    let mut rt = window();
    type_letters(&mut rt, "WA");
    assert_eq!(rt.state.tool, None);
    assert!(!rt.state.dialogs.any());
}

#[test]
fn a_chord_opens_find_and_closes_it_again() {
    let mut rt = window();
    press(&mut rt, Key::Command('k'), ctrl());
    assert!(rt.state.dialogs.any(), "Ctrl+K opens Find");
    press(&mut rt, Key::Command('k'), ctrl());
    assert!(!rt.state.dialogs.any());
}

#[test]
fn the_chords_of_the_core_table_run_the_actions_they_name() {
    let mut rt = window();
    press(&mut rt, Key::Function(3), Mods::default());
    assert_eq!(rt.state.view, ViewKind::View3D(None), "F3");
    press(&mut rt, Key::Function(2), Mods::default());
    assert!(matches!(rt.state.view, ViewKind::Plan(_)), "F2");
    let fitted = rt.state.camera;
    rt.state.zoom_by(2.0);
    press(&mut rt, Key::Command('0'), ctrl());
    assert_eq!(rt.state.camera, fitted, "Ctrl+0 is Zoom to Fit");
    press(&mut rt, Key::Command('r'), ctrl());
    assert_eq!(rt.state.tool, Some("rotate"), "Ctrl+R is Rotate");
    press(&mut rt, Key::Command('q'), ctrl());
    assert_eq!(rt.state.tool, Some("rotate"), "a chord the table does not have does nothing");
}

#[test]
fn ctrl_s_saves_through_the_dialog_a_project_with_no_file_asks_for_and_ctrl_o_asks_which_to_open() {
    let dir = std::env::temp_dir().join(format!("openarchistudio-rune-keys-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let file = dir.join("house.arch");
    let mut rt = window();
    press(&mut rt, Key::Command('s'), ctrl());
    assert_eq!(rt.file_dialog().map(|(kind, _)| kind), Some(rune::FileDialogKind::Save), "a project with no file asks where");
    rt.resolve_file_dialog(Some(file.clone())).expect("the dialog answers");
    rt.frame(0.0);
    assert!(file.exists(), "saved through the engine: {:?}", rt.state.message);
    press(&mut rt, Key::Command('s'), ctrl());
    assert!(rt.file_dialog().is_none(), "a project with a file saves without asking");
    press(&mut rt, Key::Command('o'), ctrl());
    assert_eq!(rt.file_dialog().map(|(kind, _)| kind), Some(rune::FileDialogKind::Open));
    rt.resolve_file_dialog(None).expect("a cancelled dialog");
    press(&mut rt, Key::Command('p'), ctrl());
    assert_eq!(rt.file_dialog().map(|(kind, _)| kind), Some(rune::FileDialogKind::Save), "Ctrl+P asks where to write the PDF");
    rt.resolve_file_dialog(None).expect("a cancelled dialog");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_dialog_open_the_windows_keys_wait_and_escape_is_the_dialogs_as_egui_has_it() {
    // egui's `keys_taken`: a dialog, Find or a menu has the keys and the window's own wait; Escape closes the dialog and is nothing of the
    // plan's or the 3D view's while it is open. This window decided the same, and what a press held on the canvas does is the pointer's.
    let mut rt = window();
    rt.update(|s, _| {
        s.set_tool("wall");
    });
    assert_eq!(rt.state.tool, Some("wall"));
    rt.update(|s, _| s.toggle_find());
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert!(rt.state.dialogs.any());
    press(&mut rt, Key::Escape, Mods::default());
    assert_eq!(rt.state.tool, Some("wall"), "Escape is the dialog's while it is open: the tool is still in hand");
    rt.update(|s, _| s.close_dialogs());
    press(&mut rt, Key::Escape, Mods::default());
    assert_eq!(rt.state.tool, None, "the dialog gone, Escape is the plan's again");
}
