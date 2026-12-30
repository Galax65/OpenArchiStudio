//! A master script can fill a local list of equally spaced positions
//! for a plan loop with the same bounds. Keep its origin and increment,
//! not the list at one particular placement.
use super::*;

pub(in crate::convert::gdl) struct Series {
    name: String,
    count: String,
    origin: String,
    step: String,
    reading: Option<(String, usize)>,
}

fn refers(source: &str, name: &str) -> bool {
    words(source).any(|word| word.eq_ignore_ascii_case(name))
}

/// Read only pure arithmetic and fixed tests on the entry bindings.
/// In particular no PUT/GET, transformation count or loop variable.
fn invariant(b: &Builder, source: &str, exclude: &[&str]) -> Option<String> {
    if source.len() > 900 || !source.bytes().all(|c| c.is_ascii_alphanumeric() || c.is_ascii_whitespace() || b"_().+-*/<>=#".contains(&c)) {
        return None;
    }
    for w in words(source) {
        let w = w.to_ascii_lowercase();
        if exclude.contains(&w.as_str()) || matches!(w.as_str(), "nsp" | "ntr" | "get" | "put" | "use") {
            return None;
        }
        if !matches!(w.as_str(), "and" | "or" | "not" | "pi" | "true" | "false" | "sin" | "cos" | "abs")
            && (!b.vars.contains_key(&w) || FIELDS[1..].iter().any(|tag| tagged(&b.vars, tag, &w).is_some()))
        {
            return None;
        }
    }
    expr::expr(b, source).ok()
}

fn increment(b: &Builder, mut lines: &flow::Lines, cell: &str, cursor: &str, exclude: &[&str]) -> Option<String> {
    while lines.len() > 1 {
        let ((_, head), rest) = lines.split_first()?;
        let test = head.to_ascii_lowercase();
        let test = test.strip_prefix("if")?.strip_suffix("then")?;
        let (end, alt) = flow::end(rest, "if").ok()?;
        if end + 1 != rest.len() {
            return None;
        }
        let test = invariant(b, test, exclude)?;
        let known = cases::settled(&b.shared, &b.guard, &test)?;
        lines = if known == 0. { &rest[alt? + 1..end] } else { &rest[..alt.unwrap_or(end)] };
    }
    let (left, right) = lines.first()?.1.split_once('=')?;
    let (from, step) = right.split_once('+')?;
    if !left.trim().eq_ignore_ascii_case(cursor)
        || !from.trim().eq_ignore_ascii_case(cell)
        || step.contains(['<', '>', '=', '#'])
        || words(step).any(|w| matches!(w.to_ascii_lowercase().as_str(), "and" | "or" | "not"))
    {
        return None;
    }
    invariant(b, step, exclude)
}

impl Series {
    pub(in crate::convert::gdl) fn capture(
        b: &mut Builder,
        scope: &flow::Scope<'_>,
        body: &flow::Lines,
        (var, bound, last): (&str, &str, &str),
    ) -> Result<Option<Self>> {
        let Some(((_, save), rest)) = body.split_first() else { return Ok(None) };
        let Some((cell, cursor)) = save.split_once('=') else { return Ok(None) };
        let (cell, cursor) = (cell.trim().to_ascii_lowercase(), cursor.trim().to_ascii_lowercase());
        let Some(name) = cell.strip_suffix(&format!("[{var}]")) else { return Ok(None) };
        let Some(origin) = b.vars.get(&cursor).cloned() else { return Ok(None) };
        let changing = [var, name, cursor.as_str()];
        if body.len() > 32
            || name == var
            || name == cursor
            || cursor == var
            || !flow::local_name(&b.vars, name)
            || !flow::local(&b.vars, &cursor)
            || tagged(&b.vars, "array:", name).map(String::as_str) != Some("0")
            || FIELDS.iter().any(|tag| *tag != "array:" && tagged(&b.vars, tag, name).is_some())
            || FIELDS.iter().any(|tag| {
                let head = format!("{tag}{name}[");
                b.vars.range(head.clone()..).next().is_some_and(|(key, _)| key.starts_with(&head))
            })
            || scope.parameters.iter().any(|k| changing.contains(&k.as_str()) || k.strip_prefix("array:") == Some(name))
            || !expr::identifier(bound)
            || changing.contains(&bound)
            || b.vars.get(bound).map(String::as_str) != Some(last)
            || !cells::integral(b, last)
            || cases::settled(&b.shared, &b.guard, &expr::combine(last, ">", "0")?) != Some(1.)
        {
            return Ok(None);
        }
        let Some(step) = increment(b, rest, &cell, &cursor, &changing) else { return Ok(None) };
        let end = b.shared.keep(expr::combine(&origin, "+", &expr::combine(last, "*", &step)?)?)?;
        let after = b.shared.keep(expr::combine(last, "+", "1")?)?;
        for _ in body {
            b.step()?;
        }
        b.vars.insert(cursor, end);
        b.vars.insert(var.to_owned(), after);
        Ok(Some(Self { name: name.to_owned(), origin, step, count: last.to_owned(), reading: None }))
    }

    /// The two private cells are bound only during the proved pass. Refuse
    /// any other use, including writes, forwarding and reads after NEXT.
    pub(in crate::convert::gdl) fn read(&self, b: &Builder, op: &str, code: &str, depth: Option<usize>) -> Result<Option<String>> {
        // A trailing advance creates no frame on the first pass. The
        // drawing may pop its own local frames, never the translated base.
        if let Some((_, base)) = &self.reading
            && matches!(op, "del" | "del2")
            && !code[op.len()..].trim().parse::<usize>().ok().zip(depth).is_some_and(|(n, depth)| depth >= *base && n <= depth - *base)
        {
            return Err("unbalanced plan array".into());
        }
        if !refers(code, &self.name) {
            return Ok(None);
        }
        let no = "unsupported deferred array access";
        let Some((var, _)) = self.reading.as_ref() else {
            b.need(&self.count);
            return Err(no.into());
        };
        if !b.in_pass
            || b.vars.get(var).map(String::as_str) != Some(COUNTER)
            || !matches!(op, "if" | "line2" | "rect2" | "circle2")
            || !code.is_ascii()
            || code.contains(['"', '\'', '@'])
        {
            return Err(no.into());
        }
        let code = code.to_ascii_lowercase();
        let name = &self.name;
        let needle = format!("{name}[{var}]");
        let generic = code.replace(&needle, " ");
        if refers(&generic, name) || code.matches(&needle).count() != words(&code).filter(|word| *word == name.as_str()).count() {
            return Err(no.into());
        }
        Ok(Some(code.replace(&needle, &format!("({name}[1]+({var}-1)*{name}[2])"))))
    }
}

impl Context<'_> {
    pub(in crate::convert::gdl) fn plan_series(
        &mut self,
        b: &mut Builder,
        scope: &mut flow::Scope<'_>,
        body: &flow::Lines,
        pop: &str,
        (var, bound, last): (&str, &str, &str),
        position: (u8, &mut usize),
    ) -> Result<bool> {
        let Some(series) = scope.series.as_ref() else { return Ok(false) };
        let Some(((_, shift), drawing)) = body.split_last() else { return Ok(false) };
        let Some((op, args)) = shift.split_once(char::is_whitespace) else { return Ok(false) };
        let Some((del, reset)) = pop.split_once(char::is_whitespace) else { return Ok(false) };
        if series.count != last
            || series.name == var
            || !expr::identifier(bound)
            || bound == var
            || !op.eq_ignore_ascii_case("add2")
            || !del.eq_ignore_ascii_case("del")
            || !reset.trim().eq_ignore_ascii_case(bound)
            || b.vars.get(bound).map(String::as_str) != Some(last)
            || scope.offsets.len() >= 128
            || !drawing.iter().any(|(_, line)| refers(line, &series.name))
        {
            return Ok(false);
        }
        let coords = arguments(args)?;
        let (axis, dist) = match coords.as_slice() {
            [x, "0"] => (0, *x),
            ["0", y] => (1, *y),
            _ => return Ok(false),
        };
        let Some(step) = invariant(b, dist, &[var, &series.name]) else { return Ok(false) };
        let Some(frame) = advance(b, scope, axis, &expr::combine(COUNTER, "-", "1")?, &step, last)? else { return Ok(false) };
        let start = Start::of(b, scope);
        b.step()?;
        let series = scope.series.as_mut().ok_or("missing array")?;
        let cells = [format!("{}[1]", series.name), format!("{}[2]", series.name)];
        series.reading = Some((var.to_owned(), scope.offsets.len() + 1));
        b.vars.values.insert(cells[0].clone(), series.origin.clone());
        b.vars.values.insert(cells[1].clone(), series.step.clone());
        scope.offsets.push(frame);
        let result = self.array(b, scope, drawing, (var, 1, last), position, false);
        scope.series.as_mut().ok_or("missing array")?.reading = None;
        for key in cells {
            b.vars.values.remove(&key);
        }
        if !matches!(result, Ok(true))
            || b.vars.get(bound).map(String::as_str) != Some(last)
            || invariant(b, dist, &[var]).as_ref() != Some(&step)
        {
            start.back(b, scope);
            b.need(last);
            return result.map(|_| false);
        }
        b.step()?;
        scope.offsets.pop();
        Ok(true)
    }
}

#[test]
fn plan_series_recomputes_spacing_shifts_and_exit_values() {
    use openarchistudio_oas::formula::eval;
    let draw = |master: &str, plan: &str| -> Result<Builder> {
        let (catalog, loaded, mut issues) = (Catalog::default(), Loaded::default(), Vec::new());
        let mut ctx = Context::new(&catalog, &loaded, &mut issues);
        let entry = Entry { path: "Screen.gsm".into(), part: Some(Part::default()), ..Entry::default() };
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert("1DSC".into(), master.into());
        scripts.by_role.insert("2DSC".into(), plan.into());
        let mut b = Builder::new();
        b.shared.on = true;
        b.input("Width", "length", json!(610))?;
        b.vars.insert("a".into(), "(Width / 1000)".into());
        ctx.run(&mut b, &entry, &scripts, "2DSC", Frame::default())?;
        Ok(b)
    };
    let master = "n=max(2,int(a/0.1))
        pitch=a/(n-1)
        here=0.07
        angle=0
        dim marks[]
        for j=1 to n
            marks[j]=here
            if angle=90 then
                here=marks[j]+0.01
            else
                if angle=0 then
                    here=marks[j]+pitch*cos(angle)
                else
                    here=marks[j]+pitch
                endif
            endif
        next j";
    let plan = "add2 0.02,0
        for k=1 to n
            line2 marks[k],0,marks[k],0.04
            add2 0,0.015
        next k
        del n
        del 1
        line2 0,0,here,k/1000";
    let b = draw(master, plan).unwrap();
    let symbols = b.data["symbols"].as_array().unwrap();
    assert_eq!(symbols.len(), 2);
    let row = &symbols[0]["repeat"][0];
    for (width, count) in [(610., 6.), (940., 9.)] {
        let mut values = BTreeMap::from([("Width".to_owned(), width)]);
        for (name, formula) in b.shared.list.borrow().iter() {
            if let Ok(value) = eval(formula, &mut |k| values.get(k).copied().ok_or_else(String::new)) {
                values.insert(name.clone(), value);
            }
        }
        let value = |x: &Value| eval(x.as_str().unwrap(), &mut |k| values.get(k).copied().ok_or_else(String::new)).unwrap();
        assert_eq!(value(&row[0]), count);
        let step = width / (count - 1.);
        assert!((value(&row[1]) - step).abs() < 1e-7);
        assert!((value(&row[2]) - 15.).abs() < 1e-7);
        assert!((value(&symbols[0]["line"][0][0]) - 90.).abs() < 1e-7);
        assert!(value(&symbols[1]["line"][0][0]).abs() < 1e-7);
        assert!((value(&symbols[1]["line"][1][0]) - (70. + step * count)).abs() < 1e-7);
        assert!((value(&symbols[1]["line"][1][1]) - (count + 1.)).abs() < 1e-7);
    }
    for bad in [
        plan.replace("marks[k]", "marks[k+1]"),
        plan.replace("del n", "del n-1"),
        plan.replace("to n", "to n-1"),
        plan.replace("0,0.015", "0,k/100"),
        plan.replace("line2 marks", "del 1\nadd2 0,0\nline2 marks"),
        format!("{plan}\nline2 marks[1],0,1,1"),
        format!("{plan}\nmarks[1]=0"),
    ] {
        assert!(draw(master, &bad).is_err(), "{bad}");
    }
    for invalid in ["pitch*j", "pitch > 0", "marks[j-1]"] {
        assert!(draw(&master.replace("pitch*cos(angle)", invalid), plan).is_err());
    }
}
