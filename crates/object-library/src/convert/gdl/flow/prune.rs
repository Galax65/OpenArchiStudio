//! Coordinate stacks during a guarded retry of a counted 3D loop.
//! The original translation is untouched. Only the added forms will be
//! emitted under every count test used here (search::loop_extension).
use super::*;

#[derive(Clone, Default)]
struct Facts<'a> {
    known: BTreeMap<&'a str, bool>,
    selectors: BTreeMap<&'a str, f64>,
    counts: BTreeMap<&'a str, u64>,
    bounds: BTreeSet<(&'a str, &'a str, bool)>,
    levels: Vec<Level<'a>>,
}

/// One side of a comparison with a finite level. A false comparison
/// alone does not establish that the other operand is a number.
#[derive(Clone, Copy)]
struct Level<'a> {
    name: &'a str,
    shifted: Option<(&'a str, f64)>,
    value: f64,
    upper: bool,
    strict: bool,
    positive: bool,
}

impl<'a> Level<'a> {
    fn read(a: &'a str, op: &str, b: &'a str, positive: bool) -> Option<Self> {
        let (name, value, upper) = match numeric(b) {
            Some(value) => (a, value, op.starts_with('<')),
            None => (b, numeric(a)?, op.starts_with('>')),
        };
        let shifted = match algebra::sides(name) {
            Some((x, "-", c)) => numeric(c).map(|k| (x, -k)),
            Some((x, "+", c)) => numeric(c).map(|k| (x, k)),
            _ => None,
        };
        Some(Self { name, shifted, value, upper: upper == positive, strict: (op.len() == 1) == positive, positive })
    }

    fn excludes(self, other: Self) -> bool {
        if self.upper == other.upper || !(self.positive || other.positive) {
            return false;
        }
        let (level, strict) = if self.name == other.name {
            (self.value, self.strict)
        } else if let Some((base, by)) = other.shifted
            && base == self.name
        {
            // Apply the very same addition as the expression. Rounding
            // preserves order but can close a strict gap at the endpoint.
            (self.value + by, false)
        } else {
            return false;
        };
        if level == other.value {
            strict || other.strict
        } else if self.upper {
            level < other.value
        } else {
            level > other.value
        }
    }
}

impl<'a> Facts<'a> {
    /// Equality in the editor has a tolerance. Keep a comparison with a
    /// nearby noninteger open, even when the script would rule it out.
    fn admit(&mut self, text: &'a str, want: bool) -> bool {
        let Some((a, op, b)) = algebra::sides(text) else { return true };
        if !matches!(op, "=" | "<>" | "<" | ">" | "<=" | ">=") {
            return true;
        }
        if want && matches!(op, "<" | ">" | "<=" | ">=") {
            // x < y and x >= y cannot both be true. Never infer that one
            // must hold from the falsity of the other.
            let (x, y) = if matches!(op, "<" | ">=") { (a, b) } else { (b, a) };
            let strict = op.len() == 1;
            if self.bounds.contains(&(x, y, !strict)) || strict && self.bounds.contains(&(y, x, true)) {
                return false;
            }
            self.bounds.insert((x, y, strict));
        }
        if matches!(op, "<" | ">" | "<=" | ">=")
            && let Some(level) = Level::read(a, op, b, want)
        {
            if self.levels.iter().any(|&old| old.excludes(level) || level.excludes(old)) {
                return false;
            }
            if self.levels.len() < 32 {
                self.levels.push(level);
            }
        }
        for (name, level, reverse) in [(a, b, false), (b, a, true)] {
            let Some(level) = numeric(level).filter(|n| n.fract() == 0. && n.abs() <= 1e6) else { continue };
            if (op == "=" && want || op == "<>" && !want) && self.selectors.insert(name, level).is_some_and(|prior| prior != level) {
                return false;
            }
            if let Some(mask) = self.counts.get_mut(name) {
                let mut left = *mask;
                while left != 0 {
                    let bit = left.trailing_zeros();
                    left &= left - 1;
                    let count = f64::from(bit + 1);
                    let (x, y) = if reverse { (level, count) } else { (count, level) };
                    let holds = match op {
                        "=" => x == y,
                        "<>" => x != y,
                        "<" => x < y,
                        ">" => x > y,
                        "<=" => x <= y,
                        _ => x >= y,
                    };
                    if holds != want {
                        *mask &= !(1_u64 << bit);
                    }
                }
                if *mask == 0 {
                    return false;
                }
            }
        }
        true
    }

    /// Require every premise. An alternative is impossible only if every
    /// way of satisfying it contradicts the other premises. Defer those
    /// forks until the common conditions are known. Any doubt keeps a path.
    fn dead(mut self, locals: &'a [(String, String)], mut todo: Vec<(&'a str, bool)>, depth: u8, left: &mut usize) -> bool {
        let mut fork = None;
        let mut pending = Vec::new();
        while let Some((s, want)) = todo.pop() {
            if *left == 0 || todo.len() > 64 {
                return false;
            }
            *left -= 1;
            if let Some(known) = self.known.insert(s, want) {
                if known != want {
                    return true;
                }
            } else if let Some(n) = numeric(s) {
                if (n != 0.) != want {
                    return true;
                }
            } else if let Some(value) = Shared::lookup(locals, s) {
                todo.push((value, want));
            } else if let Some(part) = s.strip_prefix("not").and_then(algebra::inner) {
                todo.push((part, !want));
            } else if let Some((op @ ("and" | "or"), _)) = s.split_once('(')
                && let Some(inner) = algebra::inner(&s[op.len()..])
                && let Ok(parts) = arguments_up_to(inner, 32)
                && !parts.is_empty()
            {
                if (op == "and") == want {
                    todo.extend(parts.into_iter().map(|p| (p, want)));
                } else if fork.is_none() {
                    fork = Some((parts, want));
                } else {
                    self.known.remove(s);
                    pending.push((s, want));
                }
            } else if !self.admit(s, want) {
                return true;
            }
        }
        let Some((parts, want)) = fork else { return false };
        depth != 0
            && parts.into_iter().all(|part| {
                let mut next = pending.clone();
                next.push((part, want));
                self.clone().dead(locals, next, depth - 1, left)
            })
    }
}

/// One bit per existing coordinate path, or bit zero for a single stack.
pub(super) fn paths(b: &mut Builder, scope: &Scope<'_>, test: &str) -> Option<[u8; 2]> {
    let trial = b.loop_cases.as_mut()?;
    // A resized polygon may need four passes (two vertex counts,
    // with and without a hole). Charge every repeated comparison.
    let budget = if trial.try_contours { 1 << 21 } else { 1 << 19 };
    if scope.role != "3DSC" || trial.active.is_empty() || scope.paths.len() > 8 || trial.questions >= budget {
        return None;
    }
    let facts = Facts { counts: trial.active.iter().map(|(key, bits)| (key.as_str(), *bits)).collect(), ..Facts::default() };
    let locals = b.shared.list.borrow();
    let mut live = [0_u8; 2];
    for i in 0..scope.paths.len().max(1) {
        let path = scope.paths.get(i).map_or("1", |(guard, _)| guard.as_str());
        for (mask, want) in live.iter_mut().zip([true, false]) {
            let mut left = 384;
            let todo = vec![(path, true), (b.guard.as_deref().unwrap_or("1"), true), (test, want)];
            if !facts.clone().dead(&locals, todo, 12, &mut left) {
                *mask |= 1 << i;
            }
            trial.questions += 384 - left;
        }
    }
    (live != [0, 0]).then_some(live)
}

pub(super) fn keep(scope: &mut Scope<'_>, mut mask: u8) {
    if scope.paths.is_empty() {
        return;
    }
    scope.paths.retain(|_| {
        let keep = mask & 1 != 0;
        mask >>= 1;
        keep
    });
    scope.offsets.clone_from(&scope.paths[0].1);
    if scope.paths.len() == 1 {
        scope.paths.clear();
    }
}

/// One frame per iteration and a fixed number of frames outside it.
/// Inspect the current expression, not a variable name the script may
/// since have reassigned. Never infer the count from the stack depth.
fn counter<'a>(active: &BTreeMap<String, u64>, formula: &'a str) -> Option<(&'a str, u64, i64)> {
    if let Some(&bits) = active.get(formula) {
        return Some((formula, bits, 0));
    }
    let (a, op, b) = algebra::sides(formula)?;
    let (count, shift) = match op {
        "+" if active.contains_key(b) => (b, numeric(a)?),
        "+" => (a, numeric(b)?),
        "-" => (a, -numeric(b)?),
        _ => return None,
    };
    (shift.fract() == 0. && shift.abs() <= 65536.).then_some((count, *active.get(count)?, shift as i64))
}

/// Split DEL only by counts already required for the added geometry.
/// Test the original count, not the adjusted depth: each alternative
/// keeps its own earlier offsets, including when two depths coincide.
pub(super) fn pops<'a>(b: &mut Builder, scope: &'a Scope<'_>, argument: &str) -> Result<Option<Vec<Pop<'a>>>> {
    let Some(trial) = &b.loop_cases else { return Ok(None) };
    if scope.role != "3DSC" || trial.active.is_empty() || scope.paths.len() > 8 {
        return Ok(None);
    }
    let Ok(formula) = expr(b, argument) else { return Ok(None) };
    let Some((name, mut bits, shift)) = counter(&trial.active, &formula) else { return Ok(None) };
    let mut routes = Vec::new();
    while bits != 0 {
        let n = i64::from(bits.trailing_zeros()) + 1;
        bits &= bits - 1;
        let depth = (n + shift).max(0) as usize;
        let test = b.shared.keep(format!("({name})=({n})"))?;
        let live = paths(b, scope, &test).map_or(u8::MAX, |[on, _]| on);
        if live == 0 {
            continue;
        }
        if scope.paths.is_empty() {
            routes.push((test, &scope.offsets, depth));
        } else {
            for (i, (prior, stack)) in scope.paths.iter().enumerate() {
                if live & (1 << i) != 0 {
                    routes.push((b.shared.keep(format!("and({prior},{test})"))?, stack, depth));
                }
            }
        }
    }
    Ok((!routes.is_empty()).then_some(routes))
}

#[test]
fn loop_extension_rejects_only_proven_intersections_of_paths() {
    let locals = [("Value_1".into(), "or((Length)<(1),Side)".into()), ("Value_2".into(), "and(Value_1,not((N)=(1)))".into())];
    let dead = |test, mut fuel| {
        let facts = Facts { counts: BTreeMap::from([("N", 0b1101)]), ..Facts::default() };
        facts.dead(&locals, vec![("Value_2", true), (test, true)], 12, &mut fuel)
    };
    assert!(dead("and(not((N)=(4)),or((N)=(1),(N)=(4)))", 128));
    assert!(dead("and(not(Side),(Length)>=(1))", 128));
    assert!(dead("and((4)<=(N),not((N)=(4)))", 128));
    assert!(dead("and((Kind)=(2),or((Kind)=(1),(Kind)=(4)))", 128));
    assert!(!dead("and(not(Side),(Length)>=(1))", 2));
    assert!(!dead("or(and(not(Side),(Length)>=(1)),Other)", 128));
    assert!(!dead("and((4)<=(Other),not((N)=(4)))", 128));
    assert!(!dead("and((Length)<(1),(Length)=(1))", 128));
    assert!(!dead("and((Kind)=(2),(Kind)=(2.0000000001))", 128));
}

#[test]
fn loop_extension_orders_turns_without_inferring_exact_equality() {
    let dead = |a, b| {
        let impossible = |x, y| Facts::default().dead(&[], vec![(x, true), (y, true)], 12, &mut 128);
        assert_eq!(impossible(a, b), impossible(b, a), "{a}, {b}");
        impossible(a, b)
    };
    assert!(dead("(A)<(B)", "(A)>(B)"));
    assert!(dead("((A)-(2))<(1)", "((A)-(2))>(1)"));
    assert!(dead("(A)<=(2)", "not(((A)-(2))<(0.01))"));
    assert!(dead("((A)+(3))<=(5)", "(2.1)<(A)"));
    assert!(dead("(A)>(3)", "not((2)<(A))"));
    assert!(!dead("(A)<=(3)", "(A)>=(3)"));
    assert!(!dead("not((A)<(3))", "not((A)>(3))"));
    assert!(!dead("not((A)<(3))", "not((A)>=(3))"));
    assert!(!dead("(A)<(3)", "(A)=(3)"));
    assert!(!dead("(A)<=(2)", "not(((B)-(2))<(0.01))"));
    assert!(!dead("(A)<(1)", "((A)+(1000000000))>=(1000000001)"));
}
