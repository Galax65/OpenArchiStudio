//! The parameter buffer: what PUT leaves for GET. An input may choose how many values are left, as an outline with or without a
//! bevel, and then each count they come to is kept apart until it is read.
use super::flow::{guard, negated};
use super::*;
use std::collections::VecDeque;

/// The most counts of values kept apart.
const WAYS: usize = 8;

#[derive(Clone, Default, PartialEq)]
pub(super) struct Buffer {
    now: VecDeque<String>,
    /// Where the inputs decide: the values, each under its test. One of the tests always holds.
    ways: Vec<(String, VecDeque<String>)>,
}

impl std::ops::Deref for Buffer {
    type Target = VecDeque<String>;

    fn deref(&self) -> &Self::Target {
        &self.now
    }
}

impl std::ops::DerefMut for Buffer {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.now
    }
}

impl Buffer {
    /// How many values are left, as a formula.
    pub(super) fn count(&self, shared: &Shared) -> Result<String> {
        let mut ways = self.ways.iter().rev();
        let Some((_, last)) = ways.next() else { return Ok(self.now.len().to_string()) };
        ways.try_fold(last.len().to_string(), |rest, (test, own)| shared.keep(format!("if({test},{},{rest})", own.len())))
    }

    /// What is left after either arm of `test`.
    pub(super) fn join(shared: &Shared, test: &str, yes: Self, no: Self) -> Result<Self> {
        let either = |test: &str, yes: VecDeque<String>, no: VecDeque<String>| -> Result<VecDeque<String>> {
            yes.into_iter().zip(no).map(|(a, b)| if a == b { Ok(a) } else { shared.keep(format!("if({test},{a},{b})")) }).collect()
        };
        if yes.ways.is_empty() && no.ways.is_empty() && yes.now.len() == no.now.len() {
            return Ok(Self { now: either(test, yes.now, no.now)?, ways: Vec::new() });
        }
        let mut ways: Vec<(String, VecDeque<String>)> = Vec::new();
        for (test, arm) in [(test.to_owned(), yes), (negated(test), no)] {
            let inner = if arm.ways.is_empty() { vec![(test.clone(), arm.now)] } else { arm.ways };
            for (own, values) in inner {
                let both = if own == test { own } else { shared.keep(format!("and({test},{own})"))? };
                match ways.iter().position(|(_, known)| known.len() == values.len()) {
                    Some(i) => {
                        let (known, before) = std::mem::take(&mut ways[i]);
                        ways[i] = (shared.keep(format!("or({both},{known})"))?, either(&both, values, before)?);
                    }
                    None => ways.push((both, values)),
                }
            }
        }
        match ways.len() {
            1 => Ok(Self { now: ways.remove(0).1, ways }),
            2..=WAYS => Ok(Self { now: VecDeque::new(), ways }),
            _ => Err("conditional buffer limit".into()),
        }
    }
}

/// Whether a statement puts values in the buffer or takes them out.
fn uses(code: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '~' | '.');
    code.split(|c| !word(c)).any(|name| ["put", "get", "use"].iter().any(|known| name.eq_ignore_ascii_case(known)))
}

impl Context<'_> {
    /// Run a statement for each count of values the buffer may hold, then join what each left.
    pub(super) fn each_way<'a>(
        &mut self,
        b: &mut Builder,
        scope: &mut flow::Scope<'a>,
        code: &str,
        mut run: impl FnMut(&mut Self, &mut Builder, &mut flow::Scope<'a>) -> Result<()>,
    ) -> Result<()> {
        if scope.buffer.ways.is_empty() || !uses(code) {
            return self.each_path(b, scope, run);
        }
        let parent = b.guard.clone();
        let mut ways = std::mem::take(&mut scope.buffer.ways);
        // The tests round this statement may rule some of them out.
        ways.retain(|(test, _)| cases::settled(&b.shared, &parent, test) != Some(0.));
        let only = ways.len() == 1;
        let before = scope.place(b);
        let (mut changes, mut left) = (Vec::new(), Vec::new());
        for (test, values) in ways {
            b.vars.open_branch();
            b.guard = guard(&b.shared, &parent, &test)?;
            b.vars.insert("nsp".into(), values.len().to_string());
            scope.buffer.now = values;
            self.each_path(b, scope, &mut run).inspect_err(|_| {
                // With the inputs held another count may be the one there is.
                if !only {
                    b.choose(&test);
                }
            })?;
            if !only && scope.place(b) != before {
                b.choose(&test);
                return Err("conditional state change".into());
            }
            changes.push((test.clone(), b.vars.finish_branch()?));
            left.push((test, std::mem::take(&mut scope.buffer.now)));
        }
        b.guard = parent;
        let (_, mut joined) = changes.pop().ok_or("parameter buffer")?;
        for (test, own) in changes.into_iter().rev() {
            b.vars.open_branch();
            b.vars.join_branches(&b.shared, &test, own, joined).inspect_err(|_| b.choose(&test))?;
            joined = b.vars.finish_branch()?;
        }
        b.vars.apply(joined);
        let (_, last) = left.pop().ok_or("parameter buffer")?;
        let mut rest = Buffer { now: last, ways: Vec::new() };
        for (test, values) in left.into_iter().rev() {
            rest = Buffer::join(&b.shared, &test, Buffer { now: values, ways: Vec::new() }, rest)?;
        }
        scope.buffer = rest;
        Ok(())
    }
}
