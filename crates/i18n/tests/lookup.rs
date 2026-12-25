//! Exercise the public lookup API from outside the crate. Keeping an integration target here also gives integration and
//! window builds the same dependencies of the catalog tests (see crates/verify/CLAUDE.md).
use openarchistudio_i18n::{Catalogs, msg, translated};

#[test]
fn lookup_keeps_contexts_separate_and_missing_messages_fall_back() {
    static CATALOGS: Catalogs =
        &[("en", &[("", "Save", "Do not replace English")]), ("pt", &[("", "Save", "Salvar"), ("verb", "Open", "Abrir")])];
    assert_eq!(translated(CATALOGS, "pt", "", "Save"), Some("Salvar"));
    assert_eq!(translated(CATALOGS, "pt", "verb", "Open"), Some("Abrir"));
    for (language, context, english) in [("en", "", "Save"), ("fr", "", "Save"), ("pt", "", "Open"), ("pt", "verb", "Missing")] {
        assert_eq!(translated(CATALOGS, language, context, english).unwrap_or(english), english);
    }
    assert_eq!(msg!("verb", "Open"), "Open");
}
