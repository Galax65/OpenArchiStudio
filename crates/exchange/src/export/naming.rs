//! What `export::naming` has beside its part in `openarchistudio-model`.

pub use openarchistudio_drawing::export::naming::*;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// The tokens `template` names, in the order written, each once.
pub fn tokens_of(template: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' if chars.peek() == Some(&c) => {
                chars.next();
            }
            '{' => {
                let name: String = chars.by_ref().take_while(|c| *c != '}').collect();
                let name = name.trim().to_string();
                if !out.contains(&name) {
                    out.push(name);
                }
            }
            _ => {}
        }
    }
    out
}

/// `path`, or the first of `path (2)`, `path (3)`… that neither `taken` holds nor is on disk under `root`; it is added to
/// `taken`. The names are compared as Windows and macOS do, whatever their case.
pub fn unique(root: &std::path::Path, path: PathBuf, taken: &mut BTreeSet<String>) -> PathBuf {
    let key = |p: &std::path::Path| p.to_string_lossy().to_lowercase();
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut candidate = path.clone();
    let mut n = 2u32;
    while taken.contains(&key(&candidate)) || root.join(&candidate).exists() {
        candidate = path.with_file_name(format!("{stem} ({n}){ext}"));
        n = n.saturating_add(1);
        if n == u32::MAX {
            break;
        }
    }
    taken.insert(key(&candidate));
    candidate
}

/// A UTC date `YYYY-MM-DD` and time `HH-MM` (a colon can't be in a Windows file name) from seconds since 1970.
pub fn date_and_time(secs: u64) -> (String, String) {
    let stamp = crate::ifc::utc(secs);
    let date = stamp.get(..10).unwrap_or_default().to_string();
    let time = stamp.get(11..16).unwrap_or_default().replace(':', "-");
    (date, time)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_taken_gets_a_number() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("A.pdf"), b"").unwrap();
        let mut taken = BTreeSet::new();
        assert_eq!(unique(dir.path(), "A.pdf".into(), &mut taken), PathBuf::from("A (2).pdf"));
        // Names this export already took are compared whatever their case, as Windows and macOS would.
        assert_eq!(unique(dir.path(), "a (2).PDF".into(), &mut taken), PathBuf::from("a (2) (2).PDF"));
        assert_eq!(unique(dir.path(), "B.pdf".into(), &mut taken), PathBuf::from("B.pdf"));
    }

    #[test]
    fn dates_are_utc_and_file_safe() {
        // 2026-11-09 10:05 UTC.
        assert_eq!(date_and_time(1_794_218_700), ("2026-11-09".to_string(), "10-05".to_string()));
    }
}
