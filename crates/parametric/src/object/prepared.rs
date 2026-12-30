//! Syntax shared by different placements of the same object. Values,
//! per-placement checks and fold budgets belong to each evaluation.

use super::{BTreeMap, Expr, HashMap, LocalKind, MAX_FORMULA, Node, ObjectDefinition, Val, Value, fold, parse};

type Slot = Option<(Box<str>, Node)>;

/// The syntax of numeric locals. Keep the source alongside each tree so
/// using it with an edited definition is always safe.
pub struct PreparedLocals {
    slots: Vec<Slot>,
    bytes: usize,
}

impl PreparedLocals {
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub(super) fn node(&self, index: usize, formula: &str) -> Option<&Node> {
        let (source, tree) = self.slots.get(index)?.as_ref()?;
        (source.as_ref() == formula).then_some(tree)
    }
}

/// Storage beyond the node itself. Parsing already bounded its depth.
fn compact(node: &mut Node) -> usize {
    let child = |n: &mut Node| size_of::<Node>() + compact(n);
    match node {
        Node::Number(_) => 0,
        Node::Name(n) => n.capacity(),
        Node::Minus(n) => child(n),
        Node::Chain(first, terms) => {
            terms.shrink_to_fit();
            child(first) + terms.capacity() * size_of::<(char, Node)>() + terms.iter_mut().map(|(_, term)| compact(term)).sum::<usize>()
        }
        Node::Op(_, a, b) => child(a) + child(b),
        Node::Call(name, args) => {
            args.shrink_to_fit();
            name.capacity() + args.capacity() * size_of::<Node>() + args.iter_mut().map(compact).sum::<usize>()
        }
    }
}

impl ObjectDefinition {
    /// Keep only ordinary scalar expressions, up to the caller's byte
    /// budget. A miss or an unparseable expression takes the usual path.
    pub fn prepare_locals(&self, budget: usize) -> Option<PreparedLocals> {
        let room = budget.checked_sub(size_of::<PreparedLocals>())?;
        if self.locals.len() > room / size_of::<Slot>() {
            return None;
        }
        let mut slots = Vec::with_capacity(self.locals.len());
        let mut left = room.checked_sub(slots.capacity().checked_mul(size_of::<Slot>())?)?;
        let mut any = false;
        for local in &self.locals {
            let item = if local.kind == LocalKind::Number
                && let Expr::Formula(text) = &local.formula
                && text.len() <= MAX_FORMULA * 4
                && !fold::called(text)
                && let Ok(mut node) = parse(text)
            {
                left = left.checked_sub(text.len() + compact(&mut node))?;
                any = true;
                Some((text.as_str().into(), node))
            } else {
                None
            };
            slots.push(item);
        }
        any.then_some(PreparedLocals { slots, bytes: budget - left })
    }

    /// As [Self::values_seeded], reusing syntax when the exact formula matches.
    pub fn values_seeded_prepared(
        &self,
        type_name: &str,
        instance: &BTreeMap<String, Value>,
        wall: f64,
        seeds: &BTreeMap<String, Val>,
        prepared: &PreparedLocals,
    ) -> Result<BTreeMap<String, Val>, String> {
        self.values_indexed(type_name, instance, wall, seeds, &self.parameters_by_name(), (&mut HashMap::new(), Some(prepared)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prepared_locals_keep_input_checks_and_skip_stale_syntax() {
        let mut f: ObjectDefinition = serde_json::from_value(json!({
            "parameters": [{"name": "Width", "instance": true, "value": 500, "input": {"id":"span","valid_if":"Half < 400"}}],
            "types": {"Only": {}},
            "locals": [
                {"name": "Half", "formula": "Width / 2"},
                {"name": "Limit", "formula": "if(Half > 300, Half, 300)"},
                {"name": "Ratio", "formula": "1 / (Half - 250)"},
                {"name": "Sum", "formula": "fold(2, 0, carry() + Limit)"},
                {"name": "Broken", "formula": "Width +"},
                {"name": "Deep", "formula": format!("{}1{}", "(".repeat(80), ")".repeat(80))}
            ]
        }))
        .unwrap();
        let prepared = f.prepare_locals(64 << 10).unwrap();
        assert!(f.prepare_locals(prepared.bytes() - 1).is_none());
        let evaluate = |f: &ObjectDefinition, width: f64| {
            let args = BTreeMap::from([("Width".to_owned(), json!(width))]);
            let current = f.values_seeded_prepared("Only", &args, 150., &BTreeMap::new(), &prepared);
            assert_eq!(current, f.values_in("Only", &args, 150.));
            current
        };
        let first = evaluate(&f, 500.).unwrap();
        assert_eq!(first["Sum"], Val::Number(600.));
        assert!(["Ratio", "Deep", "Broken"].iter().all(|n| !first.contains_key(*n)));
        assert_eq!(evaluate(&f, 700.).unwrap()["Sum"], Val::Number(700.));
        assert!(evaluate(&f, 800.).unwrap_err().contains("invalid combination"));
        f.locals[0].formula = Expr::Formula("Width / 4".into());
        assert_eq!(evaluate(&f, 700.).unwrap()["Half"], Val::Number(175.));
        f.locals[3].formula = Expr::Formula("fold(65537, 0, carry() + 1)".into());
        assert!(evaluate(&f, 500.).is_err());
    }
}
