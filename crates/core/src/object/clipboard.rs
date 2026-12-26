//! What `object::clipboard` has beside its part in `openarchistudio-parametric`.

pub use openarchistudio_exchange::object::clipboard::*;

/// Whether `text` looks like an object's clipboard, without reading it.
pub fn is_object_clipboard(text: &str) -> bool {
    crate::clipboard::marked(text, KIND)
}
