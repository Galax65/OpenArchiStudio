//! A row whose loop counts its own advances and pops them after NEXT.
use super::*;

struct Tally<'a> {
    body: &'a flow::Lines,
    axis: usize,
    step: String,
    reset: usize,
    maps: bool,
}

fn row<'a>(b: &Builder, scope: &flow::Scope<'_>, body: &'a flow::Lines, after: &flow::Lines, var: &str) -> Option<Tally<'a>> {
    let [drawing @ .., (_, advance), (_, update)] = body else { return None };
    let (axis, distance) = shift(advance)?;
    let (key, rhs) = update.split_once('=')?;
    let key = key.trim().to_ascii_lowercase();
    let (name, amount) = rhs.split_once('+')?;
    if !expr::identifier(&key)
        || !expr::identifier(var)
        || key == var
        || roles::is_global(&key)
        || !name.trim().eq_ignore_ascii_case(&key)
        || amount.trim() != "1"
        || b.vars.get(&key)?.as_str() != "0"
        || drawing.is_empty()
        || drawing.len() > 16
    {
        return None;
    }
    let reset = scope.row_end(b, after)?;
    let pop = after.get(reset)?.1.trim().to_ascii_lowercase();
    let (del, target) = pop.split_once(char::is_whitespace)?;
    let target = target.trim();
    let (count, extra) = target.split_once('+').unwrap_or((target, "0"));
    let (cleared, zero) = after.get(reset + 1)?.1.split_once('=')?;
    if del != "del" || count.trim() != key || !cleared.trim().eq_ignore_ascii_case(&key) || zero.trim() != "0" {
        return None;
    }
    let reads = |text: &str| words(text).any(|s| s.eq_ignore_ascii_case(&key) || s.eq_ignore_ascii_case(var));
    if reads(extra)
        || reads(distance)
        || !extra.chars().all(|c| c.is_ascii_alphanumeric() || c.is_whitespace() || c == '_' || c == '*')
        || expr::expr(b, extra).ok()?.as_str() != "0"
    {
        return None;
    }
    let lower = distance.to_ascii_lowercase();
    let step = pitch(b, &lower, var)?;
    if number(&step).is_ok_and(|v| v == 0.) {
        return None;
    }
    let (mut pushes, mut maps, mut blocks) = (0, false, 0);
    for (_, line) in drawing {
        if reads(line) {
            return None;
        }
        let (op, args) = line.split_once(char::is_whitespace).unwrap_or((line.as_str(), ""));
        match op.to_ascii_lowercase().as_str() {
            "block" => blocks += 1,
            "add" | "addx" | "addy" | "addz" => pushes += 1,
            "del" if pushes > 0 && args.trim() == "1" => pushes -= 1,
            "gosub" if !maps && blocks == 1 && scope.maps_row(args, &key, var) => maps = true,
            _ => {
                let (name, value) = line.split_once('=')?;
                if !expr::identifier(name.trim()) || number(value.trim()).is_err() {
                    return None;
                }
            }
        }
    }
    (pushes == 0 && blocks == 1).then_some(Tally { body: drawing, axis, step, reset, maps })
}

impl Context<'_> {
    pub(in crate::convert::gdl) fn tallied(
        &mut self,
        b: &mut Builder,
        scope: &mut flow::Scope<'_>,
        body: &flow::Lines,
        after: &flow::Lines,
        (var, last): (&str, &str),
        position: (u8, &mut usize),
    ) -> Result<Option<usize>> {
        let Some(tally) = row(b, scope, body, after, var) else { return Ok(None) };
        if !cells::integral(b, last) || !scope.faces.is_empty() {
            return Ok(None);
        }
        let start = Start::of(b, scope);
        let mut complete = true;
        // A conditional height or offset can leave several valid origins.
        // Each path must prove the same recurrence before retaining any row.
        let result = self.each_path(b, scope, |ctx, b, scope| {
            if !complete || scope.offsets.len() >= 128 {
                complete = false;
                return Ok(());
            }
            // COOR on the first pass must not reach a solid from before the loop.
            if tally.maps && scope.first_form != mapping::count(b) {
                if b.data["forms"].as_array().is_none_or(|forms| forms.iter().skip(scope.first_form).any(|f| f["void"] != true)) {
                    complete = false;
                    return Ok(());
                }
                scope.first_form = mapping::count(b);
            }
            let index = expr::combine(COUNTER, "-", "1")?;
            let Some(frame) = advance(b, scope, tally.axis, &index, &tally.step, last)? else {
                complete = false;
                return Ok(());
            };
            b.step()?;
            scope.offsets.push(frame);
            complete = ctx.array(b, scope, tally.body, (var, 1, last), (position.0, position.1), false)?;
            b.step()?;
            scope.offsets.pop();
            Ok(())
        });
        if !complete
            || result.is_err()
            || row(b, scope, body, after, var).is_none_or(|now| now.step != tally.step || now.reset != tally.reset)
        {
            start.back(b, scope);
            return result.map(|_| None);
        }
        // DEL consumed exactly the trailing shifts. Run the reset of the
        // scalar as an ordinary assignment, preserving the NEXT variable.
        Ok(Some(tally.reset + 1))
    }
}
