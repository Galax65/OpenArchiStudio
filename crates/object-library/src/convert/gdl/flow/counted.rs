//! Read FOR headers once per script. Resolve their operands in each
//! invocation, never in the definition cache. The normal control-flow
//! interpreter and the deferred scalar operation use the same header.
use super::*;

pub(in crate::convert::gdl) struct Header {
    pub variable: String,
    pub start: String,
    pub stop: String,
    pub step: String,
}

impl Header {
    pub fn parse(line: &str) -> Result<Self> {
        let header = line[3..].to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
        let (variable, bounds) = header.split_once('=').ok_or("FOR assignment")?;
        let (start, stop) = bounds.split_once(" to ").ok_or("FOR range")?;
        let (stop, step) = stop.split_once(" step ").unwrap_or((stop, "1"));
        Ok(Self { variable: variable.trim().into(), start: start.trim().into(), stop: stop.trim().into(), step: step.trim().into() })
    }
}

struct Update<'a> {
    target: &'a str,
    yes: &'a str,
    branch: Option<(&'a str, Option<&'a str>)>,
}

fn assignment(line: &str) -> Option<(&str, &str)> {
    let (left, right) = line.split_once('=')?;
    let name = left.trim();
    expr::identifier(name).then_some((name, right.trim()))
}

impl<'a> Update<'a> {
    fn parse(body: &'a Lines) -> Option<Self> {
        match body {
            [(_, line)] => {
                let (target, yes) = assignment(line)?;
                Some(Self { target, yes, branch: None })
            }
            [(_, head), (_, line), rest @ ..] if op(head) == "if" => {
                let header = head[2..].trim();
                let pos = header.len().checked_sub(4)?;
                if !header.get(pos..)?.eq_ignore_ascii_case("then") {
                    return None;
                }
                let (target, yes) = assignment(line)?;
                let no = match rest {
                    [(_, end)] if end.eq_ignore_ascii_case("endif") => None,
                    [(_, alt), (_, other), (_, end)] if alt.eq_ignore_ascii_case("else") && end.eq_ignore_ascii_case("endif") => {
                        let (name, no) = assignment(other)?;
                        if !target.eq_ignore_ascii_case(name) {
                            return None;
                        }
                        Some(no)
                    }
                    _ => return None,
                };
                Some(Self { target, yes, branch: Some((header[..pos].trim(), no)) })
            }
            _ => None,
        }
    }
}

pub(in crate::convert::gdl) fn local_name(vars: &Variables, name: &str) -> bool {
    expr::identifier(name)
        && !vars.known.contains(name)
        && !matches!(name, "a" | "b" | "zzyzx" | "ntr" | "nsp" | "pi" | "true" | "false")
        && !["glob_", "wall_", "wido_", "symb_", "ac_", "roof_", "slab_", "shell_"].iter().any(|prefix| name.starts_with(prefix))
}

pub(in crate::convert::gdl) fn local(vars: &Variables, name: &str) -> bool {
    local_name(vars, name) && FIELDS[1..].iter().all(|prefix| tagged(vars, prefix, name).is_none())
}

/// A single scalar slot and a counter have local scope in the step.
/// Reuse the expression parser on isolated bindings. No helper local
/// containing a slot can escape into the surrounding program.
fn scalar(b: &Builder, source: &str, counter: &str, index: &str, target: &str) -> Option<String> {
    if source.len() > 900 || !source.bytes().all(|c| c.is_ascii_alphanumeric() || c.is_ascii_whitespace() || b"_().+-*/<>=#".contains(&c)) {
        return None;
    }
    let mut tmp = Builder::new();
    for token in words(source) {
        let name = token.to_ascii_lowercase();
        let value = match name.as_str() {
            "and" | "or" | "not" | "pi" | "true" | "false" => continue,
            "nsp" | "ntr" | "get" | "put" | "use" => return None,
            key if key == counter => index.to_owned(),
            key if key == target => "carry()".to_owned(),
            key => {
                if !expr::identifier(key) || FIELDS[1..].iter().any(|prefix| tagged(&b.vars, prefix, key).is_some()) {
                    return None;
                }
                b.vars.get(key)?.clone()
            }
        };
        tmp.vars.insert(name, value);
    }
    let result = expr(&tmp, source).ok()?;
    (tmp.unset.borrow().is_empty() && tmp.shared.list.borrow().is_empty()).then_some(result)
}

/// FOR visits both endpoints when the stride lands on the end. NEXT
/// leaves the counter at the first failing value, even on an empty
/// range. Restrict this shortcut to exact integer additions.
struct Range {
    count: String,
    index: String,
    after: String,
}

impl Range {
    fn new(b: &Builder, (start, last, step): (&str, &str, f64)) -> Option<Self> {
        if step == 0. || step.fract() != 0. || step.abs() > i32::MAX as f64 || !cells::integral(b, start) {
            return None;
        }
        let unit = numeric(start) == Some(1.) && step == 1.;
        let count = if unit { format!("max(0,rounddown({last}))") } else { format!("max(0,rounddown((({last})-({start}))/({step}))+1)") };
        let index = if unit { "iteration()".to_owned() } else { format!("(({start})+(iteration()-1)*({step}))") };
        let after = limited(format!("({start})+({count})*({step})")).ok()?;
        Some(Self { count, index, after })
    }
}

/// During list collection a PARAMETERS assignment takes effect only on
/// the next interpretation. A local table destined for that assignment
/// need not be materialised. Never read its original cells or dimensions
/// after that point, even on another branch or in a subroutine.
#[derive(Default)]
pub(super) struct Outputs(BTreeSet<String>);

impl Outputs {
    pub(super) fn check(&self, source: &str) -> Result<()> {
        if !self.0.is_empty() && words(source).any(|word| self.0.contains(&word.to_lowercase())) {
            return Err("read of deferred parameter array".into());
        }
        Ok(())
    }

    /// Only a whole, named array passed directly to PARAMETERS is a sink.
    /// Repeat declarations and ordinary writes can keep running, but do
    /// not make old cells readable. Check both the indices and the RHS.
    pub(super) fn export(&self, op: &str, code: &str) -> Result<bool> {
        if self.0.is_empty() {
            return Ok(false);
        }
        if op == "parameters"
            && let Some((target, value)) = assignment(&code[op.len()..])
            && self.0.contains(&value.to_lowercase())
            && !self.0.contains(&target.to_lowercase())
        {
            return Ok(true);
        }
        let statement = if op == "dim" { &code[op.len()..] } else { code };
        if let Some((name, indices)) = statement.split_once('[')
            && self.0.contains(&name.trim().to_lowercase())
            && (op == "dim" || indices.split_once('=').is_some_and(|(left, _)| left.trim_end().ends_with(']')))
        {
            self.check(indices)?;
        } else {
            self.check(code)?;
        }
        Ok(false)
    }
}

/// A positive row, optionally shifted past a preceding set of rows.
/// Check the shift even though the table itself will not be expanded.
fn row(b: &Builder, source: &str, counter: &str) -> Option<()> {
    if source.trim().eq_ignore_ascii_case(counter) {
        return Some(());
    }
    let (index, shift) = source.split_once('+')?;
    let (op, args) = shift.trim().strip_suffix(')')?.split_once('(')?;
    let (zero, count) = args.split_once(',')?;
    if !index.trim().eq_ignore_ascii_case(counter)
        || !op.trim().eq_ignore_ascii_case("max")
        || zero.trim() != "0"
        || words(count).any(|word| word.eq_ignore_ascii_case(counter))
    {
        return None;
    }
    let count = scalar(b, count.trim(), "", "", "")?;
    cells::integral(b, &count).then_some(())
}

fn table(b: &Builder, scope: &Scope<'_>, body: &Lines, counter: &str, bound: &str) -> Option<String> {
    if !local(&b.vars, counter) || body.len() > 32 {
        return None;
    }
    let name = body.first()?.1.split_once('[')?.0.trim().to_ascii_lowercase();
    if name == counter
        // An early return can mark a previously deferred local as
        // assigned. Only a table already guarded against all reads may
        // be written again without proving a fresh local name.
        || !local_name(&b.vars, &name) && !scope.outputs.0.contains(&name)
        || tagged(&b.vars, "array:", &name)?.as_str() != "0,0"
        || scope.parameters.iter().any(|k| k == counter || k == &name || k.strip_prefix("array:") == Some(name.as_str()))
        || words(bound).any(|word| word.eq_ignore_ascii_case(counter) || word.eq_ignore_ascii_case(&name))
    {
        return None;
    }
    for (_, line) in body {
        let (target, rhs) = line.split_once('=')?;
        let (own, indices) = target.trim().strip_suffix(']')?.split_once('[')?;
        scope.outputs.check(indices).ok()?;
        scope.outputs.check(rhs).ok()?;
        let (index, column) = indices.split_once("][")?;
        if !own.trim().eq_ignore_ascii_case(&name) || !(1..=65536).contains(&column.trim().parse::<usize>().ok()?) {
            return None;
        }
        row(b, index, counter)?;
        scalar(b, rhs.trim(), counter, "iteration()", "")?;
    }
    Some(name)
}

pub(super) fn output(b: &mut Builder, scope: &mut Scope<'_>, body: &Lines, counter: &str, bound: &str, last: &str) -> Result<bool> {
    let fixed = numeric(last);
    if fixed.is_some() && scope.outputs.0.is_empty() {
        return Ok(false);
    }
    let Some(name) = table(b, scope, body, counter, bound) else { return Ok(false) };
    let after = if let Some(stop) = fixed {
        if !scope.outputs.0.contains(&name) {
            return Ok(false);
        }
        (stop.floor().max(0.) + 1.).to_string()
    } else {
        let Some(range) = Range::new(b, ("1", last, 1.)) else { return Ok(false) };
        range.after
    };
    for _ in body {
        b.step()?;
    }
    scope.outputs.0.insert(name);
    b.vars.insert(counter.to_owned(), after);
    Ok(true)
}

/// Lower only a proven pure recurrence. The normal interpreter keeps
/// control over assignments affecting the range and over side effects.
fn lower(
    b: &Builder,
    body: &Lines,
    parameters: &[String],
    counter: &str,
    bound: &str,
    range: (&str, &str, f64),
) -> Option<(String, String, String)> {
    if !local(&b.vars, counter) || !b.shared.on || b.guard.is_some() || !b.shared.answers.is_empty() || b.in_pass {
        return None;
    }
    let update = Update::parse(body)?;
    let target = update.target.to_ascii_lowercase();
    if target == counter
        || parameters.iter().any(|name| name == counter || name == &target)
        || !local(&b.vars, &target)
        || words(bound).any(|s| s.eq_ignore_ascii_case(counter) || s.eq_ignore_ascii_case(&target))
    {
        return None;
    }
    let seed = b.vars.get(&target)?;
    let Range { count, index, after } = Range::new(b, range)?;
    let read = |s| scalar(b, s, counter, &index, &target);
    let yes = read(update.yes)?;
    let step = if let Some((test, no)) = update.branch {
        let condition = read(test)?;
        let other = match no {
            Some(s) => read(s)?,
            None => "carry()".into(),
        };
        format!("if({condition},{yes},{other})")
    } else {
        yes
    };
    if !step.contains("carry()") {
        return None;
    }
    let formula = limited(format!("fold({count},{seed},{step})")).ok()?;
    Some((target, formula, after))
}

pub(super) fn accumulate(
    b: &mut Builder,
    body: &Lines,
    parameters: &[String],
    counter: &str,
    bound: &str,
    range: (&str, &str, f64),
) -> Result<bool> {
    let Some((target, formula, after)) = lower(b, body, parameters, counter, bound, range) else { return Ok(false) };
    for _ in body {
        b.step()?;
    }
    let value = b.shared.named(formula, 0)?;
    b.vars.insert(target, value);
    b.vars.insert(counter.to_owned(), after);
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(code: &str) -> (Entry<'static>, source::Scripts, Builder) {
        let entry = Entry { path: "Panel.gsm".into(), part: Some(Part::default()), ..Entry::default() };
        let mut scripts = source::Scripts::default();
        scripts.scalar("panes", "integer", 3.).unwrap();
        scripts.by_role.insert("VLSC".into(), code.into());
        let mut b = Builder::new();
        b.shared.on = true;
        b.input("Input_panes", "integer", json!(3)).unwrap();
        b.vars.insert("panes".into(), "Input_panes".into());
        (entry, scripts, b)
    }

    fn ranges(code: &str) -> (BTreeMap<String, lists::List>, Builder) {
        let (entry, scripts, mut b) = panel(code);
        let (lists, _) = lists::told(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, lists::Mode::Values);
        (lists, b)
    }

    #[test]
    fn parameter_tables_reused_after_a_branch_still_block_all_reads() {
        let (entry, _, mut b) = panel("");
        let mut scope = Scope::new(&entry, "VLSC", Frame::default());
        let body = vec![(1, "stops[j][1]=j*0.1".to_owned())];
        b.vars.insert("array:stops".into(), "0,0".into());
        let assign = |b: &mut Builder, scope: &mut Scope<'_>| output(b, scope, &body, "j", "panes", "Input_panes").unwrap();
        b.vars.known.insert("stops".into());
        assert!(!assign(&mut b, &mut scope));
        b.vars.known.remove("stops");
        assert!(assign(&mut b, &mut scope));
        b.vars.known.insert("stops".into());
        assert!(assign(&mut b, &mut scope));
        assert!(scope.outputs.check("stops[1][1]").is_err());
        assert!(scope.outputs.check("vardim1(stops)").is_err());
        scope.parameters.push("stops".into());
        assert!(!assign(&mut b, &mut scope));
    }

    #[test]
    fn parameter_tables_continue_to_the_next_range_and_keep_the_loop_counter() {
        let (lists, b) = ranges(
            "values 'panes' range [1,]\ngosub 'prepare'\nvalues 'lights' range [2,]\nend\n\
             'prepare':\ndim points[][]\npoints[1][1] = -1\n\
             for j=1 to panes\npoints[j][1]=j*0.2\npoints[j][2]=0\nnext j\n\
             parameters guides=points\nreturn",
        );
        assert_eq!(lists["lights"].range, Some([Some(2.), None]));
        assert_eq!(b.vars["j"], "(1)+(max(0,rounddown(Input_panes)))*(1)");
    }

    #[test]
    fn parameter_tables_admit_a_second_run_with_a_proven_row_offset() {
        let (lists, _) = ranges(
            "dim marks[][]\nfor j=1 to max(0, panes-1)\n\
             marks[j][1] = j*0.5/panes\nmarks[j+max(0,panes-1)][1] = j*1.5/panes\nnext j\n\
             parameters stops = marks\nvalues 'lights' range[1,]",
        );
        assert_eq!(lists["lights"].range, Some([Some(1.), None]));
        for target in ["j-1", "j+max(0,panes/2)", "j+max(0,j-1)"] {
            let (lists, _) = ranges(&format!("dim marks[][]\nfor j=1 to panes\nmarks[{target}][1]=j\nnext j\nvalues 'lights' range[1,]"));
            assert!(!lists.contains_key("lights"), "{target}");
        }
    }

    #[test]
    fn parameter_tables_do_not_expose_stale_cells_dimensions_or_mixed_assignments() {
        let fill = "dim marks[][]\nmarks[1][1]=1\nfor j=1 to panes\nmarks[j][1]=j\nnext j";
        for use_table in [
            "p=marks[1][1]",
            "p=vardim1(MARKS)",
            "other=marks",
            "parameters saved=marks, p=4",
            "parameters saved=marks[1][1]",
            "marks[1][1]=marks[1][1]+2",
            "gosub 'read'",
        ] {
            let (lists, _) =
                ranges(&format!("{fill}\nvalues 'width' 1,2\n{use_table}\nvalues 'depth' 3,4\nend\n'read':\np=marks[1][1]\nreturn"));
            assert!(lists.contains_key("width"), "{use_table}");
            assert!(!lists.contains_key("depth"), "{use_table}");
        }
        let (lists, _) = ranges(&format!("repeat\n{fill}\nuntil marks[1][1]=1\nvalues 'depth' 3,4"));
        assert!(!lists.contains_key("depth"));
    }

    #[test]
    fn parameter_tables_leave_model_settings_and_side_effects_to_the_interpreter() {
        let (entry, scripts, mut b) = panel("dim marks[][]\nfor j=1 to panes\nmarks[j][1]=j\nnext j\nparameters size=7");
        let (catalog, loaded, mut issues) = (Catalog::default(), Loaded::default(), Vec::new());
        let mut ctx = Context::new(&catalog, &loaded, &mut issues);
        let vars = b.vars.clone();
        assert!(!ctx.settings(&mut b, &entry, &scripts, &vars).contains_key("size"));
        let (lists, _) = ranges("dim marks[][]\nfor j=1 to panes\nmarks[j][1]=j\np=p+1\nnext j\nvalues 'depth' 3,4");
        assert!(!lists.contains_key("depth"));
    }
}
