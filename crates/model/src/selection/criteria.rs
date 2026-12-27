//! Find elements within an explicit set of candidates. A query never changes the model or the selection.

use super::CATEGORY;
use crate::model::{Element, Id, Model};
use crate::rooms::Rooms;
use crate::schedule::{self, Kind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchMode {
    /// Alternatives within a field, intersection between fields.
    #[default]
    Auto,
    All,
    Any,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operator {
    #[default]
    Equal,
    NotEqual,
    Contains,
    NotContains,
    StartsWith,
    EndsWith,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    IsEmpty,
    IsNotEmpty,
}

impl Operator {
    pub fn numeric(&self) -> bool {
        matches!(self, Self::Less | Self::LessOrEqual | Self::Greater | Self::GreaterOrEqual)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Criterion {
    pub field: String,
    #[serde(default)]
    pub op: Operator,
    #[serde(default)]
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Criteria {
    #[serde(default)]
    pub mode: MatchMode,
    pub rules: Vec<Criterion>,
}

impl Criteria {
    /// Keep a field's alternatives adjacent in the palette, including sets from XML.
    /// The order of fields is the order in which the user added them.
    pub fn group_fields(&mut self) {
        let mut positions = BTreeMap::new();
        for r in &mut self.rules {
            let field = canonical(&r.field);
            if field != r.field {
                r.field = field.to_owned();
            }
            let next = positions.len();
            positions.entry(r.field.clone()).or_insert(next);
        }
        self.rules.sort_by_key(|r| positions[&r.field]);
    }

    /// Structural checks are independent of the current project's parameter names.
    pub fn validate(&self) -> Result<(), String> {
        if self.rules.is_empty() || self.rules.len() > 256 {
            return Err("give between 1 and 256 selection criteria".into());
        }
        for rule in &self.rules {
            if rule.field.trim().is_empty() || rule.field.chars().count() > 512 || rule.field.chars().any(char::is_control) {
                return Err("a criterion needs a field name of up to 512 characters".into());
            }
            if rule.value.chars().count() > 4096 || rule.value.contains('\0') {
                return Err("a criterion value may have up to 4096 characters and no NUL".into());
            }
            if rule.field == CATEGORY && (!matches!(rule.op, Operator::Equal | Operator::NotEqual) || rule.value.trim().is_empty()) {
                return Err("Category needs equal or not_equal and a category key".into());
            }
            if !matches!(rule.op, Operator::IsEmpty | Operator::IsNotEmpty | Operator::Equal | Operator::NotEqual) && rule.value.is_empty()
            {
                return Err(format!("give a value for `{}`", rule.field));
            }
        }
        Ok(())
    }
}

const COMMON: &[(&str, Kind)] = &[
    (CATEGORY, Kind::Text),
    ("Layer", Kind::Text),
    ("Layer Combination", Kind::Text),
    ("Level", Kind::Text),
    ("ID", Kind::Number),
    ("GUID", Kind::Text),
    ("Object", Kind::Text),
    ("Type", Kind::Text),
    ("Mark", Kind::Text),
    ("Text", Kind::Text),
    ("Surface", Kind::Text),
];

fn common_kind(name: &str) -> Option<Kind> {
    COMMON.iter().find(|(n, _)| *n == name).map(|(_, kind)| *kind)
}

fn canonical(name: &str) -> &str {
    if name == "Id" { "ID" } else { name }
}

fn catalogue<'a>(m: &Model, categories: impl IntoIterator<Item = &'a str>) -> Vec<(String, Kind)> {
    let mut fields = BTreeMap::new();
    for cat in categories {
        for (field, kind) in schedule::fields(m, cat) {
            if common_kind(canonical(&field)).is_none() {
                fields.entry(field).or_insert(kind);
            }
        }
    }
    COMMON.iter().map(|(name, kind)| (name.to_string(), *kind)).chain(fields).collect()
}

/// All element fields without scanning instances. Synthetic schedules
/// (for example one row per finish) do not describe individual elements.
pub fn all_criteria_fields(m: &Model) -> Vec<(String, Kind)> {
    let mut categories: BTreeSet<_> = schedule::all_categories()
        .into_iter()
        .filter(|cat| !matches!(*cat, "opening" | "inventory" | "finish" | "buildingmaterial" | "massfloor" | "framingmember"))
        .collect();
    categories.extend(m.parameters.values().flat_map(|p| p.categories.iter().map(String::as_str)));
    catalogue(m, categories)
}

/// The union of the fields of the supplied categories, with common keys first.
pub fn criteria_fields(m: &Model, ids: &[Id]) -> Vec<(String, Kind)> {
    let cats = ids.iter().filter_map(|&id| m.elements.get(id)).map(Element::category).collect::<BTreeSet<_>>();
    catalogue(m, cats)
}

/// Keep lookups and computed quantities local to one request. A category,
/// layer, level, ID or object search needs no quantity calculation at all.
struct Search<'a> {
    model: &'a Model,
    rooms: Rooms<'a>,
    fields: BTreeMap<&'static str, BTreeMap<String, Kind>>,
}

impl<'a> Search<'a> {
    fn new(model: &'a Model) -> Self {
        Self { model, rooms: Rooms::new(model), fields: BTreeMap::new() }
    }

    fn kind(&mut self, e: &Element, name: &str) -> Option<Kind> {
        if let Some(kind) = common_kind(name) {
            return Some(kind);
        }
        let cat = e.category();
        let model = self.model;
        self.fields.entry(cat).or_insert_with(|| schedule::fields(model, cat).into_iter().collect()).get(name).copied()
    }

    fn value(&self, id: Id, e: &'a Element, name: &str, row: &OnceCell<schedule::SelectionRow<'a>>) -> Value {
        let m = self.model;
        match name {
            CATEGORY => return Value::from(e.category()),
            "ID" => return Value::from(id),
            "GUID" => return Value::from(m.guid(id).to_string()),
            "Layer" => {
                return m.project_layers.catalogue.layers.get(&m.project_layer(id)).map_or(Value::Null, |v| Value::from(v.name.as_str()));
            }
            "Layer Combination" => {
                let layer = m.project_layer(id);
                let visible = m.project_layers.catalogue.combinations.values().filter(|c| !c.custom && !c.hidden.contains(&layer));
                return Value::Array(visible.map(|c| Value::from(c.name.as_str())).collect());
            }
            "Level" => {
                let level = match e {
                    Element::Level(l) => Some(l),
                    _ => m.plan_home(id, None).and_then(|g| m.level(g)),
                };
                return level.map_or(Value::Null, |l| Value::from(l.name.as_str()));
            }
            "Object" => return e.object_ref().map_or(Value::Null, |(object, _)| Value::from(object)),
            "Type" => {
                if let Some((_, variant)) = e.object_ref() {
                    return Value::from(variant);
                }
                if let Some((_, ty)) = super::instance_type(e) {
                    return Value::from(ty);
                }
            }
            "Text" => match e {
                Element::Text(t) => return Value::from(t.text.as_str()),
                Element::Tag(t) => return Value::from(m.tag_text_with(t, &self.rooms)),
                _ => {}
            },
            "Surface" => return surfaces(m, e),
            _ => {}
        }
        if let Some(value) = schedule::stored_field(m, e, name) {
            return value;
        }
        row.get_or_init(|| schedule::SelectionRow::new(m, id, e, &self.rooms)).field(name)
    }
}

/// Assigned face finishes, preserving separate values for opposite faces.
/// An explicit paint takes precedence over that face's construction layer.
fn surfaces(m: &Model, e: &Element) -> Value {
    let painted = e.params().and_then(|p| p.get(crate::paint::KEY));
    let mut names = BTreeSet::new();
    for &face in crate::paint::faces(e.category()) {
        let color = painted.and_then(|v| v.get(face).or_else(|| v.get("all"))).and_then(Value::as_str);
        if let Some(name) = color {
            names.insert(name.to_string());
        } else if face == "all" && matches!(e, Element::Component(_) | Element::Door(_) | Element::Window(_)) {
            let parts = match e {
                Element::Component(c) => m.component_local_pieces(c),
                _ => m.opening_local(e).unwrap_or_default().0,
            };
            names.extend(parts.into_iter().filter(|part| !part.tris.is_empty()).map(|part| part.material));
        } else {
            let base = schedule::face_base(m, e, face);
            let finish = m.materials.get(base).and_then(|a| a.building.as_ref()).map(|b| b.finish.as_str());
            names.insert(finish.filter(|s| !s.is_empty()).unwrap_or(base).to_string());
        }
    }
    Value::Array(names.into_iter().filter(|n| !n.trim().is_empty()).map(Value::String).collect())
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Bool(b) => Some(if *b { "Yes" } else { "No" }.into()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Values are suitable for criteria, independent of display rounding.
/// Lengths use mm, areas m² and volumes m³ as in the schedule engine.
pub fn sample(m: &Model, id: Id, field: &str) -> Option<String> {
    samples(m, id, [field]).remove(field)
}

/// Read several criteria from a single example, computing the row at most once.
pub fn samples<'a>(m: &Model, id: Id, fields: impl IntoIterator<Item = &'a str>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(e) = m.elements.get(id) else { return out };
    let mut search = Search::new(m);
    let row = OnceCell::new();
    for field in fields {
        let name = canonical(field);
        if out.contains_key(field) || search.kind(e, name).is_none() {
            continue;
        }
        let v = search.value(id, e, name, &row);
        if let Some(text) = if let Value::Array(items) = &v { items.iter().find_map(scalar) } else { scalar(&v) } {
            out.insert(field.to_string(), text);
        }
    }
    out
}

/// Distinct nonempty values, in the schedule's natural order.
pub fn choices(m: &Model, ids: &[Id], field: &str) -> Vec<String> {
    let field = canonical(field);
    let mut search = Search::new(m);
    let mut out = BTreeSet::new();
    let mut layers = BTreeSet::new();
    for &id in ids {
        let Some(e) = m.elements.get(id) else { continue };
        if field == "Layer Combination" && !layers.insert(m.project_layer(id)) {
            continue;
        }
        if search.kind(e, field).is_none() {
            continue;
        }
        let value = search.value(id, e, field, &OnceCell::new());
        if let Value::Array(items) = &value {
            out.extend(items.iter().filter_map(scalar));
        } else if let Some(v) = scalar(&value) {
            out.insert(v);
        }
    }
    let mut out: Vec<_> = out.into_iter().collect();
    out.sort_by(|a, b| schedule::natural_text(a, b));
    out
}

fn number(m: &Model, kind: Kind, text: &str) -> Option<f64> {
    let text = text.trim().replace(',', ".");
    let digits = match kind {
        Kind::Area => text.strip_suffix("m²").or_else(|| text.strip_suffix("м²")).unwrap_or(&text),
        Kind::Volume => text.strip_suffix("m³").or_else(|| text.strip_suffix("м³")).unwrap_or(&text),
        _ => &text,
    };
    if let Ok(value) = digits.trim_end().parse::<f64>() {
        return value.is_finite().then_some(value);
    }
    if kind == Kind::Length {
        let unit = text.replace("мм", "mm").replace("см", "cm").replace('м', "m");
        return m.units.parse(&unit);
    }
    None
}

fn group(m: &Model, e: &Element, name: &str) -> bool {
    let category = crate::graphics::category_of(m, e);
    match name {
        "*" => true,
        "3d" => crate::graphics::is_model(category) || matches!(category, "pointcloud" | "modelgroup" | "link"),
        "2d" => {
            crate::graphics::ANNOTATION.contains(&category)
                || matches!(category, "image" | "cadimport" | "table" | "detailgroup" | "repeatingdetail")
        }
        _ => e.category().eq_ignore_ascii_case(name),
    }
}

struct Test {
    op: Operator,
    text: String,
    numeric: Option<f64>,
    id: Option<Id>,
}

impl Test {
    fn new(m: &Model, rule: &Criterion, kind: Kind) -> Result<Self, String> {
        use Operator::*;
        let mut text = rule.value.to_lowercase();
        let field = canonical(&rule.field);
        let compare = rule.op.numeric() || matches!(rule.op, Equal | NotEqual);
        let mut numeric = None;
        let mut id = None;
        if compare {
            if field == "ID" {
                id = Some(text.trim().parse::<Id>().map_err(|_| "give an unsigned element ID")?);
            } else if field == "GUID" && !rule.op.numeric() {
                text = crate::model::Guid::parse(text.trim()).ok_or("give an element GUID")?.to_string();
            } else if matches!(kind, Kind::Number | Kind::Length | Kind::Area | Kind::Volume) {
                numeric = Some(number(m, kind, &text).ok_or_else(|| format!("give a finite number for `{field}`"))?);
            } else if rule.op.numeric() {
                return Err(format!("use a numeric field for ordering, `{field}` holds {}", schedule::holding(kind)));
            } else if kind == Kind::YesNo {
                text = match text.trim() {
                    "yes" | "да" | "true" | "1" => "yes",
                    "no" | "нет" | "false" | "0" => "no",
                    _ => return Err(format!("give yes or no for `{field}`")),
                }
                .into();
            }
        }
        Ok(Self { op: rule.op, text, numeric, id })
    }

    fn compare(&self, order: std::cmp::Ordering) -> bool {
        use Operator::*;
        match self.op {
            Equal => order.is_eq(),
            NotEqual => order.is_ne(),
            Less => order.is_lt(),
            LessOrEqual => order.is_le(),
            Greater => order.is_gt(),
            GreaterOrEqual => order.is_ge(),
            _ => false,
        }
    }

    fn matches(&self, m: &Model, e: &Element, field: &str, value: &Value) -> bool {
        use Operator::*;
        let empty = match value {
            Value::Null => true,
            Value::String(s) => s.is_empty(),
            Value::Array(a) => a.is_empty(),
            _ => false,
        };
        match self.op {
            IsEmpty => return empty,
            IsNotEmpty => return !empty,
            _ if empty => return false,
            _ => {}
        }
        if field == CATEGORY {
            return group(m, e, &self.text) == (self.op == Equal);
        }
        if let Some(id) = self.id {
            return value.as_u64().is_some_and(|v| self.compare(v.cmp(&id)));
        }
        if let Some(n) = self.numeric {
            return value.as_f64().and_then(|v| v.partial_cmp(&n)).is_some_and(|o| self.compare(o));
        }
        let holds = |v: &Value| {
            let Some(text) = scalar(v) else { return false };
            let text = text.to_lowercase();
            match self.op {
                Equal | NotEqual => text == self.text,
                Contains | NotContains => text.contains(&self.text),
                StartsWith => text.starts_with(&self.text),
                EndsWith => text.ends_with(&self.text),
                _ => false,
            }
        };
        let present = if let Value::Array(a) = value { a.iter().any(holds) } else { holds(value) };
        present != matches!(self.op, NotEqual | NotContains)
    }
}

/// Evaluate inexpensive constraints before constructing a schedule row.
/// Each field is read once per element even when it has several alternatives.
pub fn matching(m: &Model, ids: &[Id], criteria: &Criteria) -> Result<Vec<Id>, String> {
    criteria.validate()?;
    let mut groups = BTreeMap::<&str, Vec<Test>>::new();
    let fields = OnceCell::new();
    for rule in &criteria.rules {
        let name = canonical(&rule.field);
        if name == CATEGORY && rule.op == Operator::Equal && rule.value == "*" {
            continue;
        }
        let kind = common_kind(name)
            .or_else(|| {
                let all = fields.get_or_init(|| all_criteria_fields(m).into_iter().collect::<BTreeMap<_, _>>());
                all.get(name).copied()
            })
            .ok_or_else(|| format!("unknown selection field `{name}`"))?;
        groups.entry(name).or_default().push(Test::new(m, rule, kind)?);
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|(name, _)| match *name {
        CATEGORY | "ID" => 0,
        "Layer" | "Layer Combination" | "Level" | "GUID" | "Object" | "Type" => 1,
        _ if m.parameters.contains_key(*name) => 2,
        "Surface" => 4,
        _ => 3,
    });
    let mut seen = HashSet::new();
    let mut layer_matches = BTreeMap::new();
    let mut search = Search::new(m);
    let mut out = Vec::new();
    for &id in ids {
        let Some(e) = m.elements.get(id) else { continue };
        if !seen.insert(id) {
            continue;
        }
        let row = OnceCell::new();
        let check = |&(name, ref tests): &(&str, Vec<Test>)| {
            let mut evaluate = || {
                // An absent column is different from an applicable field with an empty value.
                if search.kind(e, name).is_none() {
                    return false;
                }
                let value = search.value(id, e, name, &row);
                let passes = |test: &Test| test.matches(m, e, name, &value);
                if criteria.mode == MatchMode::All { tests.iter().all(passes) } else { tests.iter().any(passes) }
            };
            // Combinations can number in the hundreds. Evaluate their list once per layer.
            if name == "Layer Combination" { *layer_matches.entry(m.project_layer(id)).or_insert_with(evaluate) } else { evaluate() }
        };
        if groups.is_empty() || if criteria.mode == MatchMode::Any { groups.iter().any(check) } else { groups.iter().all(check) } {
            out.push(id);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ParameterKind, ProjectParameter};
    use Operator::*;
    use serde_json::json;

    fn example() -> (Model, [Id; 3]) {
        let mut m = Model::new("Search");
        m.parameters.insert(
            "Room code".into(),
            ProjectParameter { categories: vec!["wall".into()], kind: ParameterKind::Text, ..Default::default() },
        );
        m.parameters.insert(
            "Verified".into(),
            ProjectParameter { categories: vec!["wall".into()], kind: ParameterKind::YesNo, ..Default::default() },
        );
        let level = m.guid(100000);
        let a = m.insert(
            serde_json::from_value(json!({
                "category":"wall", "level":level, "type":"Generic - 200mm", "height":3000,
                "start":[0,0],"end":[4000,0],
                "params":{"Room code":"Пост №12","Verified":true,"Paint":{"exterior":"Clay","interior":"Lime"}}
            }))
            .unwrap(),
        );
        let b = m.insert(
            serde_json::from_value(json!({
                "category":"wall", "level":level, "type":"Generic - 200mm", "height":3500,
                "start":[0,5000],"end":[3000,5000]
            }))
            .unwrap(),
        );
        let c = m.insert(serde_json::from_value(json!({"category":"text","at":[0,0],"view":level,"text":"Пост №14"})).unwrap());
        (m, [a, b, c])
    }

    fn query(m: &Model, ids: &[Id], mode: MatchMode, rules: &[(&str, Operator, &str)]) -> Result<Vec<Id>, String> {
        let rules = rules.iter().map(|&(field, op, value)| Criterion { field: field.into(), op, value: value.into() }).collect();
        matching(m, ids, &Criteria { mode, rules })
    }

    #[test]
    fn find_select_displays_non_adjacent_alternatives_together() {
        let (m, ids) = example();
        let mut criteria = Criteria {
            mode: MatchMode::Auto,
            rules: [("Category", "wall"), ("Id", "10"), ("Category", "text"), ("Layer", "A"), ("ID", "11")]
                .map(|(field, value)| Criterion { field: field.into(), value: value.into(), ..Default::default() })
                .to_vec(),
        };
        let before = matching(&m, &ids, &criteria).unwrap();
        criteria.group_fields();
        assert_eq!(criteria.rules.iter().map(|r| r.field.as_str()).collect::<Vec<_>>(), ["Category", "Category", "ID", "ID", "Layer"]);
        assert_eq!(criteria.rules[1].value, "text");
        assert_eq!(criteria.rules[2].value, "10");
        assert_eq!(matching(&m, &ids, &criteria).unwrap(), before);
    }

    #[test]
    fn find_select_groups_alternatives_and_respects_scope_and_order() {
        let (m, [a, b, c]) = example();
        let ids = [c, b, c, a, b];
        let rules = [("Category", Equal, "wall"), ("Category", Equal, "text"), ("ID", NotEqual, &a.to_string())];
        assert_eq!(query(&m, &ids, MatchMode::Auto, &rules).unwrap(), [c, b]);
        assert!(query(&m, &ids, MatchMode::All, &rules).unwrap().is_empty());
        assert_eq!(query(&m, &ids, MatchMode::Any, &rules).unwrap(), [c, b, a]);
        assert_eq!(query(&m, &ids, MatchMode::Any, &[("Category", Equal, "*"), ("Text", Contains, "ПОСТ")]).unwrap(), [c]);
        assert_eq!(query(&m, &ids, MatchMode::Auto, &[("Category", NotEqual, "2d")]).unwrap(), [b, a]);
        assert_eq!(query(&m, &[b, c], MatchMode::Auto, &[("Category", Equal, "3d")]).unwrap(), [b]);
        assert!(query(&m, &[], MatchMode::Auto, &[("Category", Equal, "*")]).unwrap().is_empty());
    }

    #[test]
    fn find_select_reads_schedule_numbers_and_project_parameters_without_rounding() {
        let (m, ids @ [a, b, _]) = example();
        let fields = criteria_fields(&m, &ids);
        assert!(fields.contains(&("Room code".into(), Kind::Text)));
        let rules = [("Category", Equal, "wall"), ("Length", Greater, "3,5 м"), ("Height", LessOrEqual, "300 см")];
        assert_eq!(query(&m, &ids, MatchMode::All, &rules).unwrap(), [a]);
        assert_eq!(query(&m, &ids, MatchMode::All, &[("Height", GreaterOrEqual, "3500 мм")]).unwrap(), [b]);
        assert_eq!(query(&m, &ids, MatchMode::All, &[("Verified", Equal, "нет")]).unwrap(), [b]);
        assert_eq!(query(&m, &ids, MatchMode::All, &[("Room code", StartsWith, "пост"), ("Room code", EndsWith, "12")]).unwrap(), [a]);
        assert_eq!(query(&m, &ids, MatchMode::All, &[("Category", Equal, "wall"), ("Room code", IsEmpty, "")]).unwrap(), [b]);
        assert_eq!(query(&m, &ids, MatchMode::Auto, &[("Room code", IsEmpty, "")]).unwrap(), [b]);
        let values = samples(&m, a, ["Room code", "Height", "Layer", "Type", "GUID"]);
        assert_eq!(values["Room code"], "Пост №12");
        for (field, value) in values {
            assert!(query(&m, &ids, MatchMode::All, &[(&field, Equal, &value)]).unwrap().contains(&a));
        }
    }

    #[test]
    fn find_select_layer_combination_tests_visibility_even_on_locked_layers() {
        let (mut m, ids @ [a, b, c]) = example();
        let walls = m.project_layer(a);
        let labels = m.project_layer(c);
        assert_ne!(walls, labels);
        let mut combination = crate::project_layers::Combination { name: "Working copy".into(), ..Default::default() };
        combination.hidden.insert(labels);
        combination.locked.insert(walls);
        m.project_layers.catalogue.combinations.insert(99, combination);
        let field = "Layer Combination";
        assert!(choices(&m, &[a], field).contains(&"Working copy".into()));
        assert!(!choices(&m, &[c], field).contains(&"Working copy".into()));
        assert_eq!(query(&m, &ids, MatchMode::Auto, &[(field, Equal, "working copy")]).unwrap(), [a, b]);
        assert_eq!(query(&m, &ids, MatchMode::Auto, &[(field, NotEqual, "working copy")]).unwrap(), [c]);
    }

    #[test]
    fn find_select_keeps_distinct_surface_names_and_negates_the_whole_set() {
        let (m, [a, _, _]) = example();
        assert_eq!(choices(&m, &[a], "Surface"), ["Clay", "Lime"]);
        assert_eq!(query(&m, &[a], MatchMode::Auto, &[("Surface", Equal, "Lime")]).unwrap(), [a]);
        assert!(query(&m, &[a], MatchMode::Auto, &[("Surface", NotContains, "lay")]).unwrap().is_empty());
    }

    #[test]
    fn find_select_checks_serialized_rules_and_bad_values() {
        let (m, ids) = example();
        let query_data: Criteria = serde_json::from_value(json!({"rules":[{"field":"Category","value":"wall"}]})).unwrap();
        assert_eq!(query_data.mode, MatchMode::Auto);
        assert_eq!(serde_json::from_value::<Criteria>(serde_json::to_value(&query_data).unwrap()).unwrap(), query_data);
        assert!(Criteria::default().validate().is_err());
        let guid = m.guid(ids[0]).to_string();
        for rule in [
            ("Category", Contains, "all"),
            ("Height", Less, "NaN"),
            ("Bogus", IsEmpty, ""),
            ("Type", Greater, "4"),
            ("GUID", Greater, guid.as_str()),
        ] {
            assert!(query(&m, &ids, MatchMode::All, &[rule]).is_err());
        }
    }
}
