//! A FOR that writes a periodic open polyline. Each pass is an uncapped
//! extrusion, but only where joining the passes would add no extra face.
use super::*;

const OTHER: &str = "unproven periodic extrusion";

/// Keep FOR's inclusive test and repeated additions. Rounding end / step
/// down can be one pass off even when end is a multiple of the pitch.
/// A balanced search over the thresholds bounds the expression depth.
fn repetitions(b: &mut Builder, end: &str, pitch: &str, limit: usize) -> Result<(String, String)> {
    fn count(shared: &Shared, end: &str, steps: &[String], base: usize) -> Result<String> {
        let mid = steps.len() / 2;
        let Some(test) = steps.get(mid) else { return Ok(base.to_string()) };
        let low = count(shared, end, &steps[..mid], base)?;
        let high = count(shared, end, &steps[mid + 1..], base + mid + 1)?;
        shared.keep(format!("if(({test})<=({end}),{high},{low})"))
    }

    let mut at = "0".to_string();
    let mut steps = Vec::new();
    for i in 1..=limit {
        b.step()?;
        at = b.shared.keep(expr::combine(&at, "+", pitch)?)?;
        if i < limit {
            steps.push(at.clone());
        }
    }
    // Neither a negative or zero step, nor a row beyond the existing
    // vertex and pass budgets may fall back to a truncated row.
    let active = b.shared.keep(format!("if(({pitch})>(0),and(({end})>=(0),({end})<({at})),0)"))?;
    let active = match &b.guard {
        Some(guard) => b.shared.keep(format!("if({guard},{active},0)"))?,
        None => active,
    };
    Ok((active, count(&b.shared, end, &steps, 1)?))
}

fn pass(b: &Builder) -> Pass<'_> {
    Pass { shared: &b.shared, marked: marked(&b.shared, COUNTER), first: 0, steps: Default::default() }
}

/// Each x is the counter plus a fixed offset. The adjoining ends coincide
/// before any transformation. Only straight runs with no breaks qualify.
fn profile(b: &Builder, rows: &mut [String], step: &str) -> Result<BTreeSet<String>> {
    let pass = pass(b);
    let mut flags = BTreeSet::new();
    for [x, y, flag] in rows.as_chunks_mut::<3>().0 {
        let x_line = pass.line(x, 0).ok_or(OTHER)?;
        if x_line.each != "1" || pass.moving(y) || pass.moving(flag) {
            return Err(OTHER.into());
        }
        *x = x_line.rest;
        if !matches!(flag.as_str(), "0" | "1") {
            // Both statuses select the same straight geometry in skin::lines.
            if number(flag).is_ok() || cells::nearest(b, flag)? != *flag {
                return Err(OTHER.into());
            }
            flags.insert(flag.clone());
            if flags.len() > 8 {
                return Err(OTHER.into());
            }
            *flag = "0".into();
        }
    }
    let last = rows.len() - 3;
    if rows[0] != "0" || rows[last] != step || rows[1] != rows[last + 1] {
        return Err(OTHER.into());
    }
    Ok(flags)
}

impl Context<'_> {
    /// Validate one buffer and coordinate path at a time. Convert the
    /// displacement from local to model axes, just like ordinary arrays.
    fn row_path(&mut self, b: &mut Builder, scope: &mut flow::Scope<'_>, source: &str, pitch: &str) -> Result<usize> {
        let mut args = operands(b, source, &mut scope.buffer)?;
        let [count, dx, dy, dz, mask, points @ ..] = args.as_mut_slice() else { return Err(OTHER.into()) };
        let n = count.parse::<usize>().map_err(|_| OTHER)?;
        if !(2..=512).contains(&n) || points.len() != 3 * n || dx != "0" || dy != "0" || mask != "48" || pass(b).moving(dz) {
            return Err(OTHER.into());
        }
        let limit = (512 / n).min(queue::MAX_BYTES / queue::bytes(points));
        let flags = profile(b, points, pitch)?;
        let first = b.data["forms"].as_array().ok_or(OTHER)?.len();
        self.moved(b, scope.offsets.last().ok_or(OTHER)?, [dx, dy, dz], 48, points)?;
        let pass = pass(b);
        let [form] = &b.data["forms"].as_array().ok_or(OTHER)?[first..] else { return Err(OTHER.into()) };
        if form["allow_surface"] != true || form["polyhedron"].is_null() || form.get("texture_map").is_some() || pass.still(form).is_none()
        {
            return Err(OTHER.into());
        }
        let mut by = [mm(pitch), "0".into(), "0".into()];
        let mut transforms = form["transforms"].clone();
        for turn in transforms.as_array_mut().into_iter().flatten().rev() {
            by = pass.stepped(turn, by).ok_or(OTHER)?;
        }
        for flag in flags {
            let straight = b.shared.keep(format!("or(({flag})=(0),({flag})=(1))"))?;
            let visible = b.data["forms"][first]["visible"].as_str().map(str::to_owned);
            b.data["forms"][first]["visible"] = json!(flow::both(&b.shared, &visible, &Some(straight))?);
        }
        b.data["forms"][first]["repeat"] = json!([["1", by[0], by[1], by[2]]]);
        Ok(limit)
    }

    /// Only for a stopped 3D trial. Restore the original CUTPLANE stack
    /// and settings even when a later row or an inherited basis fails.
    pub(in crate::convert::gdl) fn extruded_row(
        &mut self,
        b: &mut Builder,
        scope: &mut flow::Scope<'_>,
        (var, stop, step): (&str, &str, &str),
        (body, tail): (&flow::Lines, &flow::Lines),
        (depth, line): (u8, &mut usize),
    ) -> Result<()> {
        let [shift, (_, command), ..] = tail else { return Ok(()) };
        let plain = |text: &str| !words(text).any(|w| matches!(w.to_ascii_lowercase().as_str(), "get" | "use" | "nsp"));
        let first = |text: &str| text.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
        let fixed = |text: &str| plain(text) && !words(text).any(|w| w.eq_ignore_ascii_case(var));
        if b.vars.get("nsp").is_none_or(|v| v != "0")
            || body.is_empty()
            || body.len() > 128
            || !fixed(stop)
            || !fixed(step)
            || first(&shift.1) != "addx"
            || !fixed(&shift.1)
            || first(command) != "extrude"
            || body.iter().any(|(_, code)| match first(code).as_str() {
                "put" => !plain(code),
                "if" => !fixed(code) || !code.to_ascii_lowercase().ends_with("then"),
                "else" | "endif" => code.split_whitespace().count() != 1,
                _ => true,
            })
        {
            return Ok(());
        }
        let source = command[7..].trim();
        let fields = arguments(source)?;
        let canonical = |text: &str| text.split_whitespace().collect::<String>().to_ascii_lowercase();
        if fields.len() != 6
            || canonical(fields[0]) != "nsp/3"
            || canonical(fields[5]) != "get(nsp)"
            || !fields[1..5].iter().all(|s| fixed(s))
        {
            return Ok(());
        }
        let pitch = expr::expr(b, step)?;
        let end = expr::expr(b, stop)?;
        let start = Start::of(b, scope);
        let original = *line;
        let trial = (|| {
            b.in_pass = true;
            b.vars.insert(var.to_owned(), COUNTER.into());
            if !self.block(b, scope, body, depth, line)?.runs() || !self.block(b, scope, &tail[..1], depth, line)?.runs() {
                return Err(OTHER.to_owned());
            }
            b.vars.insert("nsp".into(), scope.buffer.count(&b.shared, &b.guard)?);
            let mut limit = 64;
            self.each_way(b, scope, command, |ctx, b, scope| {
                limit = limit.min(ctx.row_path(b, scope, source, &pitch)?);
                Ok(())
            })?;
            Ok::<_, String>(limit)
        })();
        b.in_pass = false;
        *line = original;
        let [mut forms, marks] = start.back(b, scope);
        let Ok(limit) = trial else { return Ok(()) };
        if limit == 0 || forms.is_empty() || !marks.is_empty() {
            return Ok(());
        }
        let (valid, count) = repetitions(b, &end, &pitch, limit)?;
        for form in &mut forms {
            form["repeat"][0][0] = json!(count);
        }
        let size = forms.iter().map(|form| form.to_string().len()).sum::<usize>();
        if size > MAX_DEFINITION.saturating_sub(b.size) || b.loop_cases.as_mut().and_then(|cases| cases.add(valid)).is_none() {
            return Ok(());
        }
        b.size += size;
        b.data["forms"].as_array_mut().ok_or(OTHER)?.extend(forms);
        self.warn("open extrusion repeated up to the vertex limit; later commands require mapping");
        self.warn("prism edge display requires review");
        Ok(())
    }
}
