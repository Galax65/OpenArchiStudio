//! A placed part can drive every nominal dimension from other lengths.
//! Keep the script's assignments, including locked offsets read by its
//! plan, only if the entire group of placed tables agrees with them.
use super::*;
use openarchistudio_oas::formula::{self, Node};

const SIZE: [(&str, &str); 3] = [("a", "Width"), ("b", "Depth"), ("zzyzx", "Height")];

pub(crate) struct Outputs {
    fields: BTreeMap<String, String>,
    modes: BTreeMap<String, i64>,
    constants: BTreeMap<String, f64>,
}

pub(in crate::convert) fn applicable(def: &Value, scripts: &source::Scripts) -> bool {
    let Some(fields) = def["parameters"].as_array() else { return false };
    fields.len() + SIZE.len() <= MAX_INPUTS
        && fields.iter().any(|p| p["kind"] == "length")
        && fields.iter().all(|p| !SIZE.iter().any(|(_, name)| p["name"] == *name))
        && scripts.by_role.get("VLSC").is_some_and(|s| {
            let code = s.to_ascii_lowercase();
            code.contains("lock") || (code.contains("glob_modpar_name") && code.contains("zzyzx"))
        })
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

/// Keep a direct length assignment as a plain reference so the size
/// editor can forward numeric edits to the same parameter as the script.
fn output_mm(expression: &str) -> String {
    if let Some(key) = algebra::inner(expression).and_then(|s| s.strip_suffix(" / 1000"))
        && key.starts_with("Input_")
        && key.chars().all(|c| c == '_' || c.is_alphanumeric())
    {
        key.to_owned()
    } else {
        mm(expression)
    }
}

/// A hidden allowance may occur only in a nominal size, e.g. a gap
/// above a worktop. It cannot be an editable length when the object
/// has no geometry controlled by it. Keep the actual source value only
/// after ruling out script assignments and different placed values.
fn fixed_terms(
    expr: &str,
    fields: &BTreeMap<&str, &Value>,
    scripts: &source::Scripts,
    constants: &mut BTreeMap<String, f64>,
) -> Option<String> {
    let mut out = String::new();
    for token in expr.split_inclusive(|c: char| !c.is_alphanumeric() && c != '_') {
        let word = token.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '_');
        if let Some(key) = word.strip_prefix("Input_")
            && !fields.contains_key(word)
        {
            let &("length", n) = scripts.fields.get(key)? else {
                return None;
            };
            if !n.is_finite() || SIZE.iter().any(|&(raw, _)| raw == key) {
                return None;
            }
            constants.insert(key.to_owned(), n);
            out.push_str(&format!("({n})"));
            out.push_str(&token[word.len()..]);
        } else {
            out.push_str(token);
        }
        if out.len() > formula::MAX_FORMULA {
            return None;
        }
    }
    Some(out)
}

fn locked_set(
    ctx: &mut Context<'_>,
    b: &mut Builder,
    entry: &Entry,
    scripts: &source::Scripts,
    vars: &Variables,
    written: &mut BTreeSet<String>,
) -> BTreeMap<String, String> {
    ctx.access = Some(access::Access::default());
    ctx.lists = Some(lists::Lists::default());
    let mut set = ctx.assignments(b, entry, scripts, vars, 0, Some(written));
    let access = ctx.access.take().unwrap_or_default();
    set.retain(|key, _| !access.partial && access.condition(b, key, false).is_ok_and(|s| s == "1"));
    set
}

// A component may accept an edit on any of its three axes and write the
// same underlying length on each path. Keep a single control only when
// the complete script demonstrates that the conversions really are inverses.
fn proportional(expression: &str) -> Option<(String, f64)> {
    fn product(node: Node) -> Option<(Option<String>, f64)> {
        match node {
            Node::Number(n) if n > 0. => Some((None, n)),
            Node::Name(name) => Some((Some(name), 1.)),
            Node::Chain(first, rest) => {
                let (mut name, mut n) = product(*first)?;
                for (op, node) in rest {
                    let (key, x) = product(node)?;
                    match (op, key) {
                        ('*', None) => n *= x,
                        ('/', None) => n /= x,
                        ('*', Some(key)) if name.is_none() => {
                            name = Some(key);
                            n *= x;
                        }
                        _ => return None,
                    }
                }
                (n.is_finite() && n > 0.).then_some((name, n))
            }
            _ => None,
        }
    }
    let (key, scale) = product(formula::parse(&mm(expression)).ok()?)?;
    Some((key?, scale))
}

fn reciprocal(
    ctx: &mut Context<'_>,
    b: &mut Builder,
    entry: &Entry,
    scripts: &source::Scripts,
    fields: &BTreeMap<&str, &Value>,
    mut vars: Variables,
    edited: &BTreeSet<String>,
) -> Option<Outputs> {
    for (name, target) in SIZE {
        vars.insert(name.into(), format!("({target} / 1000)"));
    }
    let mut read = |key: &str| {
        vars.insert(settings::EDITING.into(), key.into());
        ctx.access = Some(access::Access::default());
        ctx.lists = Some(lists::Lists::default());
        let set = ctx.settings(b, entry, scripts, &vars);
        let access = ctx.access.take()?;
        SIZE.iter().all(|(raw, _)| access.unrestricted(b, raw)).then_some(set)
    };
    let initial = read("")?;
    let (driver, _) = proportional(initial.get("a")?)?;
    let raw = driver.strip_prefix("Input_")?;
    let field = fields.get(driver.as_str())?;
    if field["kind"] != "length" || !field["formula"].is_null() || !field["input"]["locked"].is_null() {
        return None;
    }
    let mut linked = BTreeMap::new();
    let mut scales = BTreeMap::new();
    for (name, target) in SIZE {
        let expr = initial.get(name)?;
        let (source, factor) = proportional(expr)?;
        if source != driver {
            return None;
        }
        scales.insert(name, factor);
        linked.insert(target.to_owned(), output_mm(expr));
    }
    // A direct assignment of the independent length must not alter it.
    let same = |set: &BTreeMap<String, String>| {
        set.get(raw).is_none_or(|expr| proportional(expr).is_some_and(|(key, n)| key == driver && n == 1.))
    };
    if !same(&initial) {
        return None;
    }
    for key in edited {
        if SIZE.iter().any(|(name, _)| name.eq_ignore_ascii_case(key)) {
            continue;
        }
        if fields.contains_key(format!("Input_{}", key.to_lowercase()).as_str()) {
            let changed = read(key)?;
            if !same(&changed) || SIZE.iter().any(|(name, _)| changed.get(*name) != initial.get(*name)) {
                return None;
            }
        }
    }
    for (size, axis) in SIZE {
        let key = edited.iter().find(|k| k.eq_ignore_ascii_case(size))?;
        let changed = read(key)?;
        let inverse = |name: &str, factor: f64| -> Option<()> {
            let (source, n) = proportional(changed.get(name)?)?;
            let actual = n * scales[size];
            (source == axis && (actual - factor).abs() <= 1e-10 * factor).then_some(())
        };
        inverse(raw, 1.)?;
        for (name, _) in SIZE {
            if name != size || changed.contains_key(size) {
                inverse(name, scales[name])?;
            }
        }
    }
    Some(Outputs { fields: linked, modes: BTreeMap::new(), constants: BTreeMap::new() })
}

fn edit_targets(script: &str) -> Option<BTreeSet<String>> {
    const EDIT: &str = "glob_modpar_name";
    let lower = script.to_ascii_lowercase();
    let mut edits = BTreeSet::new();
    for (at, _) in lower.match_indices(EDIT) {
        let comparison = script[at + EDIT.len()..].trim_start();
        let rhs = comparison.strip_prefix('=').or_else(|| comparison.strip_prefix("<>"))?.trim_start();
        let (key, _) = expr::quoted(rhs)?;
        if key.len() > 128 || edits.len() >= 256 {
            return None;
        }
        edits.insert(key.to_owned());
    }
    Some(edits)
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
    let mut written = BTreeSet::new();
    let set = locked_set(&mut ctx, &mut b, entry, scripts, &vars, &mut written);
    let edits = edit_targets(scripts.by_role.get("VLSC")?)?;
    if modes.is_empty()
        && SIZE.iter().all(|(name, _)| !set.contains_key(*name))
        && SIZE.iter().all(|(name, _)| edits.iter().filter(|key| key.eq_ignore_ascii_case(name)).count() == 1)
    {
        return reciprocal(&mut ctx, &mut b, entry, scripts, &fields, vars, &edits);
    }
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
    let mut constants = BTreeMap::new();
    let mut live = false;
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
        let expr = fixed_terms(&output_mm(expression), &fields, scripts, &mut constants)?;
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
        // A locked dimension can be constant, e.g. the fixed span of
        // a straight layout. Require another dimension to be driven.
        live |= length && !target.starts_with("Input_");
        outputs.insert(target, expr);
    }
    // A parameter edit can change the direction of an assignment even
    // when the initial values agree. Replay each named edit encountered
    // in the script with its own spelling, within the same work budget.
    let edits = edits.into_iter().filter(|key| fields.contains_key(format!("Input_{}", key.to_lowercase()).as_str())).collect::<Vec<_>>();
    if !live || edits.len() > 16 {
        return None;
    }
    for key in edits {
        vars.insert(settings::EDITING.into(), key);
        let next = locked_set(&mut ctx, &mut b, entry, scripts, &vars, &mut written);
        if expanded.keys().any(|key| next.get(key) != set.get(key)) {
            return None;
        }
    }
    if constants.keys().any(|key| written.contains(key)) {
        return None;
    }
    Some(Outputs { fields: outputs, modes, constants })
}

impl Outputs {
    pub(crate) fn agrees(&self, scripts: &source::Scripts, values: &BTreeMap<String, Value>) -> bool {
        self.modes.iter().all(|(key, n)| values.get(key).and_then(Value::as_i64) == Some(*n))
            && self.constants.iter().all(|(key, n)| scripts.fields.get(key) == Some(&("length", *n)))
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
    fn locked_dimensions_accept_a_common_length_only_after_all_inverse_edits() {
        let read = |reverse: &str| {
            let part = Part {
                signature: "GSYM".into(),
                placeable: true,
                sizes_mm: [("A".into(), 900.), ("B".into(), 300.), ("ZZYZX".into(), 600.)].into(),
                ..Part::default()
            };
            let entry = Entry { path: "Module.gsm".into(), part: Some(part), ..Entry::default() };
            let mut scripts = source::Scripts::default();
            for (name, value) in [("a", 900.), ("b", 300.), ("zzyzx", 600.), ("unitlen", 300.)] {
                scripts.scalar(name, "length", value).unwrap();
            }
            scripts.by_role.insert("3DSC".into(), "block unitlen*3,unitlen,unitlen*2".into());
            scripts.by_role.insert("2DSC".into(), "line2 0,0,3*unitlen,unitlen".into());
            scripts.by_role.insert(
                "VLSC".into(),
                format!(
                    r#"
if GLOB_MODPAR_NAME="A" then
    parameters unitlen=a/3,b=a/3,zzyzx=a*2/3
else
    if GLOB_MODPAR_NAME="B" then
        parameters unitlen=b,a=3*b,zzyzx=b*2
    else
        if GLOB_MODPAR_NAME="ZZYZX" then
            parameters unitlen={reverse},a=zzyzx*3/2,b=zzyzx/2
        else
            parameters a=unitlen*3,b=unitlen,zzyzx=unitlen*2
        endif
    endif
endif"#
                ),
            );
            let mut sections = crate::convert::Sections::default();
            crate::convert::read_on_worker(&Catalog::default(), &entry, Some((scripts.clone(), None)), &mut sections);
            (scripts, sections.outputs)
        };
        let (scripts, outputs) = read("zzyzx / 2");
        let outputs = outputs.unwrap();
        assert_eq!(outputs.fields["Depth"], "Input_unitlen");
        assert!(outputs.agrees(&scripts, &[("Input_unitlen".into(), json!(300.))].into()));
        assert!(read("zzyzx / 3").1.is_none());
        assert!(read("zzyzx / 3 + 0.1").1.is_none());
        assert!(read("unitlen").1.is_none());
    }

    #[test]
    fn locked_dimensions_keep_an_unexposed_allowance_only_while_it_is_constant() {
        let make = |tail: &str| {
            let part = Part {
                signature: "GSYM".into(),
                placeable: true,
                sizes_mm: [("A".into(), 510.), ("B".into(), 360.), ("ZZYZX".into(), 290.)].into(),
                ..Part::default()
            };
            let entry = Entry { path: "Riser.gsm".into(), part: Some(part), ..Entry::default() };
            let mut scripts = source::Scripts::default();
            for (name, value) in [("a", 510.), ("b", 360.), ("zzyzx", 290.), ("span", 510.), ("lift", 260.), ("gap", 30.)] {
                scripts.scalar(name, "length", value).unwrap();
            }
            scripts.by_role.insert("3DSC".into(), "block span,0.36,lift".into());
            scripts.by_role.insert("2DSC".into(), "line2 0,0,span,0".into());
            scripts.by_role.insert(
                "VLSC".into(),
                format!(
                    "lock 'a','b','zzyzx'
parameters a=span,b=0.36,zzyzx=lift+gap
{tail}"
                ),
            );
            let mut sections = crate::convert::Sections::default();
            crate::convert::read_on_worker(&Catalog::default(), &entry, Some((scripts.clone(), None)), &mut sections);
            (scripts, sections.outputs)
        };
        let (mut scripts, outputs) = make("");
        let outputs = outputs.unwrap();
        assert_eq!(outputs.fields["Width"], "Input_span");
        assert_eq!(outputs.fields["Depth"], "360");
        let fields = BTreeMap::from([("Input_span".into(), json!(510.)), ("Input_lift".into(), json!(260.))]);
        assert!(outputs.agrees(&scripts, &fields));
        scripts.fields.get_mut("gap").unwrap().1 = 50.;
        assert!(!outputs.agrees(&scripts, &fields));
        assert!(make("if GLOB_MODPAR_NAME <> 'lift' then parameters gap = 0.03").1.is_none());
        assert!(make("if GLOB_MODPAR_NAME = 'lift' then parameters gap = 0.04").1.is_none());
    }

    #[test]
    fn locked_dimensions_agree_with_the_placed_boolean_switch() {
        let mut scripts = source::Scripts::default();
        scripts.scalar("zzyzx", "length", 650.).unwrap();
        let outputs = Outputs {
            fields: [("Height".to_owned(), "Input_base+if(Input_raised,Input_lift,0)".to_owned())].into(),
            modes: BTreeMap::new(),
            constants: BTreeMap::new(),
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
