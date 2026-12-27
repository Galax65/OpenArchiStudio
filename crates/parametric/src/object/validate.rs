//! What an object's own shape says about itself, as the `object` command reports it: what blocks a
//! change, and what is worth knowing without blocking it. Everything found is reported, not only
//! the first thing, and the geometry is worked out around what doesn't build rather than stopped by
//! it — an object with three faults is told about all three at once.

use super::DEFAULT_WALL;
use super::Expr;
use super::HEIGHT;
use super::Load;
use super::MAX_FORMULA;
use super::ObjectDefinition;
use super::Val;
use super::WALL;
use super::WIDTH;
use super::names;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;

/// `f`'s errors, which a change may not go ahead with, and its warnings, which don't stop it: its
/// formulas read over its own parameters, [`ObjectDefinition::check`]'s own findings (an object that builds,
/// its materials in the library, its types setting parameters it has), and what its forms' boxes
/// say about a door's or a window's opening and its wall.
pub(crate) fn problems(f: &ObjectDefinition, has_material: &dyn Fn(&str) -> bool) -> (Vec<String>, Vec<String>) {
    let mut errors = Vec::new();
    formulas(f, &mut errors);
    // A room calculation point's name is the check's to refuse too, in the same words: said once.
    if let Err(e) = f.check(has_material)
        && !errors.contains(&e)
    {
        errors.push(e);
    }
    let mut warnings = Vec::new();
    geometry(f, &mut warnings);
    // A reporting parameter no dimension is labelled with holds what it was given.
    let labels: BTreeSet<_> = f.dimensions.iter().filter_map(|d| d.label.as_deref()).collect();
    warnings.extend(
        f.parameters
            .iter()
            .filter(|p| p.reporting && !labels.contains(p.name.as_str()))
            .map(|p| format!("parameter `{}` reports no dimension: it holds its value", p.name)),
    );
    // One reported by more than one dimension (a file from before that was refused) reads the last.
    warnings.extend(f.reported_twice().into_iter().map(|(name, dims)| {
        let all: Vec<String> = dims.iter().map(|k| (k + 1).to_string()).collect();
        format!(
            "parameter `{name}` is reported by dimensions {}: it reads dimension {}, the last; a reporting parameter is one dimension's",
            all.join(", "),
            dims.last().map_or(0, |k| k + 1)
        )
    }));
    (errors, warnings)
}

/// Every formula of the object read: the ones that don't read, saying why and where they stop, the ones that say a name it
/// has no parameter of, and the ones that read words. `Wall Thickness`, the wall's own, counts as one of a door's or a
/// window's; no other object's formulas may say it.
fn formulas(f: &ObjectDefinition, out: &mut Vec<String>) {
    let declared = declarations(f);
    let mut missing = missing_parameter(f);
    check_formulas(f, out, |who, formula, fold, out| {
        match if fold { super::fold::names(formula) } else { names(formula) } {
            Err(e) => out.push(format!("{}: {e}", who())),
            Ok(found) => {
                for n in found {
                    match declared.get(n.as_str()) {
                        None if !f.built_in(&n) => out.push(format!("{}: formula `{formula}`: {}", who(), missing(&n))),
                        // A name of the project's is refused where it is worked out.
                        Some(Some(kind)) => out.push(format!(
                            "{}: formula `{formula}` reads `{n}`, which is {}: a formula reads numbers",
                            who(),
                            kind.said()
                        )),
                        _ => {}
                    }
                }
            }
        }
    });
}

/// Each declared name and, even for duplicates, the first kind whose words a formula can't read.
fn declarations(f: &ObjectDefinition) -> HashMap<&str, Option<super::Kind>> {
    let mut declared = HashMap::with_capacity(f.parameters.len() + f.locals.len());
    for p in &f.parameters {
        let words = declared.entry(p.name.as_str()).or_insert(None);
        if p.kind.text() && p.kind.entry().is_none() {
            words.get_or_insert(p.kind);
        }
    }
    for local in &f.locals {
        declared.entry(local.name.as_str()).or_insert(None);
    }
    declared
}

/// Prepare case suggestions only if there are missing names to report, once for all formulas.
fn missing_parameter(f: &ObjectDefinition) -> impl FnMut(&str) -> String + '_ {
    let mut lower = None;
    move |name| {
        let parameters = lower.get_or_insert_with(|| {
            let mut first = HashMap::with_capacity(f.parameters.len());
            for p in &f.parameters {
                first.entry(p.name.to_lowercase()).or_insert(p);
            }
            first
        });
        super::invalid_parameter(name, parameters.get(&name.to_lowercase()).copied())
    }
}

/// Each name a formula of `f` says that isn't one of its parameters: the formula, the name, and what holds it.
pub fn unknown_names(f: &ObjectDefinition) -> Vec<(String, String, String)> {
    let declared = declarations(f);
    let mut out = Vec::new();
    check_formulas(f, &mut out, |who, formula, fold, out| {
        let inputs = if fold { super::fold::names(formula) } else { names(formula) };
        for n in inputs.unwrap_or_default() {
            if !declared.contains_key(n.as_str()) && !f.built_in(&n) {
                out.push((who(), formula.to_string(), n));
            }
        }
    });
    out
}

/// What is wrong with `f`'s formulas' names, a line each, said as [`ObjectDefinition::problems`] says them.
pub(crate) fn unknown_said(f: &ObjectDefinition) -> Vec<String> {
    let mut missing = missing_parameter(f);
    unknown_names(f).into_iter().map(|(who, formula, n)| format!("{who}: formula `{formula}`: {}", missing(&n))).collect()
}

impl super::Symbol {
    /// Numeric inputs to drawing this symbol, including copies and ink.
    /// Text substitutions, line styles and patterns can also read string values.
    pub fn exprs(&self) -> impl Iterator<Item = &Expr> {
        let label = self.text.iter().flat_map(super::Label::exprs);
        let dot = self.dot.iter().flat_map(|c| c.centre.iter().chain([&c.radius]));
        self.line
            .iter()
            .flatten()
            .chain(&self.visible)
            .chain(&self.pen)
            .chain(&self.order)
            .chain(self.repeat.iter().flatten())
            .chain(self.arc.iter().flat_map(|c| c.centre.iter().chain([&c.radius, &c.from, &c.to])))
            .chain(label)
            .chain(dot)
            .chain(self.fill.iter().flat_map(super::Fill::exprs))
    }
}

/// Syntax and names depend only on the expression and this object's declarations.
/// Remember expressions with no diagnostics for this pass. Report all other
/// occurrences, formatting their locations only when needed.
fn check_formulas<'a, T>(f: &'a ObjectDefinition, out: &mut Vec<T>, mut check: impl FnMut(&dyn Fn() -> String, &str, bool, &mut Vec<T>)) {
    let mut clean = std::collections::HashSet::new();
    let mut visit = |who: &dyn Fn() -> String, formula: &'a str, fold: bool| {
        // ObjectDefinition::check reports expressions over the length limit.
        if formula.chars().count() > MAX_FORMULA || !fold && clean.contains(formula) {
            return;
        }
        let before = out.len();
        check(who, formula, fold, out);
        if !fold && out.len() == before {
            clean.insert(formula);
        }
    };
    for p in &f.parameters {
        if let Some(formula) = &p.formula {
            visit(&|| format!("parameter `{}`", p.name), formula, false);
        }
    }
    for local in &f.locals {
        let who = || format!("local `{}`", local.name);
        if let Expr::Formula(formula) = &local.formula {
            visit(&who, formula, local.kind.is_number() && local.measure.is_none() && super::fold::called(formula));
        }
        if let Some(m) = &local.measure {
            for e in [&m.bold, &m.italic] {
                if let Expr::Formula(formula) = e {
                    visit(&who, formula, false);
                }
            }
        }
    }
    let mut add = |who: &dyn Fn() -> String, e: &'a Expr| {
        if let Expr::Formula(formula) = e {
            visit(who, formula, false);
        }
    };
    for (i, form) in f.forms.iter().enumerate() {
        let exprs = form
            .sketch_exprs()
            .chain([&form.from, &form.to])
            .chain(&form.visible)
            .chain(form.appearance_exprs())
            .chain(form.texture_map.iter().flat_map(|m| m.exprs()));
        for e in exprs {
            add(&|| format!("form {}", i + 1), e);
        }
    }
    for (i, sym) in f.symbols.iter().enumerate() {
        for e in sym.exprs() {
            add(&|| format!("symbol {}", i + 1), e);
        }
    }
    for (i, point) in f.plan_points.iter().enumerate() {
        for e in point.at.iter().chain(&point.visible) {
            add(&|| format!("plan point {}", i + 1), e);
        }
    }
    for e in f.room_calculation_point.iter().flatten() {
        add(&|| "`room_calculation_point`".to_string(), e);
    }
    if let Some(e) = &f.plan_forms {
        add(&|| "`plan_forms`".to_string(), e);
    }
    for (i, c) in f.connectors.iter().enumerate() {
        let loads: &[Expr] = match &c.load_va {
            Load::One(e) => std::slice::from_ref(e),
            Load::PerPhase(v) => v,
        };
        for e in [&c.voltage, &c.power_factor].into_iter().chain(loads) {
            add(&|| format!("connector {}", i + 1), e);
        }
    }
    if let Some(d) = &f.adaptive {
        for (id, e) in d.exprs() {
            add(&|| format!("adaptive element `{id}`"), e);
        }
    }
    // A nested instance's place and the parameters it sets but its words, which name a host parameter or are words.
    for (i, inst) in f.nested_instances.iter().enumerate() {
        for e in inst.place_exprs() {
            add(&|| format!("nested instance {}", i + 1), e);
        }
        for (k, e) in f.instance_exprs(inst) {
            add(&|| format!("nested instance {}'s `{k}`", i + 1), e);
        }
    }
}

/// What the forms' boxes say, over every type: a void that reaches no solid before it (but a door's or a window's, which
/// cuts its wall), a door's or
/// a window's form wholly outside the opening it stands in, one thicker than the wall it's in, and
/// a plan with nothing drawn on it. A fault every type has is one warning naming all of them.
fn geometry(f: &ObjectDefinition, out: &mut Vec<String>) {
    if f.category.hosted() && f.symbols.is_empty() {
        out.push("its plan draws no symbols: a door's or a window's plan shows its swing or its sill, and this one shows nothing".into());
    }
    let number = |values: &BTreeMap<String, Val>, name: &str| match values.get(name) {
        Some(Val::Number(x)) => Some(*x),
        _ => None,
    };
    // Pivots that fail their check may read each other round a cycle, which the solve would follow as deep as it may (issue
    // 465: more stack than a thread has unoptimised); `ObjectDefinition::check` has said what's wrong with them, and nothing is solved.
    if f.check_pivots().is_err() {
        return;
    }
    let mut faults: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for ty in f.types.keys() {
        // A type whose formulas don't work out has `ObjectDefinition::check`'s error to say so; its geometry is beyond telling.
        let Ok(values) = f.values_in(ty, &BTreeMap::new(), DEFAULT_WALL) else {
            continue;
        };
        let shapes = f.shapes(&values);
        let wall = number(&values, WALL).unwrap_or(DEFAULT_WALL);
        for void in shapes.iter().filter(|s| s.void) {
            let cuts = f.forms.get(void.index).map(super::Form::cuts).unwrap_or_default();
            let taken = |solid: &super::Shape| {
                solid.index < void.index && f.forms.get(void.index).zip(f.forms.get(solid.index)).is_some_and(|(v, s)| v.takes(s))
            };
            let cut = cuts.forms() && shapes.iter().any(|solid| taken(solid) && void.over(solid));
            // A door's or a window's cuts its wall ([`ObjectDefinition::host_voids`]), where it reaches it, unless it cuts the forms alone.
            let host = f.category.hosted() && cuts.host();
            // A work plane-based object's cuts the face it is placed on ([`ObjectDefinition::face_voids`]), where it reaches it.
            if !cut && !(f.work_plane_based && cuts.host()) && (!host || void.max[1] <= -wall / 2.0 || void.min[1] >= wall / 2.0) {
                let what = if host { "no solid form listed before it, nor its wall" } else { "no solid form listed before it" };
                faults
                    .entry(format!("form {}: its void passes through {what}; it cuts nothing", void.index + 1))
                    .or_default()
                    .insert(ty.clone());
            }
        }
        if !f.category.hosted() {
            continue;
        }
        let (width, height) = (number(&values, WIDTH), number(&values, HEIGHT));
        for solid in shapes.iter().filter(|s| !s.void) {
            if let (Some(w), Some(h)) = (width, height)
                && w > 0.0
                && h > 0.0
                && solid.outside(w / 2.0, 0.0, h)
            {
                faults
                    .entry(format!(
                        "form {}: it lies wholly outside the opening (x {}…{} mm, z {}…{} mm)",
                        solid.index + 1,
                        whole(solid.min[0]),
                        whole(solid.max[0]),
                        whole(solid.min[2]),
                        whole(solid.max[2])
                    ))
                    .or_default()
                    .insert(ty.clone());
            }
            let across = solid.max[1] - solid.min[1];
            if across > wall + 1e-6 {
                faults
                    .entry(format!(
                        "form {}: it is {} mm thick across the wall where the wall is {} mm",
                        solid.index + 1,
                        whole(across),
                        whole(wall)
                    ))
                    .or_default()
                    .insert(ty.clone());
            }
        }
    }
    for (what, types) in faults {
        let types: Vec<String> = types.iter().map(|t| format!("`{t}`")).collect();
        out.push(format!("{what} (in type {})", types.join(", ")));
    }
}

/// A length in mm, said as whole tenths of a millimetre: a warning tells a size, not a sum of
/// floating point noise, and never `-0`.
fn whole(mm: f64) -> String {
    let mm = (mm * 10.0).round() / 10.0 + 0.0;
    format!("{mm}")
}

#[test]
fn repeated_object_formulas_keep_their_own_errors_in_order() {
    let known = Expr::Formula("2 + 3".into());
    let missing = Expr::Formula("Missing".into());
    let f = ObjectDefinition {
        room_calculation_point: Some([known.clone(), known, missing.clone()]),
        plan_forms: Some(missing),
        ..ObjectDefinition::default()
    };
    let mut places = Vec::new();
    let mut visits = 0;
    check_formulas(&f, &mut places, |who, formula, _, out| {
        visits += 1;
        if formula == "Missing" {
            out.push(who());
        }
    });
    assert_eq!(visits, 3);
    assert_eq!(places, ["`room_calculation_point`", "`plan_forms`"]);
    assert_eq!(unknown_names(&f).into_iter().map(|(who, ..)| who).collect::<Vec<_>>(), places);
    let mut errors = Vec::new();
    formulas(&f, &mut errors);
    assert_eq!(errors.len(), 2);
    for (error, who) in errors.iter().zip(places) {
        assert!(error.starts_with(&who), "{error}");
    }
}
