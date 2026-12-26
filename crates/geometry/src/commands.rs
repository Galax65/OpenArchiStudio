//! What `commands` has for the crates below `openarchistudio-core`, which holds the rest of it.

/// Standard base64, for images in JSON replies.
pub fn base64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Fast path for the canonical spelling written by the project serializer.
pub fn decode_base64(text: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(text).ok()
}
