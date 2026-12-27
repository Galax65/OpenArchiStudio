//! Find & Select presets belong to the user, beside settings.json. An exchange
//! file carries exactly one set, without project data or localized field labels.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use egui::Context;
use openarchistudio_core::export::write_file;
use openarchistudio_i18n::msg;
use quick_xml::events::{BytesStart, Event};
use serde::{Deserialize, Serialize};

use crate::lang::{t, tf};
use crate::{BimApp, Status};
use openarchistudio_core::selection::{Criteria, Criterion, MatchMode, Operator};

const MAX_BYTES: usize = 8 << 20;
const MAX_SETS: usize = 512;
const VERSION: u8 = 1;

type Mine = BTreeMap<String, Criteria>;

/// The English keys are stable across changes to the interface language.
pub(super) fn builtins() -> Vec<(String, Criteria)> {
    [
        (msg!("All elements"), &["*"][..]),
        (msg!("2D elements"), &["2d"][..]),
        (msg!("3D elements"), &["3d"][..]),
        (msg!("Walls"), &["wall"][..]),
        (msg!("Doors and windows"), &["door", "window"][..]),
    ]
    .into_iter()
    .map(|(name, categories)| {
        let rules =
            categories.iter().map(|&value| Criterion { field: "Category".into(), op: Operator::Equal, value: value.into() }).collect();
        (name.to_owned(), Criteria { mode: MatchMode::Auto, rules })
    })
    .collect()
}

fn validate(name: &str, criteria: &Criteria) -> Result<(), String> {
    if name.is_empty() || name.trim() != name || name.chars().count() > 128 || name.chars().any(char::is_control) {
        return Err(t("Enter a criteria set name of 1 to 128 characters.").into());
    }
    criteria.validate()?;
    if criteria.rules.first().is_none_or(|r| r.field != "Category") {
        return Err(t("The first criterion must be the element type.").into());
    }
    let xml_char = |c: char| matches!(c, '\t' | '\r' | '\n' | ' '..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}');
    if !name.chars().all(xml_char) || criteria.rules.iter().any(|r| !r.field.chars().all(xml_char) || !r.value.chars().all(xml_char)) {
        return Err(t("The criteria set contains a character that XML cannot represent.").into());
    }
    Ok(())
}

fn names(mine: &Mine, localized: bool) -> BTreeSet<String> {
    let mut keys: BTreeSet<_> = mine.keys().map(|name| name.to_lowercase()).collect();
    for label in builtins().into_iter().map(|(label, _)| label).chain(["Custom set".to_owned()]) {
        keys.insert(label.to_lowercase());
        if localized {
            keys.insert(t(&label).to_lowercase());
        }
    }
    keys
}

fn reserve(keys: &mut BTreeSet<String>, name: &str) -> Result<(), String> {
    if !keys.insert(name.to_lowercase()) {
        return Err(tf("A preset named “{}” already exists", &[name]));
    }
    Ok(())
}

fn read(path: &Path) -> io::Result<String> {
    let mut text = String::new();
    std::fs::File::open(path)?.take(MAX_BYTES as u64 + 1).read_to_string(&mut text)?;
    if text.len() > MAX_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, t("The criteria file exceeds 8 MiB.").to_owned()));
    }
    Ok(text)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile<T> {
    version: u8,
    sets: T,
}

fn profile(path: &Path) -> Result<Mine, String> {
    let text = match read(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Mine::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    // A sequence ensures duplicate names are diagnosed before inserting in the map.
    let saved: Profile<Vec<(String, Criteria)>> = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if saved.version != VERSION || saved.sets.len() > MAX_SETS {
        return Err(t("Unsupported criteria set file.").into());
    }
    let mut mine = Mine::new();
    // Changing language must never invalidate a name saved in another locale.
    let mut keys = names(&mine, false);
    for (name, criteria) in saved.sets {
        validate(&name, &criteria)?;
        reserve(&mut keys, &name)?;
        mine.insert(name, criteria);
    }
    Ok(mine)
}

#[derive(Default, Debug, Clone)]
enum Storage {
    #[default]
    Session,
    File(PathBuf),
    Unavailable,
}

#[derive(Default, Debug, Clone)]
pub(super) struct Sets {
    storage: Storage,
    mine: Mine,
}

impl Sets {
    pub(super) fn load(settings: Option<&Path>) -> Result<Self, String> {
        let Some(settings) = settings else { return Ok(Self::default()) };
        let path = settings.with_file_name("find-select.json");
        Ok(Self { mine: profile(&path)?, storage: Storage::File(path) })
    }

    /// Opening a broken profile still lets the palette use the built-ins.
    /// Don't report a successful save limited to the life of that palette.
    pub(super) fn unavailable() -> Self {
        Self { storage: Storage::Unavailable, mine: Mine::new() }
    }

    pub(super) fn mine(&self) -> &Mine {
        &self.mine
    }

    /// The current list stays usable when a write fails. A palette left open
    /// in another window must not silently overwrite a newer copy.
    fn keep(&mut self, next: Mine) -> Result<(), String> {
        if next.len() > MAX_SETS {
            return Err(t("You can keep up to 512 criteria sets.").into());
        }
        match &self.storage {
            Storage::Session => {}
            Storage::Unavailable => return Err(t("Cannot save criteria sets until the settings file can be read.").into()),
            Storage::File(path) => {
                if profile(path)? != self.mine {
                    return Err(t("The criteria sets have changed. Reopen Find and Select.").into());
                }
                let bytes =
                    serde_json::to_vec(&Profile { version: VERSION, sets: next.iter().collect::<Vec<_>>() }).map_err(|e| e.to_string())?;
                if bytes.len() > MAX_BYTES {
                    return Err(t("The criteria file exceeds 8 MiB.").into());
                }
                write_file(path, &bytes)?;
            }
        }
        self.mine = next;
        Ok(())
    }

    pub(super) fn save(&mut self, name: &str, criteria: &Criteria) -> Result<(), String> {
        validate(name, criteria)?;
        reserve(&mut names(&self.mine, true), name)?;
        let mut next = self.mine.clone();
        next.insert(name.into(), criteria.clone());
        self.keep(next)
    }

    /// Keep both sets, even if an exported built-in or a file from another
    /// window has the same name. The palette selects the actual saved name.
    pub(super) fn import(&mut self, name: &str, criteria: &Criteria) -> Result<String, String> {
        validate(name, criteria)?;
        let taken = names(&self.mine, true);
        let mut candidate = name.to_owned();
        let mut number = 1;
        while taken.contains(&candidate.to_lowercase()) {
            number += 1;
            let suffix = format!(" ({number})");
            let stem: String = name.chars().take(128 - suffix.len()).collect();
            candidate = format!("{}{suffix}", stem.trim_end());
        }
        self.save(&candidate, criteria)?;
        Ok(candidate)
    }

    pub(super) fn rename(&mut self, old: &str, new: &str) -> Result<(), String> {
        let mut next = self.mine.clone();
        let criteria = next.remove(old).ok_or_else(|| t("Choose one of your criteria sets.").to_owned())?;
        validate(new, &criteria)?;
        reserve(&mut names(&next, true), new)?;
        next.insert(new.into(), criteria);
        self.keep(next)
    }

    pub(super) fn remove(&mut self, name: &str) -> Result<(), String> {
        let mut next = self.mine.clone();
        next.remove(name).ok_or_else(|| t("Choose one of your criteria sets.").to_owned())?;
        self.keep(next)
    }
}

// Attributes preserve leading and trailing spaces in text comparisons.
// Serde uses the same operation and match-mode spellings as the engine.
#[derive(Serialize, Deserialize)]
#[serde(rename = "OpenArchiStudioCriteriaSet", deny_unknown_fields)]
struct Transfer {
    #[serde(rename = "@version")]
    version: u8,
    #[serde(rename = "@name")]
    name: String,
    #[serde(rename = "@mode")]
    mode: MatchMode,
    #[serde(rename = "rule")]
    rules: Vec<Rule>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    #[serde(rename = "@field")]
    field: String,
    #[serde(rename = "@op")]
    op: Operator,
    #[serde(rename = "@value")]
    value: String,
}

fn xml(name: &str, criteria: &Criteria) -> Result<String, String> {
    validate(name, criteria)?;
    let rules = criteria.rules.iter().cloned().map(|Criterion { field, op, value }| Rule { field, op, value }).collect();
    let transfer = Transfer { version: VERSION, name: name.into(), mode: criteria.mode, rules };
    let body = quick_xml::se::to_string(&transfer).map_err(|e| e.to_string())?;
    // Literal line breaks and tabs in attributes would normalize to spaces.
    let body = body.replace('\r', "&#13;").replace('\n', "&#10;").replace('\t', "&#9;");
    Ok(format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{body}\n"))
}

fn attributes(tag: &BytesStart<'_>, keys: [&[u8]; 3]) -> bool {
    let mut attrs = tag.attributes();
    // Reject duplicate and namespaced keys, raw '<', and long attribute
    // lists before Serde visits the document.
    (0..3).all(|_| attrs.next().is_some_and(|a| a.is_ok_and(|a| keys.contains(&a.key.as_ref()) && !a.value.contains(&b'<'))))
        && attrs.next().is_none()
}

fn parse_xml(text: &str) -> Result<(String, Criteria), String> {
    // Serde by itself accepts an arbitrary root name and a valid first
    // document followed by another. Limit depth before handing it the data.
    let invalid = || t("Invalid OpenArchiStudio criteria set XML.").to_owned();
    if text.len() > MAX_BYTES {
        return Err(t("The criteria file exceeds 8 MiB.").into());
    }
    let mut reader = quick_xml::Reader::from_str(text);
    reader.config_mut().expand_empty_elements = true;
    reader.config_mut().check_comments = true;
    let (mut depth, mut seen, mut declaration, mut count) = (0, false, false, 0);
    loop {
        match reader.read_event().map_err(|_| invalid())? {
            Event::Decl(d) if !seen && !declaration => {
                if d.version().map_err(|_| invalid())?.as_ref() != b"1.0"
                    || d.encoding().transpose().map_err(|_| invalid())?.is_some_and(|s| !s.eq_ignore_ascii_case(b"UTF-8"))
                {
                    return Err(invalid());
                }
                declaration = true;
            }
            Event::Start(s)
                if depth == 0
                    && !seen
                    && s.name().as_ref() == b"OpenArchiStudioCriteriaSet"
                    && attributes(&s, [b"version", b"name", b"mode"]) =>
            {
                seen = true;
                depth = 1;
            }
            Event::Start(s) if depth == 1 && s.name().as_ref() == b"rule" && count < 256 && attributes(&s, [b"field", b"op", b"value"]) => {
                depth = 2;
                count += 1;
            }
            Event::End(_) if depth > 0 => depth -= 1,
            Event::Text(s) if s.iter().all(u8::is_ascii_whitespace) => {}
            Event::Comment(_) => {}
            Event::Eof if seen && depth == 0 && count > 0 => break,
            _ => return Err(invalid()),
        }
    }
    let data: Transfer = quick_xml::de::from_str(text).map_err(|_| invalid())?;
    if data.version != VERSION || data.rules.len() != count {
        return Err(invalid());
    }
    let rules = data.rules.into_iter().map(|Rule { field, op, value }| Criterion { field, op, value }).collect();
    let criteria = Criteria { mode: data.mode, rules };
    validate(&data.name, &criteria)?;
    Ok((data.name, criteria))
}

fn dialog() -> rfd::AsyncFileDialog {
    rfd::AsyncFileDialog::new().add_filter(t("Criteria set (XML)"), &["xml"])
}

pub(super) fn export(app: &mut BimApp, ctx: &Context, name: &str, criteria: &Criteria) {
    let (name, criteria) = (name.to_owned(), criteria.clone());
    app.ask_file(ctx, dialog().set_file_name("openarchistudio-criteria.xml"), true, move |app, path| {
        let result = xml(&name, &criteria).and_then(|text| write_file(&path, text.as_bytes()));
        app.status = match result {
            Ok(()) => Status { text: tf("Exported {} to {}.", &[&name, &path.display().to_string()]), error: false },
            Err(text) => Status { text, error: true },
        };
    });
}

pub(super) fn import(app: &mut BimApp, ctx: &Context, then: impl FnOnce(&mut BimApp, String, Criteria) + 'static) {
    app.ask_file(ctx, dialog(), false, move |app, path| {
        match read(&path).map_err(|e| format!("{}: {e}", path.display())).and_then(|text| parse_xml(&text)) {
            Ok((name, criteria)) => then(app, name, criteria),
            Err(text) => app.status = Status { text, error: true },
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Criteria {
        let mut criteria = builtins().pop().unwrap().1;
        criteria.mode = MatchMode::Any;
        criteria.rules.push(Criterion { field: "Text".into(), op: Operator::Contains, value: "  雪🪟 <&> \"С'\t\n\r  ".into() });
        criteria.rules.push(Criterion { field: "Mark".into(), op: Operator::IsEmpty, value: String::new() });
        criteria
    }

    #[test]
    fn find_select_sets_user_profile_survives_reopen_without_editing_builtins() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        let load = || Sets::load(Some(&settings)).unwrap();
        let mut sets = load();
        for (name, criteria) in builtins() {
            validate(&name, &criteria).unwrap();
            assert!(sets.save(&name, &criteria).is_err());
            assert!(sets.remove(&name).is_err());
            assert!(sets.rename(&name, "x").is_err());
        }
        let criteria = example();
        sets.save("Проёмы", &criteria).unwrap();
        assert_eq!(load().mine()["Проёмы"], criteria);
        assert!(sets.save("проёмы", &builtins()[0].1).is_err());
        assert!(sets.rename("Проёмы", "Walls").is_err());
        sets.rename("Проёмы", "Фасад").unwrap();
        let mut reopened = load();
        assert!(!reopened.mine().contains_key("Проёмы"));
        assert_eq!(reopened.mine()["Фасад"], criteria);
        reopened.remove("Фасад").unwrap();
        assert!(load().mine().is_empty());
        assert!(!settings.exists());
    }

    #[test]
    fn find_select_sets_import_keeps_both_and_fits_the_suffix() {
        let mut sets = Sets::default();
        let other = builtins()[0].1.clone();
        let (name, criteria) = parse_xml(&xml("Walls", &example()).unwrap()).unwrap();
        assert_eq!(sets.import(&name, &criteria).unwrap(), "Walls (2)");
        assert_eq!(sets.import(&name, &other).unwrap(), "Walls (3)");
        assert_eq!(sets.mine()["Walls (2)"], criteria);
        assert_eq!(sets.mine()["Walls (3)"], other);
        let limit = "э".repeat(128);
        sets.save(&limit, &other).unwrap();
        let imported = sets.import(&limit, &criteria).unwrap();
        assert_eq!(imported.chars().count(), 128);
        assert!(imported.ends_with(" (2)"));
        assert_eq!(sets.mine()[&limit], other);
    }

    #[test]
    fn find_select_sets_unavailable_does_not_claim_to_save() {
        let mut blocked = Sets::unavailable();
        assert!(blocked.save("A", &example()).is_err());
        assert!(blocked.mine().is_empty());
        let mut session = Sets::load(None).unwrap();
        session.save("A", &example()).unwrap();
        assert_eq!(session.mine()["A"], example());
    }

    #[test]
    fn find_select_sets_reject_stale_or_damaged_profiles_without_losing_either_copy() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        let path = settings.with_file_name("find-select.json");
        let mut sets = Sets::load(Some(&settings)).unwrap();
        let mut stale = sets.clone();
        sets.save("B", &example()).unwrap();
        assert!(stale.save("A", &example()).is_err());
        assert!(stale.mine().is_empty());
        assert_eq!(Sets::load(Some(&settings)).unwrap().mine(), sets.mine());
        for malformed in [r#"{"version":2,"sets":[]}"#, "{"] {
            std::fs::write(&path, malformed).unwrap();
            assert!(Sets::load(Some(&settings)).is_err());
            assert!(sets.remove("B").is_err());
            assert_eq!(sets.mine()["B"], example());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), malformed);
        }
    }

    #[test]
    fn find_select_sets_xml_preserves_modes_operators_spaces_and_empty_values() {
        let name = "Стены «А» & <Б>";
        let mut criteria = example();
        for mode in [MatchMode::Auto, MatchMode::Any, MatchMode::All] {
            criteria.mode = mode;
            let text = xml(name, &criteria).unwrap();
            let (loaded, rules) = parse_xml(&text).unwrap();
            assert_eq!(loaded, name);
            assert_eq!(rules, criteria);
            assert!(text.contains("op=\"is_empty\""));
            assert!(text.contains("field=\"Category\""));
        }
    }

    #[test]
    fn find_select_sets_xml_rejects_foreign_or_invalid_data() {
        let doc = xml("A", &example()).unwrap();
        for bad in [
            doc.replace("OpenArchiStudioCriteriaSet", "Other"),
            doc.replace("version=\"1\"", "version=\"7\""),
            doc.replace("mode=\"any\"", "mode=\"typo\""),
            doc.replace("op=\"equal\"", "op=\"unknown\""),
            doc.replace("field=\"Category\"", "field=\"Layer\""),
            doc.replace("name=\"A\"", "other=\"abc\" name=\"A\""),
            doc.replace("<rule ", "<rule><rule "),
            doc.replace("<OpenArchiStudio", "<!DOCTYPE a><OpenArchiStudio"),
            format!("{doc}{doc}"),
            format!("{doc}<extra/>"),
        ] {
            assert!(parse_xml(&bad).is_err(), "{bad}");
        }
        let mut sets = Sets::default();
        for name in ["", " ", " untrimmed", "two\nlines", &"а".repeat(129)] {
            assert!(sets.save(name, &example()).is_err());
        }
        let mut invalid = example();
        invalid.rules[1].value = "\u{1}".into();
        assert!(sets.save("Bad", &invalid).is_err());
        assert!(xml("Bad", &invalid).is_err());
        assert!(sets.mine().is_empty());
    }
}
