//! A placed part can drive every nominal dimension from other lengths.
//! Keep the script's assignments, including locked offsets read by its
//! plan, only if the entire group of placed tables agrees with them.
use super::*;
use openarchistudio_oas::formula::{self, Node};

const SIZE: [(&str, &str); 3] = [("a", "Width"), ("b", "Depth"), ("zzyzx", "Height")];

pub(crate) struct Outputs {
    fields: BTreeMap<String, String>,
    modes: BTreeMap<String, i64>,
}

pub(in crate::convert) fn applicable(def: &Value, scripts: &source::Scripts) -> bool {
    let Some(fields) = def["parameters"].as_array() else { return false };
    fields.len() + SIZE.len() <= MAX_INPUTS
        && fields.iter().any(|p| p["kind"] == "length")
        && fields.iter().all(|p| !SIZE.iter().any(|(_, name)| p["name"] == *name))
        && scripts.by_role.get("VLSC").is_some_and(|s| s.to_ascii_lowercase().contains("lock"))
}

// The same assignment must hold in all allowed states. Minima, maxima
// and switches are finite. Inverses and variable divisors are not.
fn bounded(node: &Node) -> bool {
    match node {
        Node::Number(_) | Node::Name(_) => true,
        Node::Minus(a) => bounded(a),
        Node::Chain(a, rest) => {
            bounded(a)
                && rest.iter().all(|(op, r)| match op {
                    '+' | '-' | '*' => bounded(r),
                    '/' => matches!(r, Node::Number(n) if *n != 0.),
                    _ => false,
                })
        }
        Node::Call(op, args) => {
            let arity = match op.as_str() {
                "sin" | "cos" | "abs" | "not" => args.len() == 1,
                "min" | "max" | "and" | "or" => !args.is_empty(),
                "if" => args.len() == 3,
                _ => false,
            };
            arity && args.iter().all(bounded)
        }
        Node::Op(op, a, b) => matches!(op, '=' | '<' | '>' | 'l' | 'g') && bounded(a) && bounded(b),
    }
}

/// PARAMETERS affects the next interpretation. A part can use a
/// previously computed length in a different locked dimension. Expand
/// such references only for locked, numeric definitions whose entire
/// assignment chain can be checked against the placed table.
fn expand_locked(
    set: &BTreeMap<String, String>,
    scripts: &source::Scripts,
    name: &str,
    expanded: &mut BTreeMap<String, String>,
    stack: &mut Vec<String>,
) -> Option<()> {
    if expanded.contains_key(name) {
        return Some(());
    }
    if stack.len() >= 12 || expanded.len() >= MAX_INPUTS || stack.iter().any(|key| key == name) {
        return None;
    }
    stack.push(name.to_owned());
    let mut out = String::new();
    let raw = set.get(name)?;
    for token in raw.split_inclusive(|c: char| !c.is_alphanumeric() && c != '_') {
        let word = token.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '_');
        if let Some(key) = word.strip_prefix("Input_")
            && set.contains_key(key)
            && scripts.fields.get(key).is_some_and(|(kind, _)| *kind == "length")
        {
            // The input is in mm, while the script computes metres.
            out.push_str("(1000*(");
            expand_locked(set, scripts, key, expanded, stack)?;
            out.push_str(expanded.get(key)?);
            out.push_str("))");
            out.push_str(&token[word.len()..]);
        } else {
            out.push_str(token);
        }
        if out.len() > 900 {
            return None;
        }
    }
    stack.pop();
    expanded.insert(name.to_owned(), out);
    Some(())
}

fn locked_set(
    ctx: &mut Context<'_>,
    b: &mut Builder,
    entry: &Entry,
    scripts: &source::Scripts,
    vars: &Variables,
) -> BTreeMap<String, String> {
    ctx.access = Some(access::Access::default());
    ctx.lists = Some(lists::Lists::default());
    let mut set = ctx.settings(b, entry, scripts, vars);
    let access = ctx.access.take().unwrap_or_default();
    set.retain(|key, _| !access.partial && access.condition(b, key, false).is_ok_and(|s| s == "1"));
    set
}

/// Only a permanently hidden, unexposed switch may be held at the selected
/// mode. An editable mode must keep the original behaviour across branches.
pub(in crate::convert) fn probe(
    catalog: &Catalog,
    loaded: &Loaded,
    entry: &Entry,
    scripts: &source::Scripts,
    def: &Value,
    mut b: Builder,
) -> Option<Outputs> {
    let params = def["parameters"].as_array()?;
    let fields = params.iter().map(|p| Some((p["name"].as_str()?, p))).collect::<Option<BTreeMap<_, _>>>()?;
    let mut vars = b.vars.clone();
    let mut modes = BTreeMap::new();
    for p in params.iter().filter(|p| p["kind"] == "length") {
        let Some(test) = p["input"]["locked"].as_str() else { continue };
        for label in formula::names(test).ok()? {
            let Some(selector) = fields.get(label.as_str()) else { continue };
            let input = &selector["input"];
            if selector["kind"] == "integer"
                && (input["hidden"] == "1" || input["hidden"].as_f64() == Some(1.))
                && input["controls"].is_null()
                && input["valid_if"].is_null()
                && selector["formula"].is_null()
            {
                let key = label.strip_prefix("Input_")?;
                let fixed = selector["value"].as_i64()?;
                vars.insert(key.to_owned(), fixed.to_string());
                modes.insert(label, fixed);
            }
        }
    }
    b.shared.on = false;
    b.size_trial = true;
    let mut issues = Vec::new();
    let mut ctx = Context::for_part(catalog, loaded, &mut issues, entry, scripts, &b);
    vars.insert(settings::EDITING.into(), String::new());
    let set = locked_set(&mut ctx, &mut b, entry, scripts, &vars);
    let mut selected = BTreeMap::new();
    for (name, target) in SIZE {
        selected.insert(name.to_owned(), target.to_owned());
    }
    for (key, p) in &fields {
        let Some(raw) = key.strip_prefix("Input_") else { continue };
        if p["kind"] == "length"
            && p["formula"].is_null()
            && set.contains_key(raw)
            && p["input"]["valid_if"].is_null()
            && p["input"]["controls"].is_null()
            && p["input"]["role"].is_null()
        {
            selected.insert(raw.to_owned(), key.to_string());
        }
    }
    let mut outputs = BTreeMap::new();
    let mut expanded = BTreeMap::new();
    for raw in selected.keys() {
        expand_locked(&set, scripts, raw, &mut expanded, &mut Vec::new())?;
    }
    // A field with its own UI, role or constraints must not silently
    // become a formula. Private intermediates need agreement as well.
    for (raw, expression) in &expanded {
        let target = selected.get(raw).cloned().unwrap_or_else(|| format!("Input_{raw}"));
        if !selected.contains_key(raw) && fields.contains_key(target.as_str()) {
            return None;
        }
        let expr = mm(expression);
        if !bounded(&formula::parse(&expr).ok()?) {
            return None;
        }
        let mut length = false;
        for key in formula::names(&expr).ok()? {
            let field = fields.get(key.as_str())?;
            if !field["formula"].is_null() || selected.values().any(|s| *s == key) {
                return None;
            }
            match field["kind"].as_str()? {
                "angle" | "integer" | "yesno" => {}
                "length" => length = true,
                _ => return None,
            }
        }
        if !length && !target.starts_with("Input_") {
            return None;
        }
        outputs.insert(target, expr);
    }
    // A parameter edit can change the direction of an assignment even
    // when the initial values agree. Replay each named edit encountered
    // in the script with its own spelling, within the same work budget.
    let script = scripts.by_role.get("VLSC")?;
    const EDIT: &str = "glob_modpar_name";
    let lower = script.to_ascii_lowercase();
    let mut edits = BTreeSet::new();
    for (at, _) in lower.match_indices(EDIT) {
        let rhs = script[at + EDIT.len()..].trim_start().strip_prefix('=')?.trim_start();
        let (key, _) = expr::quoted(rhs)?;
        if fields.contains_key(format!("Input_{}", key.to_lowercase()).as_str()) {
            edits.insert(key);
        }
    }
    if edits.len() > 16 {
        return None;
    }
    for key in edits {
        vars.insert(settings::EDITING.into(), key.to_owned());
        let next = locked_set(&mut ctx, &mut b, entry, scripts, &vars);
        if expanded.keys().any(|key| next.get(key) != set.get(key)) {
            return None;
        }
    }
    Some(Outputs { fields: outputs, modes })
}

impl Outputs {
    pub(crate) fn agrees(&self, scripts: &source::Scripts, values: &BTreeMap<String, Value>) -> bool {
        self.modes.iter().all(|(key, n)| values.get(key).and_then(Value::as_i64) == Some(*n))
            && self.fields.iter().all(|(name, expr)| {
                let Some(raw) = SIZE.iter().find(|(_, key)| name == *key).map(|p| p.0).or_else(|| name.strip_prefix("Input_")) else {
                    return false;
                };
                let Some(&("length", expected)) = scripts.fields.get(raw) else { return false };
                formula::eval(expr, &mut |id| {
                    let v = values.get(id).ok_or_else(String::new)?;
                    v.as_f64().or_else(|| v.as_bool().map(f64::from)).ok_or_else(String::new)
                })
                .is_ok_and(|n| (n - expected).abs() < 1e-5)
            })
    }

    pub(crate) fn apply(self, def: &mut Value, placements: &mut BTreeMap<u128, BTreeMap<String, Value>>) {
        let Some(params) = def["parameters"].as_array_mut() else { return };
        for p in &mut *params {
            if let Some(key) = p["name"].as_str()
                && let Some(n) = self.modes.get(key)
            {
                let test = format!("{key}={n}");
                p["input"]["valid_if"] = json!(test);
            }
        }
        for (name, expr) in self.fields {
            let output = json!({"name":name,"kind":"length","formula":expr});
            if let Some(p) = params.iter_mut().find(|p| p["name"] == name) {
                *p = output;
                for values in placements.values_mut() {
                    values.remove(&name);
                }
            } else if !name.starts_with("Input_") {
                params.push(output);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brace(hidden: bool, tail: &str) -> (source::Scripts, Value, Option<Outputs>) {
        let part = Part {
            signature: "GSYM".into(),
            placeable: true,
            sizes_mm: [("A".into(), 720.), ("B".into(), 64.), ("ZZYZX".into(), 0.)].into(),
            ..Part::default()
        };
        let entry = Entry { path: "Brace.gsm".into(), part: Some(part), ..Entry::default() };
        let mut scripts = source::Scripts::default();
        for (name, kind, n) in [
            ("a", "length", 720.),
            ("b", "length", 64.),
            ("zzyzx", "length", 0.),
            ("span", "length", 720.),
            ("leg", "length", 32.),
            ("run", "length", 720.),
            ("tilt", "angle", 0.),
            ("method", "integer", 1.),
        ] {
            scripts.scalar(name, kind, n).unwrap();
        }
        scripts.titles.insert("method".into(), source::Title { hidden, ..Default::default() });
        scripts.by_role.insert("3DSC".into(), "roty tilt\nblock span,leg,leg".into());
        scripts.by_role.insert("2DSC".into(), "line2 0,0,run,leg".into());
        scripts.by_role.insert("VLSC".into(),format!("if method=1 then\nlock 'a','b','zzyzx','run'\nparameters a=span*cos(tilt),b=leg*2,zzyzx=span*sin(tilt),run=span*cos(tilt)\nendif\n{tail}"));
        let mut sections = crate::convert::Sections::default();
        let (result, ..) = crate::convert::read_on_worker(&Catalog::default(), &entry, Some((scripts.clone(), None)), &mut sections);
        (scripts, result.definition.unwrap(), sections.outputs)
    }

    #[test]
    fn locked_dimensions_use_the_next_interpretation_for_dependent_lengths() {
        let mut scripts = source::Scripts::default();
        for (key, n) in [("rise", 300.), ("base", 90.), ("shelf", 390.)] {
            scripts.scalar(key, "length", n).unwrap();
        }
        let mut set = BTreeMap::from([
            ("shelf".into(), "((Input_base + Input_rise)/1000)".into()),
            ("zzyzx".into(), "max(0.2,(Input_shelf/1000))".into()),
        ]);
        let expand = |set: &BTreeMap<String, String>| {
            let mut expanded = BTreeMap::new();
            expand_locked(set, &scripts, "zzyzx", &mut expanded, &mut Vec::new())?;
            let expr = mm(expanded.get("zzyzx")?);
            Some((expanded.into_keys().collect::<BTreeSet<_>>(), expr))
        };
        let (chain, expr) = expand(&set).unwrap();
        assert_eq!(chain, BTreeSet::from(["zzyzx".to_owned(), "shelf".to_owned()]));
        assert!(bounded(&formula::parse(&expr).unwrap()));
        let eval = |rise: f64| {
            formula::eval(&expr, &mut |name| match name {
                "Input_base" => Ok(90.),
                "Input_rise" => Ok(rise),
                _ => panic!("read a stale intermediate {name}"),
            })
            .unwrap()
        };
        assert_eq!(eval(45.), 200.);
        assert_eq!(eval(410.), 500.);
        set.insert("shelf".into(), "Input_shelf/1000".into());
        assert!(expand(&set).is_none());
        for text in ["Input_base / Input_rise", "1 / 0", "if(Input_base,1,sqrt(Input_rise))"] {
            assert!(!bounded(&formula::parse(text).unwrap()));
        }
    }

    #[test]
    fn locked_dimensions_follow_the_same_drivers_in_the_plan_and_model() {
        let (mut script, mut def, outputs) = brace(true, "");
        let outputs = outputs.expect("the placed mode binds the sizes");
        let mut values = BTreeMap::from([
            ("Input_method".into(), json!(1)),
            ("Input_span".into(), json!(720.)),
            ("Input_run".into(), json!(720.)),
            ("Input_leg".into(), json!(32.)),
            ("Input_tilt".into(), json!(0.)),
        ]);
        assert!(outputs.agrees(&script, &values));
        values.insert("Input_span".into(), json!(930.));
        values.insert("Input_tilt".into(), json!(90.));
        assert!(!outputs.agrees(&script, &values), "a mismatched second table must reject the binding");
        for (key, n) in [("a", 0.), ("zzyzx", 930.), ("run", 0.)] {
            script.fields.get_mut(key).unwrap().1 = n;
        }
        values.insert("Input_run".into(), json!(0.));
        assert!(outputs.agrees(&script, &values));
        let mut placements = BTreeMap::from([(1, values)]);
        outputs.apply(&mut def, &mut placements);
        assert!(!placements[&1].contains_key("Input_run"));
        let fields = def["parameters"].as_array().unwrap();
        let field = |key: &str| fields.iter().find(|p| p["name"] == key).unwrap();
        assert_eq!(field("Input_method")["input"]["valid_if"], "Input_method=1");
        let read = |name: &str, tilt: f64| {
            formula::eval(field(name)["formula"].as_str().unwrap(), &mut |id| {
                Ok(match id {
                    "Input_span" => 850.,
                    "Input_leg" => 40.,
                    "Input_tilt" => tilt,
                    _ => panic!("{id}"),
                })
            })
            .unwrap()
        };
        assert_eq!(read("Width", 0.), 850.);
        assert_eq!(read("Input_run", 0.), 850.);
        assert_eq!(read("Height", 90.), 850.);
        assert_eq!(read("Depth", 90.), 80.);
    }

    #[test]
    fn locked_dimensions_agree_with_the_placed_boolean_switch() {
        let mut scripts = source::Scripts::default();
        scripts.scalar("zzyzx", "length", 650.).unwrap();
        let outputs = Outputs {
            fields: [("Height".to_owned(), "Input_base+if(Input_raised,Input_lift,0)".to_owned())].into(),
            modes: BTreeMap::new(),
        };
        let mut values =
            BTreeMap::from([("Input_base".into(), json!(530.)), ("Input_lift".into(), json!(120.)), ("Input_raised".into(), json!(true))]);
        assert!(outputs.agrees(&scripts, &values));
        values.insert("Input_raised".into(), json!(false));
        assert!(!outputs.agrees(&scripts, &values));
        scripts.fields.get_mut("zzyzx").unwrap().1 = 530.;
        assert!(outputs.agrees(&scripts, &values));
        values.insert("Input_raised".into(), json!("false"));
        assert!(!outputs.agrees(&scripts, &values));
    }

    #[test]
    fn locked_dimensions_require_a_fixed_mode_and_the_same_assignment_on_edit() {
        assert!(brace(false, "").2.is_none());
        assert!(brace(true, "if GLOB_MODPAR_NAME='Span' then parameters a=span+0.1").2.is_none());
    }
}
