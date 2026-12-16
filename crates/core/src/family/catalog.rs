//! A library ID belongs to a definition. Names are display and lookup aliases only.
//! Project keys are kept verbatim because instance, type and nested references use them.
use super::Family;
use crate::{language::Language, model::Model};

// Published IDs are permanent even when a catalogue label changes.
const PARTS: &[(&str, &str)] = &[
    ("oas.table", "Table"),
    ("oas.coffee-table", "Coffee Table"),
    ("oas.bench", "Bench"),
    ("oas.stool", "Stool"),
    ("oas.bookcase", "Bookcase"),
    ("oas.bedside-table", "Bedside Table"),
    ("oas.chair", "Chair"),
    ("oas.bed", "Bed"),
    ("oas.sofa", "Sofa"),
    ("oas.desk", "Desk"),
    ("oas.wardrobe", "Wardrobe"),
    ("oas.base-cabinet", "Base Cabinet"),
    ("oas.wc", "WC"),
    ("oas.washbasin", "Washbasin"),
    ("oas.bathtub", "Bathtub"),
    ("oas.single-door", "Single Door"),
    ("oas.glazed-door", "Glazed Door"),
    ("oas.panel-door", "Panel Door"),
    ("oas.double-door", "Double Door"),
    ("oas.sliding-door", "Sliding Door"),
    ("oas.fixed-window", "Fixed Window"),
    ("oas.casement-window", "Casement Window"),
    ("oas.sliding-window", "Sliding Window"),
    ("oas.kitchen-sink", "Kitchen Sink"),
    ("oas.shower", "Shower"),
    ("oas.floor-drain", "Floor Drain"),
    ("oas.elbow-90", "Elbow 90"),
    ("oas.tee", "Tee"),
    ("oas.gate-valve", "Gate Valve"),
    ("oas.distribution-board", "Distribution Board"),
    ("oas.ceiling-luminaire", "Ceiling Luminaire"),
    ("oas.recessed-luminaire", "Recessed Luminaire"),
    ("oas.outlet", "Outlet"),
    ("oas.three-phase-outlet", "Three-Phase Outlet"),
    ("oas.switch", "Switch"),
    ("oas.air-terminal", "Air Terminal"),
    ("oas.earthing-electrode", "Earthing Electrode"),
    ("oas.inspection-box", "Inspection Box"),
    ("oas.data-outlet", "Data Outlet"),
    ("oas.voice-outlet", "Voice Outlet"),
    ("oas.patch-panel", "Patch Panel"),
    ("oas.rack", "Rack"),
];

impl Family {
    pub(super) fn identify(&mut self, lang: Language, key: &str) {
        let divided = lang.word("Divided Window");
        let (id, english, suffix) = if let Some(suffix) = key.strip_prefix(divided).and_then(|s| s.strip_prefix(' ')) {
            (format!("oas.divided-window-{}", suffix.replace(" × ", "x")), "Divided Window", format!(" {suffix}"))
        } else if let Some(&(id, en)) = PARTS.iter().find(|(_, en)| lang.word(en) == key) {
            (id.to_owned(), en, String::new())
        } else {
            return;
        };
        self.library_id = id;
        self.localized_names = Language::ALL.into_iter().map(|l| (l.code().to_owned(), format!("{}{suffix}", l.word(english)))).collect();
    }

    pub fn display_name<'a>(&'a self, key: &'a str, locale: &str) -> &'a str {
        self.localized_names
            .get(locale)
            .or_else(|| locale.split_once(['-', '_']).and_then(|(base, _)| self.localized_names.get(base)))
            .or_else(|| self.localized_names.get("en"))
            .map(String::as_str)
            .unwrap_or(key)
    }

    pub fn matches_name(&self, key: &str, query: &str) -> bool {
        query.is_empty()
            || key.to_lowercase().contains(query)
            || self.library_id.to_lowercase().contains(query)
            || self.localized_names.values().any(|s| s.to_lowercase().contains(query))
    }
}

impl Model {
    /// Resolve once on input. Never store a translated alias in an instance.
    pub fn library_key<'a>(&'a self, query: &str) -> Result<Option<&'a str>, String> {
        if let Some((key, _)) = self.families.get_key_value(query) {
            return Ok(Some(key));
        }
        if query.trim().is_empty() {
            return Ok(None);
        }
        let query = query.trim();
        if let Some((key, _)) = self.families.iter().find(|(_, f)| f.library_id == query) {
            return Ok(Some(key));
        }
        let needle = query.to_lowercase();
        let mut keys = self
            .families
            .iter()
            .filter(|(k, f)| k.to_lowercase() == needle || f.localized_names.values().any(|s| s.to_lowercase() == needle));
        let found = keys.next().map(|(key, _)| key.as_str());
        if keys.next().is_some() {
            return Err(format!("Ambiguous library name `{query}`; use the project key or library ID"));
        }
        Ok(found)
    }

    /// Older projects used only their project-language key. Match the original
    /// part signature as well, so an unrelated custom object keeps its name.
    pub(crate) fn migrate_library_names(&mut self) {
        if !self.families.iter().any(|(key, f)| {
            f.library_id.is_empty()
                && f.localized_names.is_empty()
                && (PARTS.iter().any(|(_, en)| self.language.word(en) == key || en == key)
                    || key.starts_with(self.language.word("Divided Window"))
                    || key.starts_with("Divided Window "))
        }) {
            return;
        }
        let catalogue = super::library(self.language);
        let mut used: std::collections::BTreeSet<_> = self.families.values().map(|f| f.library_id.clone()).collect();
        for (key, f) in self.families.iter_mut() {
            if !f.library_id.is_empty() || !f.localized_names.is_empty() {
                continue;
            }
            let Some(template) = catalogue.get(key).or_else(|| catalogue.values().find(|p| p.localized_names.get("en") == Some(key)))
            else {
                continue;
            };
            if f.category == template.category
                && !f.forms.is_empty()
                && f.types.keys().any(|ty| template.types.contains_key(ty))
                && template.parameters.iter().take(2).all(|p| f.parameters.iter().any(|q| q.name == p.name && q.kind == p.kind))
                && used.insert(template.library_id.clone())
            {
                f.library_id.clone_from(&template.library_id);
                f.localized_names.clone_from(&template.localized_names);
            }
        }
    }
}
