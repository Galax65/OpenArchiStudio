//! What `object::styles` has for the crates below `openarchistudio-model`, which holds the rest of it.

use super::Kind;
use super::ObjectDefinition;
use crate::lines::LineStyle;
use crate::lines::SOLID;
use std::collections::BTreeSet;

/// The most entries of each kind an object carries.
pub const MAX_ENTRIES: usize = 256;

/// What an object's symbols name: the line styles of its lines and arcs, the filled region types of its annotation fills,
/// and the fill patterns of a component's fills.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Used {
    pub line_styles: BTreeSet<String>,
    pub region_types: BTreeSet<String>,
    pub fill_patterns: BTreeSet<String>,
}

impl ObjectDefinition {
    /// What its symbols name, own or not, themselves or through the values its parameters and its types have.
    pub fn used_styles(&self) -> Used {
        let mut u = Used::default();
        for s in &self.symbols {
            if let Some(style) = s.style.as_ref().filter(|name| !self.chooses(Kind::LineStyle, name)) {
                u.line_styles.insert(style.clone());
            }
            if let Some(f) = &s.fill {
                if let Some(t) = &f.type_name {
                    u.region_types.insert(t.clone());
                }
                if let Some(p) = f.pattern.as_ref().filter(|name| !self.chooses(Kind::FillPattern, name)) {
                    u.fill_patterns.insert(p.clone());
                }
            }
        }
        for p in &self.parameters {
            let names = match p.kind {
                Kind::LineStyle => &mut u.line_styles,
                Kind::FillPattern => &mut u.fill_patterns,
                _ => continue,
            };
            let values = std::iter::once(&p.value).chain(self.types.values().filter_map(|t| t.get(&p.name)));
            names.extend(values.filter_map(serde_json::Value::as_str).filter(|name| !name.is_empty()).map(str::to_owned));
        }
        u
    }

    /// Whether what it carries is sound: at most [`MAX_ENTRIES`] of each kind, each named and sound as a project's is. A
    /// style's pattern, or a region type's, that it doesn't carry is the project's, which the project's check reads once it
    /// is loaded.
    pub(super) fn check_styles(&self) -> Result<(), String> {
        let counts = [
            ("line styles", self.line_styles.len()),
            ("line patterns", self.line_patterns.len()),
            ("fill patterns", self.fill_patterns.len()),
            ("filled region types", self.region_types.len()),
        ];
        for (what, n) in counts {
            if n > MAX_ENTRIES {
                return Err(format!("it carries {n} {what}; an object carries at most {MAX_ENTRIES}"));
            }
        }
        let names =
            self.line_styles.keys().chain(self.line_patterns.keys()).chain(self.fill_patterns.keys()).chain(self.region_types.keys());
        for n in names {
            if n.trim().is_empty() || n.chars().count() > crate::model::MAX_TEXT {
                return Err(format!("`{n}`: a style's name is 1 to {} characters", crate::model::MAX_TEXT));
            }
        }
        if self.line_patterns.contains_key(SOLID) {
            return Err(format!("`{SOLID}` is a line with no pattern; a pattern of its own is named otherwise"));
        }
        for (n, p) in &self.line_patterns {
            p.check(n)?;
        }
        for (n, s) in &self.line_styles {
            // Its pen and colour here; a pattern it doesn't carry is checked in the project.
            let own = s.pattern.as_ref().is_none_or(|p| self.line_patterns.contains_key(p));
            let alone = LineStyle { pattern: if own { s.pattern.clone() } else { None }, ..s.clone() };
            alone.check(n, &self.line_patterns)?;
        }
        for (n, p) in &self.fill_patterns {
            p.check(n)?;
        }
        Ok(())
    }
}
