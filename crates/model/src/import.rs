//! What `import` has for the crates below `openarchistudio-exchange`, which holds the rest of it.

pub fn parameter_name(raw: &str) -> Option<String> {
    let spaced: String = raw.chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { ' ' }).collect();
    Some(spaced.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|n| crate::object::nameable(n))
}
