//! Input rules are evaluated on a complete placement, after its variant, local values and
//! computed results. Reading an object (including undo, reload and opening a file) is never an edit.
use super::*;

/// A field on one of the object's own pages. Hiding the ordinary row does not hide this field.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    pub page: u32,
    #[serde(default)]
    pub parent: u32,
    #[serde(default)]
    pub title: String,
    /// The order of the field in its object's dialog, across all pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<u16>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub caption: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tooltip: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<Expr>,
}

impl Control {
    /// Unplaced parameters follow the pages in their original order.
    pub fn position(control: Option<&Self>) -> (u16, u32) {
        control.map_or((u16::MAX, u32::MAX), |c| (c.order.unwrap_or(u16::MAX), c.page))
    }

    pub fn page_name(&self) -> String {
        if self.title.is_empty() { self.page.to_string() } else { self.title.clone() }
    }

    pub fn heading(&self) -> String {
        if self.group.is_empty() { self.page_name() } else { format!("{} / {}", self.page_name(), self.group) }
    }

    /// Keep a placement's fields together without rearranging the parameters
    /// stored by the object. Ordinary groups follow in their native order.
    pub fn sections<'a, T>(fields: impl IntoIterator<Item = T>, layout: impl Fn(&T) -> (Under, Option<&'a Self>)) -> Vec<(Under, Vec<T>)> {
        let mut groups: BTreeMap<Under, Vec<_>> = BTreeMap::new();
        for field in fields {
            let (own, control) = layout(&field);
            let group = control.map_or(own, |c| Under::Own(c.heading()));
            groups.entry(group).or_default().push((Self::position(control), field));
        }
        for rows in groups.values_mut() {
            rows.sort_by_key(|row| row.0);
        }
        let mut order = Under::listed(groups.keys().cloned());
        order.sort_by_key(|g| groups[g][0].0);
        order
            .into_iter()
            .map(|g| {
                let fields = groups.remove(&g).unwrap_or_default().into_iter().map(|(_, f)| f).collect();
                (g, fields)
            })
            .collect()
    }

    pub fn label(&self) -> Option<&str> {
        (!self.caption.is_empty()).then_some(self.caption.as_str())
    }

    pub fn help(&self) -> Option<&str> {
        (!self.tooltip.is_empty()).then_some(self.tooltip.as_str())
    }
}

#[derive(Clone, Debug, Default)]
pub struct InputState {
    pub locked: bool,
    pub hidden: bool,
    pub controls: Vec<Control>,
}

impl InputState {
    /// A hidden ordinary row can still have an explicit field on an active page.
    pub fn listed(&self) -> bool {
        !self.hidden || !self.controls.is_empty()
    }

    /// A property palette has one row per parameter. A page may repeat a
    /// parameter that another page uses too, with a different caption.
    pub fn control(&self, page: Option<u32>) -> Option<&Control> {
        self.controls.iter().filter(|c| c.page != 0 && page.is_none_or(|id| id == c.page)).min_by_key(|c| Control::position(Some(c)))
    }
}

impl Input {
    pub(super) fn conditions_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        self.locked.iter_mut().chain(&mut self.hidden).chain(self.controls.iter_mut().filter_map(|c| c.show.as_mut()))
    }

    pub(super) fn check_access(&self, known: impl Fn(&str) -> bool) -> Result<(), String> {
        let invalid = |s: &String| s.len() > 1024 || s.chars().any(char::is_control);
        if self.controls.len() > 32 || self.controls.iter().any(|c| [&c.title, &c.group, &c.caption, &c.tooltip].into_iter().any(invalid)) {
            return Err("invalid input controls".into());
        }
        let conditions = self.locked.iter().chain(&self.hidden).chain(self.controls.iter().filter_map(|c| c.show.as_ref()));
        for condition in conditions {
            match condition {
                Expr::Formula(f) => {
                    if f.chars().count() > MAX_FORMULA {
                        return Err("input condition too long".into());
                    }
                    if let Some(name) = names(f)?.iter().find(|n| !known(n)) {
                        return Err(format!("unknown input condition parameter {name}"));
                    }
                }
                Expr::Number(x) if !x.is_finite() => return Err("invalid input condition".into()),
                Expr::Number(_) => {}
            }
        }
        Ok(())
    }

    pub fn conditional(&self) -> bool {
        self.locked.is_some() || self.hidden.is_some() || !self.controls.is_empty()
    }

    pub fn state(&self, values: &BTreeMap<String, Val>) -> InputState {
        let on = |test: &Expr| worth(test, values).map(|x| x != 0.);
        InputState {
            locked: self.locked.as_ref().is_some_and(|e| on(e).unwrap_or(true)),
            hidden: self.hidden.as_ref().is_some_and(|e| on(e).unwrap_or(false)),
            controls: self.controls.iter().filter(|c| c.show.as_ref().is_none_or(|e| on(e).unwrap_or(false))).cloned().collect(),
        }
    }
}

impl ObjectDefinition {
    pub fn has_input_rules(&self) -> bool {
        self.parameters.iter().any(|p| p.input.as_ref().is_some_and(|i| i.conditional()))
    }

    pub fn input_states(&self, variant: &str, local: &BTreeMap<String, Value>) -> BTreeMap<String, InputState> {
        if !self.has_input_rules() {
            return BTreeMap::new();
        }
        let values = if self.allows_overrides() || local.is_empty() {
            self.values(variant, local)
        } else {
            // A variant editor can also stage values on a type without local overrides.
            let seeds: BTreeMap<_, _> =
                self.variant_inputs().filter_map(|p| Some((p.name.clone(), read(p, local.get(&p.name)?).ok()?))).collect();
            self.values_seeded(variant, local, DEFAULT_WALL, &seeds)
        }
        .unwrap_or_default();
        self.parameters
            .iter()
            .filter_map(|p| {
                let input = p.input.as_ref().filter(|i| i.conditional())?;
                Some((p.name.clone(), input.state(&values)))
            })
            .collect()
    }

    /// Check only changed values. A dialog can send a full variant including locked values
    /// that have not changed. Removing a local override, in contrast, is an edit too.
    pub fn check_input_edits<'a>(
        &self,
        variant: &str,
        local: &BTreeMap<String, Value>,
        edits: impl IntoIterator<Item = (&'a String, &'a Value)>,
    ) -> Result<(), String> {
        if !self.has_input_rules() {
            return Ok(());
        }
        let Some(base) = self.types.get(variant) else { return Ok(()) };
        let before = self.input_states(variant, local);
        let mut draft = local.clone();
        let mut held = Vec::new();
        // An editor can enable a field and set it in the same patch. Evaluate only the
        // changes that were allowed at the start first. A field cannot unlock itself.
        for (name, value) in edits {
            let Some(p) = self.parameters.iter().find(|p| p.name == *name) else { continue };
            let now = local.get(name).or_else(|| base.get(name)).unwrap_or(&p.value);
            if value == now || (value.is_number() && value.as_f64() == now.as_f64()) {
                continue;
            }
            if before.get(name).is_some_and(|s| s.locked) {
                held.push(name);
            } else if value.is_null() {
                draft.remove(name);
            } else {
                draft.insert(name.clone(), value.clone());
            }
        }
        if !held.is_empty() {
            let after = self.input_states(variant, &draft);
            if let Some(name) = held.into_iter().find(|n| after.get(*n).is_some_and(|s| s.locked)) {
                return Err(format!("input {name} is locked"));
            }
        }
        Ok(())
    }
}

#[test]
fn input_panels_validate_help_after_round_trip_without_changing_the_label() {
    let mut control: Control =
        serde_json::from_value(serde_json::json!({"page":1,"caption":"Width","tooltip":"Across the frame"})).unwrap();
    control = serde_json::from_value(serde_json::to_value(control).unwrap()).unwrap();
    assert_eq!(control.label(), Some("Width"));
    assert_eq!(control.help(), Some("Across the frame"));
    let mut input: Input = serde_json::from_value(serde_json::json!({"id":"width","controls":[control]})).unwrap();
    assert!(input.check_access(|_| true).is_ok());
    input.controls[0].tooltip = "a".repeat(1025);
    assert!(input.check_access(|_| true).is_err());
    input.controls[0].tooltip = "Bad\nhelp".into();
    assert!(input.check_access(|_| true).is_err());
}

#[test]
fn input_panels_follow_the_active_page_preserve_fallback_rows_and_validate_captions() {
    use serde_json::json;
    let mut def = ObjectDefinition::default();
    def.types.insert("A".into(), BTreeMap::new());
    def.parameters = serde_json::from_value(json!([
        {"name":"Length","value":750,"input":{"id":"length","hidden":1,"locked":"Fixed","controls":[
            {"page":1,"order":3,"show":"Fixed","title":"Front","group":"Size","caption":"Span"},
            {"page":2,"order":0,"show":"not(Fixed)","title":"Side","caption":"Depth"}]}},
        {"name":"Fixed","kind":"yesno","value":true},
        {"name":"Width","value":400,"input":{"id":"width","controls":[{"page":1,"order":2,"title":"Front","group":"Size"}]}}
    ]))
    .unwrap();
    let mut decoded: ObjectDefinition = serde_json::from_value(serde_json::to_value(def).unwrap()).unwrap();
    let states = decoded.input_states("A", &BTreeMap::new());
    let first = &states["Length"];
    assert!(first.listed() && first.locked && first.hidden);
    assert_eq!(first.control(None).unwrap().label(), Some("Span"));
    assert!(first.control(Some(2)).is_none());
    let sections = Control::sections(decoded.parameters.iter(), |p| (p.group(), states.get(&p.name).and_then(|s| s.control(None))));
    assert_eq!(sections[0].0.label(), "Front / Size");
    assert_eq!(sections[0].1[0].name, "Width");
    assert_eq!(sections[1].1[0].name, "Fixed");
    let states = decoded.input_states("A", &[("Fixed".into(), json!(false))].into());
    let second = &states["Length"];
    assert!(!second.locked && second.listed());
    assert_eq!(second.control(None).unwrap().label(), Some("Depth"));
    let input = decoded.parameters[0].input.as_mut().unwrap();
    input.controls[0].caption = "Bad\nname".into();
    assert!(input.check_access(|_| true).is_err());
}

#[test]
fn input_access_native_conditions_follow_a_rename_and_round_trip() {
    use serde_json::json;
    let mut def = ObjectDefinition::default();
    def.types.insert("A".into(), BTreeMap::new());
    def.parameters = serde_json::from_value(json!([
        {"name":"Length","value":750,"input":{"id":"length","hidden":"not(Driver)","locked":"Driver",
            "controls":[{"page":3,"show":"Driver"}]}},
        {"name":"Driver","kind":"yesno","value":true}
    ]))
    .unwrap();
    def.rename_parameter("Driver", "Switch");
    let def: ObjectDefinition = serde_json::from_value(serde_json::to_value(def).unwrap()).unwrap();
    let states = def.input_states("A", &BTreeMap::new());
    let first = &states["Length"];
    assert!(first.locked && !first.hidden && first.controls.len() == 1);
    let states = def.input_states("A", &[("Switch".into(), json!(false))].into());
    let second = &states["Length"];
    assert!(!second.locked && second.hidden && second.controls.is_empty());
    let input = def.parameters[0].input.as_ref().unwrap();
    assert!(input.check_access(|name| name == "Switch").is_ok());
    assert!(input.check_access(|_| false).is_err());
}
