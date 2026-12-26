//! An object's own line styles, line patterns, fill patterns and filled region types, as Revit's object carries its own: what
//! its symbols are drawn in goes with it, in its file and into a project. Loaded (the `object` command), the ones its symbols
//! use come into the project, and the patterns those name; a name the project has already keeps the project's, and where the
//! object's differs a warning says the project's is used ([`bring_in`]). The Object Editor draws an object in its own
//! ([`lay_over`]), so what it shows is what the object carries.

use super::ObjectDefinition;
use crate::lines::SOLID;
use crate::model::Model;
pub use openarchistudio_parametric::object::styles::*;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// What the object named `name` (and `others`, the shared objects it brings) carries that its symbols use, put into `m`:
/// each line style, filled region type and fill pattern the project hasn't, and the patterns those name; one the project has
/// stays the project's. The warnings, one for each the object's own differs from the project's.
pub fn bring_in(m: &mut Model, name: &str, objects: &[&ObjectDefinition]) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut said = BTreeSet::new();
    for f in objects {
        let used = f.used_styles();
        let mut line_patterns: BTreeSet<String> = BTreeSet::new();
        let mut fill_patterns: BTreeSet<String> = used.fill_patterns.clone();
        for n in &used.line_styles {
            if let Some(brought) = take(&mut m.line_styles, &f.line_styles, n, "line style", name, &mut said, &mut warnings) {
                line_patterns.extend(brought.pattern.clone());
            }
        }
        for n in &used.region_types {
            if let Some(brought) = take(&mut m.region_types, &f.region_types, n, "filled region type", name, &mut said, &mut warnings) {
                fill_patterns.extend(brought.foreground.clone());
                fill_patterns.extend(brought.background.clone());
            }
        }
        for n in line_patterns.iter().filter(|p| p.as_str() != SOLID) {
            take(&mut m.line_patterns, &f.line_patterns, n, "line pattern", name, &mut said, &mut warnings);
        }
        for n in &fill_patterns {
            take(&mut m.fill_patterns, &f.fill_patterns, n, "fill pattern", name, &mut said, &mut warnings);
        }
    }
    warnings
}

/// Entry `n` of the object's `own` into the project's `project`: put in, and given back, where the project hasn't it; kept
/// the project's where it has, a warning in `warnings` where the object's differs (once for each, `said`).
#[allow(clippy::too_many_arguments)]
fn take<T: Clone + PartialEq>(
    project: &mut BTreeMap<String, T>,
    own: &BTreeMap<String, T>,
    n: &str,
    what: &str,
    object: &str,
    said: &mut BTreeSet<String>,
    warnings: &mut Vec<String>,
) -> Option<T> {
    let theirs = own.get(n)?;
    match project.get(n) {
        Some(ours) => {
            if ours != theirs && said.insert(format!("{what}: {n}")) {
                warnings.push(format!(
                    "{what} `{n}`: the project has one of that name, which object `{object}` is drawn in; the object's own differs and isn't used"
                ));
            }
            None
        }
        None => {
            project.insert(n.to_string(), theirs.clone());
            Some(theirs.clone())
        }
    }
}

/// Everything object `f` carries laid over `m`'s, its own taking the place of the project's of the same name: the Object
/// Editor's picture of it, drawn in what it carries.
pub fn lay_over(m: &mut Model, f: &ObjectDefinition) {
    m.line_patterns.extend(f.line_patterns.iter().map(|(k, v)| (k.clone(), v.clone())));
    m.line_styles.extend(f.line_styles.iter().map(|(k, v)| (k.clone(), v.clone())));
    m.fill_patterns.extend(f.fill_patterns.iter().map(|(k, v)| (k.clone(), v.clone())));
    m.region_types.extend(f.region_types.iter().map(|(k, v)| (k.clone(), v.clone())));
}

/// Object `f` given a copy of each style its symbols use that it doesn't carry and the project `m` has, and the patterns
/// those name: what an object keeps of the project's when it is saved or loaded from the Object Editor, so it carries what it
/// is drawn in. Whether it took any.
pub fn keep_used(f: &mut ObjectDefinition, m: &Model) -> bool {
    let before = (f.line_styles.len(), f.line_patterns.len(), f.fill_patterns.len(), f.region_types.len());
    let used = f.used_styles();
    let mut line_patterns = BTreeSet::new();
    let mut fill_patterns = used.fill_patterns.clone();
    for n in &used.line_styles {
        if let Some(s) = f.line_styles.get(n).or_else(|| m.line_styles.get(n)).cloned() {
            line_patterns.extend(s.pattern.clone());
            f.line_styles.entry(n.clone()).or_insert(s);
        }
    }
    for n in &used.region_types {
        if let Some(t) = f.region_types.get(n).or_else(|| m.region_types.get(n)).cloned() {
            fill_patterns.extend(t.foreground.clone());
            fill_patterns.extend(t.background.clone());
            f.region_types.entry(n.clone()).or_insert(t);
        }
    }
    for n in line_patterns.iter().filter(|p| p.as_str() != SOLID) {
        if let Some(p) = m.line_patterns.get(n).filter(|_| !f.line_patterns.contains_key(n)) {
            f.line_patterns.insert(n.clone(), p.clone());
        }
    }
    for n in &fill_patterns {
        if let Some(p) = m.fill_patterns.get(n).filter(|_| !f.fill_patterns.contains_key(n)) {
            f.fill_patterns.insert(n.clone(), p.clone());
        }
    }
    before != (f.line_styles.len(), f.line_patterns.len(), f.fill_patterns.len(), f.region_types.len())
}
