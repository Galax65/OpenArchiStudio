//! What `inquiry` has for the crates below `openarchistudio-core`, which holds the rest of it.

use crate::model::Guid;

/// The most a list may say, in characters, and the most names it may hold.
pub const MAX_LIST: usize = 1 << 20;

pub const MAX_NAMES: usize = 10_000;

/// The names a list holds, as pasted: separated by spaces, commas, semicolons or lines; too long a list is cut at
/// [`MAX_LIST`] characters and [`MAX_NAMES`] names. What an object document's Select by ID reads too (`object::select`).
pub fn words(text: &str) -> impl Iterator<Item = &str> {
    let end = (0..=MAX_LIST.min(text.len())).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
    let text = text.get(..end).unwrap_or_default();
    text.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';')).filter(|w| !w.is_empty()).take(MAX_NAMES)
}

/// The GUID `word` is, however written, or the id it is (a pending GUID).
pub fn guid_of(word: &str) -> Option<Guid> {
    let word = word.trim().trim_matches(|c| matches!(c, '"' | '\''));
    Guid::parse(word)
        .or_else(|| {
            // A GUID without its dashes: 32 hex digits.
            (word.len() == 32 && word.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| u128::from_str_radix(word, 16).ok())
                .flatten()
                .map(Guid::from_u128)
        })
        .or_else(|| crate::ifc::expand(word).map(Guid::from_u128))
}
