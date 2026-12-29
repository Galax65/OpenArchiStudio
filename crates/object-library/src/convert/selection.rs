//! Evidence from the search for editable inputs. A value held by the final
//! drawing need never have been requested by a script, even if both views finish.
use super::*;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Site {
    role: &'static str,
    section: &'static str,
    line: usize,
    operation: &'static str,
    depth: usize,
}

impl Site {
    pub(super) fn at(role: &str, master: bool, line: usize, op: &str, depth: usize) -> Self {
        let role = match role {
            "3DSC" => "3DSC",
            "2DSC" => "2DSC",
            "VLSC" => "VLSC",
            "UISC" => "UISC",
            _ => "other",
        };
        // A token can also be a local variable, an expression or malformed
        // source. Only report instruction names from the interpreter.
        let operation = match op {
            "if" => "if",
            "for" => "for",
            "while" => "while",
            "do" => "do",
            "repeat" => "repeat",
            "gosub" => "gosub",
            "goto" => "goto",
            "call" => "call",
            "dim" => "dim",
            "put" => "put",
            "del" => "del",
            "xform" => "xform",
            "prism_" => "prism_",
            "prism" => "prism",
            "poly2" => "poly2",
            "poly2_" => "poly2_",
            "wallhole" => "wallhole",
            "wallniche" => "wallniche",
            "cutplane" => "cutplane",
            "cutend" => "cutend",
            "project2" => "project2",
            "hotspot2" => "hotspot2",
            "text2" => "text2",
            "richtext2" => "richtext2",
            "material" => "material",
            "group" => "group",
            "placegroup" => "placegroup",
            _ => "other",
        };
        Self { role, section: if master { "1DSC" } else { role }, line, operation, depth }
    }
}

#[derive(Clone)]
pub(super) struct Need {
    pub formula: String,
    pub site: Site,
}

#[derive(Default)]
struct Trials {
    attempts: usize,
    steps: usize,
    requested: BTreeMap<String, Site>,
    pending: BTreeSet<String>,
}

/// Shared by the attempts for a single placement only. Keep at most one
/// site per declared input, never a copy of a formula or a macro name.
#[derive(Clone, Default)]
pub(super) struct Evidence(Rc<RefCell<Trials>>);

impl Evidence {
    pub(super) fn attempt(&self, steps: usize) {
        let mut trials = self.0.borrow_mut();
        trials.attempts += 1;
        trials.steps = trials.steps.saturating_add(steps);
    }

    pub(super) fn stopped(&self, b: &Builder, start: usize) {
        let mut trials = self.0.borrow_mut();
        for need in b.needs.borrow().iter().skip(start) {
            let names = b.shared.reads(vec![&need.formula]);
            for name in b.inputs(|key| names.contains(key) && !trials.requested.contains_key(key)) {
                trials.requested.insert(name, need.site);
            }
        }
    }

    pub(super) fn pending(&self, inputs: impl Iterator<Item = String>) {
        self.0.borrow_mut().pending.extend(inputs);
    }

    pub(super) fn describe(&self, held: &BTreeSet<String>, issues: &mut Vec<String>) -> Option<Value> {
        if held.is_empty() {
            return None;
        }
        let report = self.report(held);
        let names: Vec<_> = held.iter().take(8).map(|name| name.trim_start_matches("Input_")).collect();
        let more = if held.len() > names.len() { ", …" } else { "" };
        issues.push(format!(
            "{} inputs kept at source values ({} requested by formulas, {} pending at search limits, {} other): {}{more}",
            held.len(),
            report["requested"],
            report["pending"],
            report["other"],
            names.join(", ")
        ));
        Some(report)
    }

    /// Partition only the final held inputs. A successful retry can release
    /// a previously requested input. A pending group in a different trial
    /// is weaker evidence than an actual request for a value.
    pub(super) fn report(&self, held: &BTreeSet<String>) -> Value {
        let trials = self.0.borrow();
        let mut grouped = BTreeMap::<Site, Vec<&str>>::new();
        let mut pending = 0;
        let mut requested = 0;
        for name in held {
            if let Some(&site) = trials.requested.get(name) {
                grouped.entry(site).or_default().push(name);
                requested += 1;
            } else if trials.pending.contains(name) {
                pending += 1;
            }
        }
        let requests: Vec<_> = grouped
            .into_iter()
            .map(|(site, inputs)| {
                json!({
                    "role":site.role, "section":site.section, "line":site.line, "operation":site.operation,
                    "macro_depth":site.depth, "inputs":inputs
                })
            })
            .collect();
        json!({
            "held":held.len(), "requested":requested, "pending":pending, "other":held.len()-requested-pending,
            "attempts":trials.attempts, "steps":trials.steps, "requests":requests
        })
    }
}
