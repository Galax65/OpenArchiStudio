//! What `object::catalog` has for the crates below `openarchistudio-model`, which holds the rest of it.

use super::ObjectDefinition;
use crate::language::Language;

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

impl ObjectDefinition {
    /// Variants provide defaults. Untagged legacy definitions keep their old
    /// type-only contract until the first explicit object edit.
    pub fn allows_overrides(&self) -> bool {
        !self.library_id.is_empty() && !self.is_annotation() && !self.is_paper() && self.adaptive.is_none()
    }

    pub fn variant_inputs(&self) -> impl Iterator<Item = &super::Parameter> {
        self.parameters.iter().filter(|p| !p.instance && !p.reporting && p.formula.is_none() && p.kind != super::Kind::ObjectVariant)
    }

    /// The values local to this placement, excluding project and computed fields.
    pub fn local_values(
        &self,
        params: &std::collections::BTreeMap<String, serde_json::Value>,
    ) -> std::collections::BTreeMap<String, serde_json::Value> {
        self.variant_inputs().filter_map(|p| Some((p.name.clone(), params.get(&p.name)?.clone()))).collect()
    }

    pub fn identify(&mut self, lang: Language, key: &str) {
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
