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

/// Inclusive bounds after evaluating a placement. Missing ends are unbounded.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InputRange {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl InputRange {
    pub fn empty(self) -> bool {
        self.min.zip(self.max).is_some_and(|(lo, hi)| lo > hi)
    }

    pub fn intersect(self, other: Self) -> Self {
        Self { min: self.min.into_iter().chain(other.min).reduce(f64::max), max: self.max.into_iter().chain(other.max).reduce(f64::min) }
    }

    pub fn allows(self, value: &Value) -> bool {
        value.as_f64().is_none_or(|x| self.min.is_none_or(|lo| x >= lo) && self.max.is_none_or(|hi| x <= hi))
    }

    pub(super) fn check(self, name: &str, value: Option<f64>) -> Result<(), String> {
        if let Some(lo) = self.min
            && value.is_none_or(|x| x < lo)
        {
            return Err(format!("{name} must be at least {lo}"));
        }
        if let Some(hi) = self.max
            && value.is_none_or(|x| x > hi)
        {
            return Err(format!("{name} must be at most {hi}"));
        }
        Ok(())
    }

    /// Bounds are in native units, even where an editor also accepts project units.
    pub fn label(self, kind: Kind) -> Option<String> {
        let unit = match kind {
            Kind::Length => " mm",
            Kind::Area => " mm²",
            Kind::Volume => " mm³",
            Kind::Angle => "°",
            _ => "",
        };
        match (self.min, self.max) {
            (Some(lo), Some(hi)) if lo > hi => Some("∅".into()),
            (Some(lo), Some(hi)) => Some(format!("{lo} … {hi}{unit}")),
            (Some(lo), None) => Some(format!("≥ {lo}{unit}")),
            (None, Some(hi)) => Some(format!("≤ {hi}{unit}")),
            (None, None) => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct InputState {
    pub locked: bool,
    pub hidden: bool,
    pub controls: Vec<Control>,
    pub range: InputRange,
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

impl Parameter {
    pub fn input_range(&self, state: Option<&InputState>) -> InputRange {
        state.map_or_else(|| self.input.as_ref().map(|i| i.fixed_range()).unwrap_or_default(), |s| s.range)
    }
}

impl Input {
    pub(super) fn conditions_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        self.min_expr
            .iter_mut()
            .chain(&mut self.max_expr)
            .chain(&mut self.valid_if)
            .chain(&mut self.locked)
            .chain(&mut self.hidden)
            .chain(self.controls.iter_mut().filter_map(|c| c.show.as_mut()))
    }

    pub(super) fn check_access(&self, known: impl Fn(&str) -> bool) -> Result<(), String> {
        let invalid = |s: &String| s.len() > 1024 || s.chars().any(char::is_control);
        if self.controls.len() > 32 || self.controls.iter().any(|c| [&c.title, &c.group, &c.caption, &c.tooltip].into_iter().any(invalid)) {
            return Err("invalid input controls".into());
        }
        let conditions =
            self.locked.iter().chain(&self.hidden).chain(&self.valid_if).chain(self.controls.iter().filter_map(|c| c.show.as_ref()));
        let limits = self.min_expr.iter().chain(&self.max_expr);
        for (what, condition) in conditions.map(|e| ("condition", e)).chain(limits.map(|e| ("bound", e))) {
            match condition {
                Expr::Formula(f) => {
                    if f.chars().count() > MAX_FORMULA {
                        return Err(format!("input {what} too long"));
                    }
                    if let Some(name) = names(f)?.iter().find(|n| !known(n)) {
                        return Err(format!("unknown input {what} parameter {name}"));
                    }
                }
                Expr::Number(x) if !x.is_finite() => return Err(format!("invalid input {what}")),
                Expr::Number(_) => {}
            }
        }
        Ok(())
    }

    pub fn conditional(&self) -> bool {
        self.locked.is_some() || self.hidden.is_some() || !self.controls.is_empty() || self.dynamic_range()
    }

    pub fn dynamic_range(&self) -> bool {
        self.min_expr.is_some() || self.max_expr.is_some()
    }

    pub fn fixed_range(&self) -> InputRange {
        InputRange { min: self.min, max: self.max }
    }

    pub(super) fn range<'a>(
        &'a self,
        values: &BTreeMap<String, Val>,
        read: &mut HashMap<&'a str, Result<Node, String>>,
    ) -> Result<InputRange, String> {
        let mut range = self.fixed_range();
        if let Some(e) = &self.min_expr {
            range.min = Some(number(e, values, read).map_err(|why| format!("min_expr: {why}"))?);
        }
        if let Some(e) = &self.max_expr {
            range.max = Some(number(e, values, read).map_err(|why| format!("max_expr: {why}"))?);
        }
        if range.empty() {
            return Err("minimum exceeds maximum".into());
        }
        if self.grip.is_some() && !range.min.zip(range.max).is_some_and(|(lo, hi)| lo > 0. && hi > lo) {
            return Err("invalid plan grip limits".into());
        }
        Ok(range)
    }

    pub fn state(&self, values: &BTreeMap<String, Val>) -> InputState {
        self.state_with(values, &mut HashMap::new())
    }

    fn state_with<'a>(&'a self, values: &BTreeMap<String, Val>, read: &mut HashMap<&'a str, Result<Node, String>>) -> InputState {
        let range = self.range(values, read);
        let mut on = |test: &'a Expr| number(test, values, read).map(|x| x != 0.);
        InputState {
            locked: range.is_err() || self.locked.as_ref().is_some_and(|e| on(e).unwrap_or(true)),
            hidden: self.hidden.as_ref().is_some_and(|e| on(e).unwrap_or(false)),
            controls: self.controls.iter().filter(|c| c.show.as_ref().is_none_or(|e| on(e).unwrap_or(false))).cloned().collect(),
            range: range.unwrap_or_else(|_| self.fixed_range()),
        }
    }
}

impl ObjectDefinition {
    pub fn has_input_rules(&self) -> bool {
        self.parameters.iter().any(|p| p.input.as_ref().is_some_and(|i| i.conditional()))
    }

    pub fn input_states(&self, variant: &str, local: &BTreeMap<String, Value>) -> BTreeMap<String, InputState> {
        self.input_states_in(variant, local, DEFAULT_WALL)
    }

    pub fn input_states_in(&self, variant: &str, local: &BTreeMap<String, Value>, wall: f64) -> BTreeMap<String, InputState> {
        if !self.has_input_rules() {
            return BTreeMap::new();
        }
        let seeds = if self.allows_overrides() || local.is_empty() {
            BTreeMap::new()
        } else {
            // A variant editor can also stage values on a type without local overrides.
            self.variant_inputs().filter_map(|p| Some((p.name.clone(), read(p, local.get(&p.name)?).ok()?))).collect()
        };
        self.input_states_seeded(variant, local, wall, &seeds)
    }

    /// Evaluate a draft against the same view options as the placed object.
    pub fn input_states_seeded(
        &self,
        variant: &str,
        local: &BTreeMap<String, Value>,
        wall: f64,
        seeds: &BTreeMap<String, Val>,
    ) -> BTreeMap<String, InputState> {
        // A pending edit may have tightened a bound beyond another field's value.
        // Keep showing the new limits so that the user can correct that field.
        let mut parsed = HashMap::new();
        let values = self.resolved_values(variant, local, wall, seeds, &self.parameters_by_name(), (&mut parsed, None)).unwrap_or_default();
        self.states_with(&values, &mut parsed)
    }

    /// Reuse a placement's resolved values, including the actual host thickness.
    pub fn input_states_for(&self, values: &BTreeMap<String, Val>) -> BTreeMap<String, InputState> {
        self.states_with(values, &mut HashMap::new())
    }

    fn states_with<'a>(
        &'a self,
        values: &BTreeMap<String, Val>,
        parsed: &mut HashMap<&'a str, Result<Node, String>>,
    ) -> BTreeMap<String, InputState> {
        self.parameters
            .iter()
            .filter_map(|p| {
                let input = p.input.as_ref().filter(|i| i.conditional())?;
                Some((p.name.clone(), input.state_with(values, parsed)))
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
        // Locks govern which edits may be made. Ranges, like other constraints,
        // are checked on the final values, also on reload and for nested objects.
        if !self.parameters.iter().any(|p| p.input.as_ref().is_some_and(|i| i.locked.is_some())) {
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
fn input_bounds_reject_an_exact_contact_without_losing_either_adjacent_range() {
    use serde_json::json;
    let mut def: ObjectDefinition = serde_json::from_value(json!({
        "category":"generic","types":{"A":{}},
        "parameters":[
            {"name":"Rail","value":750,"input":{"id":"rail","min":400,"max":1000,"valid_if":"abs(Rail - Stop) > 0"}},
            {"name":"Stop","value":700}
        ],
        "forms":[{"profile":[[0,0],[100,0],[100,20],[0,20]],"to":"Rail"}]
    }))
    .unwrap();
    def.check(&|_| true).unwrap();
    def.rename_parameter("Stop", "Break");
    let def: ObjectDefinition = serde_json::from_value(serde_json::to_value(def).unwrap()).unwrap();
    def.check(&|_| true).unwrap();
    let values = |name: &str, x: f64| def.values_seeded("A", &BTreeMap::new(), DEFAULT_WALL, &[(name.into(), Val::Number(x))].into());
    for x in [400., 699.99999999, 700.00000001, 1000.] {
        values("Rail", x).unwrap();
    }
    assert!(values("Rail", 700.).unwrap_err().contains("invalid combination"));
    assert!(values("Break", 750.).unwrap_err().contains("invalid combination"));
    assert!(values("Rail", 1001.).is_err());
    let mut invalid = json!(&def);
    invalid["parameters"][0]["input"]["valid_if"] = json!("Missing");
    let invalid: ObjectDefinition = serde_json::from_value(invalid).unwrap();
    assert!(invalid.check(&|_| true).unwrap_err().contains("Missing"));
}

#[test]
fn input_bounds_validate_formulas_and_follow_a_rename() {
    use serde_json::json;
    let mut def: ObjectDefinition = serde_json::from_value(json!({
        "category":"generic","types":{"A":{},"B":{"Height":1600}},
        "parameters":[
            {"name":"Rail","value":600,"input":{"id":"rail","min_expr":"Height / 4","max_expr":"Clear - 50"}},
            {"name":"Height","value":1200,"instance":false}
        ],
        "locals":[{"name":"Clear","formula":"Height - 100"}],
        "forms":[{"profile":[[0,0],[100,0],[100,20],[0,20]],"to":"Rail"}]
    }))
    .unwrap();
    def.check(&|_| true).unwrap();
    def.rename_parameter("Height", "Overall Height");
    let def: ObjectDefinition = serde_json::from_value(serde_json::to_value(def).unwrap()).unwrap();
    def.check(&|_| true).unwrap();
    assert_eq!(def.input_states("B", &BTreeMap::new())["Rail"].range, InputRange { min: Some(400.), max: Some(1450.) });
    let draft = [("Overall Height".into(), json!(500))].into();
    assert_eq!(def.input_states("A", &draft)["Rail"].range.label(Kind::Length).unwrap(), "125 … 350 mm");
    let seeds = [("Overall Height".into(), Val::Number(500.))].into();
    assert!(def.values_seeded("A", &BTreeMap::new(), DEFAULT_WALL, &seeds).unwrap_err().contains("Rail must be at most 350"));
    for (field, value, why) in [
        ("min", json!(1), "invalid range"),
        ("max", json!(800), "invalid range"),
        ("max_expr", json!("Missing"), "Missing"),
        ("min_expr", json!("1 / 0"), "min_expr"),
        ("max_expr", json!("Overall Height / 8"), "minimum exceeds maximum"),
        ("min_expr", json!("Overall Height / 2"), "Rail must be at least 800"),
    ] {
        let mut bad = json!(&def);
        bad["parameters"][0]["input"][field] = value;
        let bad: ObjectDefinition = serde_json::from_value(bad).unwrap();
        let error = bad.check(&|_| true).unwrap_err();
        assert!(error.contains(why), "{field}: {error}");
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
