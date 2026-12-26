//! A material, a line style or a fill pattern the inputs choose: a [`Local`](super::Local) that comes to one instead of to a
//! number. Its formula is `if(test, one, other)`, each of the two a parameter of that kind, a choice worked out before it,
//! another `if` or 0 for none of its own. It names none itself, so renaming one or bringing an object into a project leaves
//! it alone.

use super::Expr;
use super::Kind;
use super::Node;
use super::Val;
use super::parse;
use super::worked;
use std::collections::BTreeMap;
use std::collections::HashMap;

const FORM: &str =
    "what the inputs choose is said by `if(test, one, other)`, each of the two a parameter of its kind, another choice or 0 for none";

/// The name `e` comes to for these inputs; empty for none.
pub(super) fn entry<'a>(
    e: &'a Expr,
    values: &BTreeMap<String, Val>,
    read: &mut HashMap<&'a str, Result<Node, String>>,
) -> Result<String, String> {
    let formula = match e {
        Expr::Number(0.) => return Ok(String::new()),
        Expr::Number(_) => return Err(FORM.into()),
        Expr::Formula(formula) => formula.as_str(),
    };
    let mut node = match read.entry(formula).or_insert_with(|| parse(formula)) {
        Ok(node) => &*node,
        Err(why) => return Err(why.clone()),
    };
    let number = |name: &str| match values.get(name) {
        Some(Val::Number(x)) => Ok(*x),
        _ => Err(format!("`{name}` isn't a number")),
    };
    loop {
        node = match node {
            Node::Number(0.) => return Ok(String::new()),
            Node::Name(name) => {
                return match values.get(name) {
                    Some(Val::Text(entry)) => Ok(entry.clone()),
                    _ => Err(format!("`{name}` isn't what may be chosen here")),
                };
            }
            Node::Call(f, args) if f.eq_ignore_ascii_case("if") => match args.as_slice() {
                [test, one, other] => {
                    let holds = worked(formula, test, &mut |name| number(name))? != 0.;
                    if holds { one } else { other }
                }
                _ => return Err(FORM.into()),
            },
            _ => return Err(FORM.into()),
        }
    }
}

/// Whether `e` can choose what a parameter of `kind` holds: `known` says which names are one's.
pub(super) fn check(e: &Expr, kind: Kind, known: &dyn Fn(&str) -> bool) -> Result<(), String> {
    fn arms(node: &Node, kind: Kind, known: &dyn Fn(&str) -> bool) -> Result<(), String> {
        match node {
            Node::Number(0.) => Ok(()),
            Node::Name(name) if known(name) => Ok(()),
            Node::Name(name) => {
                Err(format!("`{name}` isn't a parameter that holds {} or a choice of one worked out before it", kind.said()))
            }
            Node::Call(f, args) if f.eq_ignore_ascii_case("if") && args.len() == 3 => {
                args[1..].iter().try_for_each(|arm| arms(arm, kind, known))
            }
            _ => Err(FORM.into()),
        }
    }
    match e {
        Expr::Number(0.) => Ok(()),
        Expr::Number(_) => Err(FORM.into()),
        Expr::Formula(formula) => arms(&parse(formula)?, kind, known),
    }
}
