//! A numeric local may accumulate a scalar over a bounded sequence. Its
//! three operands are ordinary object expressions. Only the step sees
//! the counter and the old result. A fold never evaluates another fold.

use super::{MAX_COORD, MAX_FORMULA, Node, Val, evaluate_node, operands, parse};
use std::cell::Cell;
use std::collections::BTreeMap;

const PASSES: usize = 65_536;
const OPERATIONS: usize = 1 << 20;

/// Shared by every fold in a placement's evaluation, including the
/// second pass after the reporting dimensions have been measured.
pub(super) struct Budget(Cell<usize>);

impl Budget {
    pub(super) fn new() -> Self {
        Self(Cell::new(OPERATIONS))
    }
}

struct Step<'a> {
    left: &'a Budget,
    iteration: usize,
    carry: f64,
}

impl openarchistudio_oas::formula::Step for Step<'_> {
    fn charge(&self) -> Result<(), String> {
        let Some(left) = self.left.0.get().checked_sub(1) else {
            return Err(format!("fold operation limit ({OPERATIONS})"));
        };
        self.left.0.set(left);
        Ok(())
    }

    fn slot(&self, name: &str) -> Option<f64> {
        if self.iteration == 0 {
            None
        } else if name.eq_ignore_ascii_case("iteration") {
            Some(self.iteration as f64)
        } else if name.eq_ignore_ascii_case("carry") {
            Some(self.carry)
        } else {
            None
        }
    }
}

/// Reserve a call at the root of a numeric local. Parameter names such
/// as `Fold`, `Carry` and `Iteration` keep their usual meaning.
pub(super) fn called(formula: &str) -> bool {
    let text = formula.trim_start();
    text.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("fold")) && text[4..].trim_start().starts_with('(')
}

struct Fold {
    count: Node,
    seed: Node,
    step: Node,
}

impl Fold {
    fn read(formula: &str) -> Result<(Self, Vec<String>), String> {
        if formula.chars().count() > MAX_FORMULA {
            return Err(format!("fold expression exceeds {MAX_FORMULA} characters"));
        }
        let Node::Call(f, args) = parse(formula)? else { return Err("expected fold".into()) };
        if !f.eq_ignore_ascii_case("fold") {
            return Err("expected fold".into());
        }
        let [count, seed, step]: [Node; 3] = args.try_into().map_err(|_| "fold takes a count, seed and step")?;
        let mut names = Vec::new();
        operands(&count, &mut names, false)?;
        operands(&seed, &mut names, false)?;
        operands(&step, &mut names, true)?;
        Ok((Self { count, seed, step }, names))
    }
}

pub(super) fn names(formula: &str) -> Result<Vec<String>, String> {
    Fold::read(formula).map(|(_, names)| names)
}

pub(super) fn evaluate(formula: &str, values: &BTreeMap<String, Val>, left: &Budget) -> Result<Val, String> {
    let (program, _) = Fold::read(formula)?;
    let mut get = |name: &str| match values.get(name) {
        Some(Val::Number(x)) => Ok(*x),
        Some(Val::Text(_)) => Err(format!("fold needs a number for `{name}`")),
        None => Err(format!("undefined value `{name}` in fold")),
    };
    let mut frame = Step { left, iteration: 0, carry: 0. };
    let count = evaluate_node(&program.count, &mut get, Some(&frame))?;
    if count.fract() != 0. || count > PASSES as f64 {
        return Err(format!("fold count must be an integer no greater than {PASSES}"));
    }
    frame.carry = evaluate_node(&program.seed, &mut get, Some(&frame))?;
    for i in 1..=count.max(0.) as usize {
        frame.iteration = i;
        frame.carry = evaluate_node(&program.step, &mut get, Some(&frame))?;
    }
    if frame.carry.abs() > MAX_COORD {
        return Err("fold result exceeds the object coordinate limit".into());
    }
    Ok(Val::Number(frame.carry))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::{Expr, ObjectDefinition, eval};
    use serde_json::json;

    fn sample(formula: &str) -> ObjectDefinition {
        serde_json::from_value(json!({
            "category":"furniture","types":{"T":{}},
            "parameters":[{"name":"Count","kind":"integer","value":3,"instance":true}],
            "locals":[{"name":"Span","formula":formula}],
            "forms":[{"profile":[[0,0],["Span",0],["Span",60],[0,60]],"from":0,"to":40}],
            "symbols":[{"line":[[0,0],["Span",0]]}]
        }))
        .unwrap()
    }

    #[test]
    fn local_fold_drives_plan_and_body_and_survives_rename_and_storage() {
        let mut f = sample("fold(Count,0,carry()+if(iteration()<=2,100,200))");
        f.check(&|_| true).unwrap();
        assert!(f.problems(&|_| true).0.is_empty());
        f.rename_parameter("Count", "Steps");
        let reopened: ObjectDefinition = serde_json::from_value(serde_json::to_value(f).unwrap()).unwrap();
        reopened.check(&|_| true).unwrap();
        for (n, span) in [(3, 400.), (5, 800.), (3, 400.)] {
            let values = reopened.values("T", &BTreeMap::from([("Steps".into(), json!(n))])).unwrap();
            assert_eq!(values["Span"], Val::Number(span));
            let pieces = reopened.pieces(&values).unwrap();
            assert_eq!(pieces.len(), 1);
            assert_eq!(pieces[0].outline.iter().map(|p| p.0).fold(0., f64::max), span);
            assert_eq!(reopened.marks(&values).unwrap()[0].points()[1].0, span);
        }
    }

    #[test]
    fn local_fold_is_scoped_and_skips_unexecuted_arithmetic() {
        let values = BTreeMap::from([("carry".to_owned(), Val::Number(3.)), ("iteration".to_owned(), Val::Number(7.))]);
        let run = |formula| evaluate(formula, &values, &Budget::new()).unwrap();
        assert_eq!(run("FoLd(0,7,1/0)"), Val::Number(7.));
        assert_eq!(run("fold(-2,carry,1/0)"), Val::Number(3.));
        assert_eq!(run("fold(max(0,rounddown(2.9)),iteration,carry()*carry+iteration())"), Val::Number(68.));
        assert_eq!(run("fold(2,1,if(iteration()=1,2,carry()/(iteration()-1)))"), Val::Number(2.));
        assert_eq!(run("fold(65536,0,carry()+1)"), Val::Number(65_536.));
        for expr in ["iteration()", "carry()", "fold(1,0,carry()+1)"] {
            assert!(eval(expr, &mut |_| Ok(123.)).is_err());
        }
        assert_eq!(eval("carry+iteration", &mut |_| Ok(5.)).unwrap(), 10.);
    }

    #[test]
    fn local_fold_rejects_bad_scope_hidden_errors_and_nonfinite_steps() {
        for bad in [
            "fold(1,2)",
            "fold(iteration(),0,1)",
            "fold(1,carry(),1)",
            "fold(1,0,iteration(1))",
            "fold(1,0,if(0,fold(1,2,3),1))",
            "fold(0,1,unknown())",
            "fold(0,1,Missing)",
            "fold(0,1,Span)",
            "fold(65537,1,1)",
            "fold(1.5,1,1)",
            "fold(1,1,if(1/0,3,2))",
            "fold(2,1,if(iteration()=1,sqrt(-1),7))",
            "fold(1,1,min(2,exp(1000)))",
        ] {
            let err = sample(bad).check(&|_| true).unwrap_err();
            assert!(err.contains("Span"), "{bad}: {err}");
        }
        let mut f = sample("fold(1,0,carry()+1)");
        f.plan_forms = Some(f.locals[0].formula.clone());
        assert!(!f.problems(&|_| true).0.is_empty());
    }

    #[test]
    fn local_fold_reports_undefined_values_and_shares_one_operation_budget() {
        let mut f = sample("fold(Count,0,if(iteration()>3,Broken,carry()+1))");
        let mut earlier = f.locals[0].clone();
        earlier.name = "Broken".into();
        earlier.formula = Expr::Formula("1/0".into());
        f.locals.insert(0, earlier);
        f.check(&|_| true).unwrap();
        let err = f.values("T", &BTreeMap::from([("Count".into(), json!(4))])).unwrap_err();
        assert!(err.contains("Span") && err.contains("Broken"), "{err}");

        let mut f = sample("fold(65536,0,carry()+1+1+1+1+1)");
        for name in ["Second", "Third"] {
            let mut next = f.locals[0].clone();
            next.name = name.into();
            f.locals.push(next);
        }
        let err = f.values("T", &BTreeMap::new()).unwrap_err();
        assert!(err.contains("Third") && err.contains("operation limit"), "{err}");
    }
}
