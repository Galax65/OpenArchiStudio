//! A library ID belongs to a definition. Names are display and lookup aliases only.
//! Project keys are kept verbatim because instance, type and nested references use them.
use super::ObjectDefinition;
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
    /// Number of linked placements and exceptions for each field of a variant.
    pub fn variant_impact(&self, key: &str, variant: &str) -> (usize, std::collections::BTreeMap<String, usize>) {
        let mut count = 0;
        let mut exceptions = std::collections::BTreeMap::new();
        if let Some(definition) = self.objects.get(key) {
            let names: std::collections::BTreeSet<_> = definition.variant_inputs().map(|p| p.name.as_str()).collect();
            for e in self.elements.values().filter(|e| e.object_ref() == Some((key, variant))) {
                count += 1;
                if let Some(params) = e.params() {
                    for name in params.keys().filter(|k| names.contains(k.as_str())) {
                        *exceptions.entry(name.clone()).or_default() += 1;
                    }
                }
            }
        }
        (count, exceptions)
    }

    /// Resolve once on input. Never store a translated alias in an instance.
    pub fn library_key<'a>(&'a self, query: &str) -> Result<Option<&'a str>, String> {
        if let Some((key, _)) = self.objects.get_key_value(query) {
            return Ok(Some(key));
        }
        if query.trim().is_empty() {
            return Ok(None);
        }
        let query = query.trim();
        if let Some((key, _)) = self.objects.iter().find(|(_, f)| f.library_id == query) {
            return Ok(Some(key));
        }
        let needle = query.to_lowercase();
        let mut keys = self
            .objects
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
        if !self.objects.iter().any(|(key, f)| {
            f.library_id.is_empty()
                && f.localized_names.is_empty()
                && (PARTS.iter().any(|(_, en)| self.language.word(en) == key || en == key)
                    || key.starts_with(self.language.word("Divided Window"))
                    || key.starts_with("Divided Window "))
        }) {
            return;
        }
        let catalogue = super::library(self.language);
        let mut used: std::collections::BTreeSet<_> = self.objects.values().map(|f| f.library_id.clone()).collect();
        for (key, f) in self.objects.iter_mut() {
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

impl Model {
    /// Build a project-local definition without removing the originals. Its anchor
    /// is the insertion point of the first component. Keep the construction of
    /// each part and feed it the actual variant and individual parameter values.
    pub fn object_from_selection(&self, ids: &[crate::ids::Id]) -> Result<ObjectDefinition, String> {
        use super::{Expr, ObjectPart, PartPlacement, nested};
        use crate::model::Element;
        use std::collections::{BTreeMap, BTreeSet};
        if ids.is_empty() || ids.len() > nested::MAX_NESTED_INSTANCES {
            return Err(format!("select 1 to {} components", nested::MAX_NESTED_INSTANCES));
        }
        let mut object = ObjectDefinition {
            library_id: format!("project.{}", crate::ids::Guid::new()),
            types: BTreeMap::from([("Standard".into(), BTreeMap::new())]),
            ..ObjectDefinition::default()
        };
        let mut seen = BTreeSet::new();
        let mut first = None;
        for &id in ids {
            let Some(Element::Component(c)) = self.elements.get(id) else {
                return Err(format!("select free-standing components only, check {id}"));
            };
            if !seen.insert(id) {
                return Err(format!("repeated component {id}"));
            }
            let part = self.objects.get(&c.family).ok_or("missing object")?;
            if self.placed_by_points(c)
                || c.host.is_some()
                || c.tilt.is_some()
                || c.mirrored
                || c.panel.is_some()
                || !part.connectors.is_empty()
            {
                return Err(format!("component {id} has a special placement or connections that cannot be nested"));
            }
            if object.nested_family(&c.family).is_none() {
                if object.nested.len() >= nested::MAX_NESTED {
                    return Err("too many different objects in the selection".into());
                }
                object.nested.push(ObjectPart { name: c.family.clone(), family: part.clone(), ..Default::default() });
            }
            let params = part
                .parameters
                .iter()
                .filter_map(|p| Some((&p.name, c.params.get(&p.name)?)))
                .map(|(name, v)| {
                    let expr = if let Some(n) = v.as_f64() {
                        Expr::Number(n)
                    } else if let Some(flag) = v.as_bool() {
                        Expr::Number(f64::from(flag))
                    } else if let Some(text) = v.as_str() {
                        Expr::Formula(text.into())
                    } else {
                        return Err(format!("cannot embed {name} on component {id}"));
                    };
                    Ok((name.clone(), expr))
                })
                .collect::<Result<_, String>>()?;
            let height = self.elevation(c.level) + c.offset;
            let (origin, z) = *first.get_or_insert((c.at, height));
            let delta = c.at - origin;
            object.nested_instances.push(PartPlacement {
                family: c.family.clone(),
                type_name: c.type_name.clone(),
                params,
                at: [Expr::Number(delta.0), Expr::Number(delta.1)],
                offset: Expr::Number(height - z),
                angle: Expr::Number(c.angle),
                ..Default::default()
            });
        }
        object.check(&|n| self.materials.contains_key(n))?;
        Ok(object)
    }
}
