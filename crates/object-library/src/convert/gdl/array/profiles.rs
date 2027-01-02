//! One PUT per pass followed by one complete GET. A run belongs to the
//! profile itself, not to an array of extrusions with additional cut faces.
use super::*;

fn compact(text: &str) -> String {
    text.chars().filter(|c| !c.is_ascii_whitespace()).map(|c| c.to_ascii_lowercase()).collect()
}

/// Only a whole, empty-to-empty buffer is private to the loop. The
/// consumer's count must change by exactly one per vertex inserted.
fn consumer(body: &flow::Lines, next: &str, var: &str) -> Option<usize> {
    let [(_, line)] = body else { return None };
    let (put, args) = line.split_once(char::is_whitespace)?;
    if !put.eq_ignore_ascii_case("put")
        || !args.is_ascii()
        || words(args).any(|s| matches!(s.to_ascii_lowercase().as_str(), "get" | "use" | "nsp" | "rnd"))
        || words(next).any(|s| s.eq_ignore_ascii_case(var))
    {
        return None;
    }
    let (op, args_next) = next.split_once(char::is_whitespace)?;
    let (count, stride) = match op.to_ascii_lowercase().as_str() {
        "prism" => (0, 2),
        "prism_" => (0, 3),
        "sprism_{2}" | "cprism_{2}" => (3, 4),
        _ => return None,
    };
    let args = arguments(args).ok()?;
    if args.is_empty() || !args.len().is_multiple_of(stride) || args.iter().any(|arg| arg.contains(['[', ']'])) {
        return None;
    }
    let fields = arguments(args_next).ok()?;
    let size = compact(fields.get(count)?);
    let per = format!("nsp/{stride}");
    let add = |item: &str| item.parse::<usize>().is_ok();
    if size != per && !size.split_once('+').is_some_and(|(x, y)| (x == per && add(y)) || (y == per && add(x))) {
        return None;
    }
    let mut takes = 0;
    for (i, field) in fields.iter().enumerate() {
        if i == count {
            continue;
        }
        if compact(field) == "get(nsp)" {
            takes += 1;
        } else if words(field).any(|s| matches!(s.to_ascii_lowercase().as_str(), "get" | "use" | "nsp")) {
            return None;
        }
    }
    (takes == 1).then_some(args.len() / stride)
}

/// One revolution of the contour is built from polar points. Check the
/// actual argument pairs. An index-dependent radius or a second accumulator
/// cannot be represented by turning the same seed.
struct Sector {
    phase: String,
    angle: String,
    points: usize,
}

impl Sector {
    fn read(b: &Builder, body: &flow::Lines, var: &str) -> Option<Self> {
        let [(_, put), (_, advance)] = body else { return None };
        let (op, values) = put.split_once(char::is_whitespace)?;
        if !op.eq_ignore_ascii_case("put") || !advance.is_ascii() || !values.is_ascii() {
            return None;
        }
        let assignment = compact(advance);
        let (phase, expression) = assignment.split_once('=')?;
        if !flow::local(&b.vars, phase) || phase == var {
            return None;
        }
        let step = expression.strip_prefix(phase)?;
        if !step.starts_with(['+', '-']) || !step.bytes().all(|c| c.is_ascii_alphanumeric() || b"_+.-".contains(&c)) {
            return None;
        }
        let steady = |v: &str| words(v).all(|s| s != phase && s != var && !matches!(s, "rnd" | "nsp" | "use" | "get"));
        if !steady(step) {
            return None;
        }
        let angle = expr::expr(b, &format!("0{step}")).ok()?;
        let fields = arguments(values).ok()?;
        if fields.is_empty() || !fields.len().is_multiple_of(3) {
            return None;
        }
        for p in fields.as_chunks::<3>().0 {
            let (x, y) = (compact(p[0]), compact(p[1]));
            let (r, t) = x.strip_suffix(')')?.split_once("*cos(")?;
            let offset = t.strip_prefix(phase)?;
            if !expr::identifier(r)
                || !steady(r)
                || !steady(offset)
                || (!offset.is_empty() && !offset.starts_with(['+', '-']))
                || !offset.bytes().all(|c| c.is_ascii_alphanumeric() || b"_+.-".contains(&c))
                || y != format!("{r}*sin({t})")
                || p[2].trim().parse::<u8>().ok()? > 127
            {
                return None;
            }
        }
        Some(Self { phase: phase.into(), angle, points: fields.len() / 3 })
    }
}

/// A style prefix does not consume any points. Only skip an alternative
/// when its condition is proven constant by the ordinary script evaluator.
fn arc_consumer(b: &Builder, after: &flow::Lines, var: &str, phase: &str) -> Option<(usize, usize, usize, usize)> {
    let steady = |s: &str| {
        words(s).all(|v| {
            !v.eq_ignore_ascii_case(var)
                && !v.eq_ignore_ascii_case(phase)
                && !v.eq_ignore_ascii_case("nsp")
                && !v.eq_ignore_ascii_case("rnd")
        })
    };
    let styles = after
        .iter()
        .take_while(|(_, s)| {
            s.split_once(char::is_whitespace).is_some_and(|(op, arg)| {
                matches!(op.to_ascii_lowercase().as_str(), "pen" | "material") && steady(arg) && !arg.contains('(')
            })
        })
        .count();
    let test = &after.get(styles)?.1;
    let (at, skip) = if test.split_whitespace().next()?.eq_ignore_ascii_case("if") {
        if !steady(test) || !test.to_ascii_lowercase().ends_with("then") {
            return None;
        }
        let expression = b.shared.answered(expr::expr(b, &test[2..test.len() - 4]).ok()?);
        let known = number(&expression).ok().or_else(|| cases::settled(&b.shared, &b.guard, &expression))?;
        let (end, alt) = flow::end(&after[styles + 1..], "if").ok()?;
        let first = if known != 0. && alt.unwrap_or(end) == 1 {
            styles + 1
        } else if known == 0. && end == alt? + 2 {
            styles + alt? + 2
        } else {
            return None;
        };
        (first, styles + end + 2)
    } else {
        (styles, styles + 1)
    };
    let (op, rest) = after.get(at)?.1.split_once(char::is_whitespace)?;
    if !op.eq_ignore_ascii_case("wallniche") {
        return None;
    }
    let args = arguments(rest).ok()?;
    let tail = args.get(7..)?;
    let get = tail.iter().position(|v| compact(v) == "get(nsp)")?;
    if !get.is_multiple_of(3) || !(tail.len() - 1).is_multiple_of(3) || args[1].trim() != "1" {
        return None;
    }
    let extra = (tail.len() - 1) / 3;
    let size = compact(args[0]);
    if size != format!("nsp/3+{extra}") && size != format!("{extra}+nsp/3") && !(extra == 0 && size == "nsp/3") {
        return None;
    }
    if args.iter().enumerate().any(|(i, a)| i != 0 && i != get + 7 && (!steady(a) || a.contains(['[', ']']))) {
        return None;
    }
    Some((styles, at, skip, get / 3))
}

/// A solid followed by a rotation and a counter increment, with one
/// matching DEL after NEXT. A texture attached to this pass belongs to
/// the seed. It turns with each copy, including its original pivot.
impl Context<'_> {
    pub(in crate::convert::gdl) fn radial_row(
        &mut self,
        b: &mut Builder,
        scope: &mut flow::Scope<'_>,
        body: &flow::Lines,
        pop: &str,
        (var, last): (&str, &str),
        position: (u8, &mut usize),
    ) -> Result<bool> {
        if !(3..=32).contains(&body.len())
            || !body.iter().any(|(_, s)| s.split_once(char::is_whitespace).is_some_and(|(op, _)| op.eq_ignore_ascii_case("rotz")))
        {
            return Ok(false);
        }
        let start = Start::of(b, scope);
        let mut complete = true;
        let result = self.each_path(b, scope, |ctx, b, scope| {
            if complete {
                complete = ctx.radial_path(b, scope, body, pop, (var, last), (position.0, position.1))?;
            }
            Ok(())
        });
        if !complete || result.is_err() {
            start.back(b, scope);
            return result.map(|_| false);
        }
        Ok(true)
    }

    fn radial_path(
        &mut self,
        b: &mut Builder,
        scope: &mut flow::Scope<'_>,
        body: &flow::Lines,
        pop: &str,
        (var, last): (&str, &str),
        position: (u8, &mut usize),
    ) -> Result<bool> {
        let Some((op, key)) = pop.split_once(char::is_whitespace) else { return Ok(false) };
        let counter = compact(key);
        if !op.eq_ignore_ascii_case("del") || !flow::local(&b.vars, &counter) || counter == var {
            return Ok(false);
        }
        let Some(original) = b.vars.get(&counter).cloned() else { return Ok(false) };
        let Some(extra) = number(&original)
            .ok()
            .or_else(|| cases::settled(&b.shared, &b.guard, &original))
            .filter(|n| n.fract() == 0. && (0. ..=128.).contains(n))
        else {
            return Ok(false);
        };
        let extra = extra as usize;
        if extra >= scope.offsets.len() || scope.offsets.len() >= 128 {
            return Ok(false);
        }
        let Some((i, angle)) = body.iter().enumerate().find_map(|(i, (_, s))| {
            let (op, angle) = s.split_once(char::is_whitespace)?;
            op.eq_ignore_ascii_case("rotz").then_some((i, angle))
        }) else {
            return Ok(false);
        };
        let Some((_, update)) = body.get(i + 1) else { return Ok(false) };
        if i == 0 || compact(update) != format!("{counter}={counter}+1") || compact(angle).is_empty() {
            return Ok(false);
        }
        let mut assigned = None;
        match &body[i + 2..] {
            [] => {}
            [(_, store), (_, jump)] if jump.split_whitespace().next().is_some_and(|op| op.eq_ignore_ascii_case("gosub")) => {
                let Some((name, _)) = store.split_once('=') else { return Ok(false) };
                let name = compact(name);
                if name == var || name == counter || !flow::local(&b.vars, &name) {
                    return Ok(false);
                }
                assigned = Some(name);
            }
            _ => return Ok(false),
        }
        let Some(pitch) = pitch(b, &angle.trim().to_ascii_lowercase(), var) else { return Ok(false) };
        if body.iter().enumerate().any(|(j, (_, s))| {
            j != i + 1
                && words(s).any(|w| {
                    w.eq_ignore_ascii_case(var)
                        || w.eq_ignore_ascii_case(&counter)
                        || matches!(w.to_ascii_lowercase().as_str(), "ntr" | "rnd" | "put" | "use" | "get" | "call")
                        || j <= i && assigned.as_ref().is_some_and(|name| w.eq_ignore_ascii_case(name))
                })
        }) {
            return Ok(false);
        }
        let frame = scope.offsets.last().ok_or("coordinate stack")?;
        let mut turned = frame.clone();
        turned.model_transform("rot", &["0".into(), "0".into(), "1".into(), pitch])?;
        if turned.axes != frame.axes || turned.transforms.len() != frame.transforms.len() + 1 {
            return Ok(false);
        }
        let Some(step) = turned.transforms.pop() else { return Ok(false) };
        if turned.transforms.iter().any(|v| v["turn"]["axis"] != step["turn"]["axis"] || v["turn"]["origin"] != step["turn"]["origin"]) {
            return Ok(false);
        }
        let prior = scope.first_form;
        let first = mapping::count(b);
        if assigned.is_some() && b.data["forms"].as_array().is_some_and(|v| v.iter().skip(prior).any(|f| f["void"] != true)) {
            return Ok(false);
        }
        let mut block = body.to_vec();
        block.push((body[i].0, "del 1".into()));
        let mut seeds = BTreeMap::from([(var.to_owned(), COUNTER.to_owned()), (counter.clone(), LEFT.to_owned())]);
        if let Some(name) = &assigned {
            seeds.insert(name.clone(), COUNTER.to_owned());
        }
        scope.first_form = first;
        let result = self.pass(b, scope, &block, seeds, position);
        scope.first_form = prior;
        let Some(once) = result? else { return Ok(false) };
        let [mut forms, symbols] = once.drawn;
        if forms.len() != 1 || !symbols.is_empty() || assigned.is_some() != once.closed {
            return Ok(false);
        }
        let mut form = forms.remove(0);
        let mut formulas = Vec::new();
        super::super::super::texts(&form, &mut formulas);
        let (index, carry) = (marked(&b.shared, COUNTER), marked(&b.shared, LEFT));
        if formulas.iter().any(|x| mentions(&index, x) || mentions(&carry, x))
            || form.get("void").is_some()
            || form.get("repeat").is_some()
            || form.get("radial").is_some()
        {
            return Ok(false);
        }
        let count = b.shared.keep(format!("max(0,rounddown({last}))"))?;
        let test = expr::combine(&count, ">", "0")?;
        let mut written = None;
        for (name, value) in once.changes {
            if name == var && value.as_deref() == Some(COUNTER)
                || name == counter && value.as_deref().is_some_and(|v| algebra::together(v, -1., LEFT) == Some(1.))
            {
                continue;
            }
            if assigned.as_ref() == Some(&name) {
                let Some(value) = value else { return Ok(false) };
                if mentions(&index, &value) || mentions(&carry, &value) {
                    return Ok(false);
                }
                let settled = if let Some(old) = b.vars.get(&name) {
                    b.shared.keep(format!("if({test},{value},{old})"))?
                } else if cases::settled(&b.shared, &b.guard, &test) == Some(1.) {
                    value
                } else {
                    return Ok(false);
                };
                written = Some((name, settled));
            } else if value.as_ref() != b.vars.get(&name) {
                return Ok(false);
            }
        }
        if assigned.is_some() != written.is_some() {
            return Ok(false);
        }
        form["visible"] = json!(flow::both(&b.shared, &form["visible"].as_str().map(str::to_owned), &Some(test))?);
        form["radial"] = json!({"count":count,"step":step});
        let outer = b.guard.take();
        let added = b.push("forms", form);
        b.guard = outer;
        added?;
        if once.closed {
            scope.first_form = mapping::count(b)
        }
        scope.offsets.truncate(scope.offsets.len() - extra);
        b.vars.insert(var.to_owned(), b.shared.keep(format!("({count})+(1)"))?);
        b.vars.insert(counter, b.shared.keep(format!("({count})+({original})"))?);
        if let Some((name, value)) = written {
            b.vars.insert(name, value);
        }
        Ok(true)
    }

    pub(in crate::convert::gdl) fn profile_arc(
        &mut self,
        b: &mut Builder,
        scope: &mut flow::Scope<'_>,
        body: &flow::Lines,
        after: &flow::Lines,
        (var, last): (&str, &str),
        (depth, n): (u8, &mut usize),
    ) -> Result<Option<usize>> {
        let Some(sector) = Sector::read(b, body, var) else { return Ok(None) };
        let Some((styles, at, skip, first)) = arc_consumer(b, after, var, &sector.phase) else { return Ok(None) };
        if scope.buffer != queue::Buffer::default() || !self.straight_wall {
            return Ok(None);
        }
        let Some(prior) = b.vars.get(&sector.phase).cloned() else { return Ok(None) };
        let frame = scope.offsets.last().ok_or("coordinate stack")?;
        let Ok(sign) = frame.arc_direction() else { return Ok(None) };
        let centre = frame.profile("0", "0")?;
        let degrees = frame::scale(&sector.angle, sign);
        let count = b.shared.keep(format!("max(0,rounddown({last}))"))?;
        let start = Start::of(b, scope);
        let prefix = &after[..styles];
        let keep = *n;
        let done = self.block(b, scope, prefix, depth, n)?.runs();
        *n = keep;
        let block = [body[0].clone(), after[at].clone()];
        let once = self.pass(b, scope, &block, Default::default(), (depth, n))?;
        let Some(once) = once.filter(|x| done && x.drawn[0].len() == 1 && x.drawn[1].is_empty() && !x.closed) else {
            start.back(b, scope);
            return Ok(None);
        };
        let [mut forms, _] = once.drawn;
        let mut shape = forms.remove(0);
        let (_, fields) = after[at].1.split_once(char::is_whitespace).ok_or("missing operands")?;
        let fixed = (arguments(fields)?.len() - 8) / 3;
        if shape["cuts"] != "host"
            || shape.get("top").is_some()
            || shape["profile"].as_array().is_none_or(|v| v.len() != fixed + sector.points)
        {
            start.back(b, scope);
            return Ok(None);
        }
        shape["profile_rows"] =
            json!([{"first":first,"points":sector.points,"count":count,"step":{"turn":{"centre":centre,"degrees":degrees}}}]);
        let outer = b.guard.take();
        let added = b.push("forms", shape);
        b.guard = outer;
        added?;
        let exit = expr::combine(&prior, "+", &expr::combine(&count, "*", &sector.angle)?)?;
        b.vars.insert(sector.phase, b.shared.keep(exit)?);
        b.vars.insert(var.to_owned(), b.shared.keep(format!("({count})+(1)"))?);
        Ok(Some(skip))
    }
}

impl Pass<'_> {
    /// Recover the same affine displacement at every point of the run.
    /// No counter may remain in an output, including a cut or a material.
    fn profile_row(&self, form: &mut Value, points: usize, count: &str) -> Option<()> {
        let corners = form.get_mut("profile")?.as_array_mut()?;
        let mut step = None;
        let mut start = None;
        let mut seen = 0;
        for (i, corner) in corners.iter_mut().enumerate() {
            let [x, y] = corner.as_array_mut()?.as_mut_slice() else { return None };
            let mut by = ["0".to_owned(), "0".to_owned()];
            for (field, change) in [x, y].into_iter().zip(&mut by) {
                if field.is_number() {
                    continue;
                }
                let value = field.as_str()?;
                if self.moving(value) {
                    *change = self.line(value, 0)?.each;
                    *field = json!(self.at(value, "1")?);
                }
            }
            if by.iter().all(|v| v == "0") {
                continue;
            }
            if i != *start.get_or_insert(i) + seen || &by != step.get_or_insert_with(|| by.clone()) {
                return None;
            }
            seen += 1;
        }
        if seen != points {
            return None;
        }
        let mut formulas = Vec::new();
        super::super::super::texts(form, &mut formulas);
        if formulas.iter().any(|s| self.moving(s)) {
            return None;
        }
        form["profile_rows"] = json!([{"first":start?,"points":points,"count":count,"step":{"shift":step?}}]);
        Some(())
    }
}

impl Context<'_> {
    pub(in crate::convert::gdl) fn profile_row(
        &mut self,
        b: &mut Builder,
        scope: &mut flow::Scope<'_>,
        body: &flow::Lines,
        next: &(usize, String),
        (var, last): (&str, &str),
        position: (u8, &mut usize),
    ) -> Result<bool> {
        let Some(points) = consumer(body, &next.1, var) else { return Ok(false) };
        if scope.buffer != queue::Buffer::default() || b.vars.values.values().any(|v| words(v).any(|word| word == COUNTER || word == LEFT))
        {
            return Ok(false);
        }
        let block = [body[0].clone(), next.clone()];
        let seeds = BTreeMap::from([(var.to_owned(), COUNTER.to_owned())]);
        let Some(once) = self.pass(b, scope, &block, seeds, position)? else { return Ok(false) };
        if once.closed || once.changes.iter().any(|(name, value)| name != var && name != "nsp" && b.vars.get(name) != value.as_ref()) {
            return Ok(false);
        }
        let [mut forms, symbols] = once.drawn;
        if forms.len() != 1 || !symbols.is_empty() {
            return Ok(false);
        }
        let count = b.shared.keep(format!("max(0,rounddown({last}))"))?;
        let pass = Pass { shared: &b.shared, marked: marked(&b.shared, COUNTER), first: 1, steps: Default::default() };
        if pass.profile_row(&mut forms[0], points, &count).is_none() {
            return Ok(false);
        }
        let outer = b.guard.take();
        let added = b.push("forms", forms.remove(0));
        b.guard = outer;
        added?;
        b.vars.insert(var.to_owned(), b.shared.keep(format!("({count})+(1)"))?);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(script: &str) -> Result<Builder> {
        let (catalog, loaded, mut notes) = (Catalog::default(), Loaded::default(), Vec::new());
        let mut ctx = Context::new(&catalog, &loaded, &mut notes);
        let entry = Entry { path: "Liner.gsm".into(), part: Some(Part::default()), ..Entry::default() };
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert("3DSC".into(), script.into());
        let mut b = Builder::new();
        b.shared.on = true;
        b.size_trial = true;
        b.profile_trial = true;
        b.input("Width", "length", json!(760))?;
        b.vars.insert("a".into(), "(Width / 1000)".into());
        ctx.run(&mut b, &entry, &scripts, "3DSC", Frame::default())?;
        Ok(b)
    }

    #[test]
    fn profile_rows_turn_one_piece_and_restore_the_stack() {
        let source = "n=int(a/0.1)
            pitch=15
            added=1
            addx 0.1
            for k=1 to n
                block 0.11,0.12,0.04
                rotz pitch
                added=added+1
            next k
            del added
            block 0.08,0.09,0.03";
        let b = draw(source).unwrap();
        let data = &b.data["forms"];
        assert_eq!(data.as_array().unwrap().len(), 2);
        let turn = &data[0]["radial"]["step"]["turn"];
        assert_eq!(turn["axis"], json!([0., 0., 1.]));
        assert_eq!(turn["origin"], json!(["100", "0", "0"]));
        assert_eq!(turn["degrees"], "15");
        assert!(data[1].get("radial").is_none());
        assert!(b.used().contains("Width"));
        for bad in
            [source.replace("rotz pitch", "rotz k"), source.replace("added=added+1", "added=added+2"), source.replace("del added", "del 2")]
        {
            assert!(draw(&bad).is_err());
        }
    }

    #[test]
    fn profile_rows_turn_points_but_reject_an_index_dependent_radius() {
        let mut b = Builder::new();
        for (name, value) in [("radius", "2"), ("phase", "12"), ("delta", "18")] {
            b.vars.insert(name.into(), value.into());
        }
        let read = |raw: &str| Sector::read(&b, &[(1, raw.into()), (2, "phase=phase+delta".into())], "k");
        let points = "put radius*cos(phase),radius*sin(phase),15,radius*cos(phase+2),radius*sin(phase+2),15";
        let row = read(points).unwrap();
        assert_eq!(row.points, 2);
        assert_eq!(row.phase, "phase");
        assert_eq!(row.angle, "18");
        for bad in [
            points.replace("radius", "k"),
            points.replace("sin(phase)", "sin(phase-1)"),
            points.replace("15", "900"),
            points.replace("phase+2", "phase+k"),
        ] {
            assert!(read(&bad).is_none());
        }
    }

    #[test]
    fn profile_rows_capture_only_a_complete_affine_run_and_leave_the_counter() {
        let source = "n=int(a/0.1)-1
            for k=1 to n
                put a+0.02-k*0.1,0.3,a-k*0.1,0.20
            next k
            prism 4+nsp/2, 0.1,0,0,a,0,a,0.3,get(nsp),0,0.3
            block k/10,0.25,0.25";
        let b = draw(source).unwrap();
        let row = &b.data["forms"][0]["profile_rows"][0];
        assert_eq!(row["points"], 2);
        assert_eq!(row["first"], 3);
        assert!(b.used().contains("Width"));
        assert!(!b.read().contains(COUNTER));
        for bad in [
            source.replace("k*0.1", "k*k*0.1"),
            source.replace("0.02-k*0.1", "0.02-k*0.2"),
            source.replace("get(nsp)", "use(nsp)"),
            source.replace("nsp/2", "nsp/3"),
        ] {
            assert!(draw(&bad).is_err());
        }
    }
}
