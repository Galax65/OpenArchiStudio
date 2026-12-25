use rune::{Key, Mods};

use super::*;

#[test]
fn a_chord_is_written_as_the_core_table_writes_it() {
    let m = |cmd, shift, alt| Mods { cmd, shift, alt, ..Mods::default() };
    assert_eq!(written(&Key::Command('z'), m(true, false, false)).as_deref(), Some("Ctrl+Z"));
    assert_eq!(written(&Key::Command('z'), m(true, true, false)).as_deref(), Some("Ctrl+Shift+Z"));
    assert_eq!(written(&Key::Command(','), m(true, false, false)).as_deref(), Some("Ctrl+,"));
    assert_eq!(written(&Key::Function(3), Mods::default()).as_deref(), Some("F3"));
    assert_eq!(written(&Key::Delete, Mods::default()).as_deref(), Some("Delete"));
    assert_eq!(written(&Key::Function(8), m(false, true, false)).as_deref(), Some("Shift+F8"));
    assert_eq!(written(&Key::Escape, Mods::default()), None);
    assert_eq!(written(&Key::Command(' '), m(true, false, false)), None);
}

#[test]
fn the_listing_has_every_chord_with_what_it_does_and_nothing_else() {
    let text = listing();
    for (_, keys) in shortcuts::CHORDS {
        for key in keys.iter() {
            assert!(text.contains(key), "{key}");
        }
    }
    assert_eq!(text.lines().count(), shortcuts::CHORDS.len(), "{text}");
    assert!(text.lines().any(|l| l == "F8  Alignment Guides"), "a label as the window says it: {text}");
    assert!(text.lines().all(|l| !l.ends_with("  ")), "no row without its words");
}

#[test]
fn an_action_is_listed_once() {
    let mut labels = ACTIONS.to_vec();
    labels.sort_unstable();
    labels.dedup();
    assert_eq!(labels.len(), ACTIONS.len());
}
