use openarchistudio_core::engine;
use openarchistudio_core::shortcuts::*;

#[test]
fn a_chord_names_the_action_it_runs() {
    assert_eq!(chord("Ctrl+Z"), Some("cmd.undo"));
    assert_eq!(chord("ctrl+shift+z"), Some("cmd.redo"));
    assert_eq!(chord("Ctrl+Y"), Some("cmd.redo"));
    assert_eq!(chord("F3"), Some("ui.view.3d"));
    assert_eq!(chord("Delete"), Some("cmd.delete"));
    assert_eq!(chord("Ctrl+Q"), None);
    let mut all: Vec<String> = CHORDS.iter().flat_map(|(_, k)| k.iter().map(|k| k.to_ascii_lowercase())).collect();
    let n = all.len();
    all.sort();
    all.dedup();
    assert_eq!(all.len(), n, "a chord runs one action");
    for (action, _) in CHORDS {
        match action.strip_prefix("cmd.") {
            Some(id) => assert!(engine::find(id).is_some_and(|c| c.id == id), "{action} is a command"),
            None => assert!(action.starts_with("ui."), "{action}"),
        }
    }
}
