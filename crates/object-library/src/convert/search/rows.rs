//! A fixed opening can draw a row one piece at a time. Its parameter
//! script may turn that row into one array with a live count and pitch.
//! Compare the actual copies at the placed settings, in drawing order.
use super::{Builder, Found, host};
use crate::Part;
use openarchistudio_oas::formula::eval;
use serde_json::Value;
use std::collections::BTreeMap;

struct At(BTreeMap<String, f64>);

impl At {
    fn placement(part: &Part, found: &Found) -> Option<Self> {
        let b = &found.builder;
        let mut at = Self(BTreeMap::new());
        for field in b.data["parameters"].as_array()? {
            let value = &field["value"];
            if let Some(value) = value.as_f64().or_else(|| value.as_bool().map(f64::from)) {
                at.0.insert(field["name"].as_str()?.into(), value);
            }
        }
        let [(_, thickness), (_, reveal)] = host::told(part);
        at.0.insert("Wall Thickness".into(), thickness);
        at.0.insert(host::REVEAL.into(), reveal);
        let face = at.eval(&host::face(part, &found.attempt.depth))?;
        at.0.insert(host::FACE.into(), face);
        // Locals are topologically ordered. Leave an unavailable result
        // absent. A guard may skip it, but a live read will fail the proof.
        for (name, formula) in b.shared.list.borrow().iter() {
            if let Some(x) = at.eval(formula) {
                at.0.insert(name.clone(), x);
            }
        }
        Some(at)
    }

    fn eval(&self, formula: &str) -> Option<f64> {
        eval(formula, &mut |key| self.0.get(key).copied().ok_or_else(String::new)).ok()
    }

    fn number(&self, value: &Value) -> Option<f64> {
        value.as_f64().or_else(|| self.eval(value.as_str()?))
    }

    fn visible(&self, form: &Value) -> Option<bool> {
        match form.get("visible") {
            Some(test) => Some(self.number(test)? != 0.),
            None => Some(true),
        }
    }
}

struct Compare<'a> {
    old: At,
    new: At,
    drafts: [&'a Builder; 2],
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

impl Compare<'_> {
    fn same_bindings(&self, text: &str) -> bool {
        let [a, b] = self.drafts;
        !text.contains(['[', ']'])
            && (!text.contains("Wall Thickness") || self.old.0.get("Wall Thickness") == self.new.0.get("Wall Thickness"))
            && crate::convert::words(text).all(|key| {
                self.old.0.get(key) == self.new.0.get(key)
                    && a.named.get(key) == b.named.get(key)
                    && a.lettering.inputs.get(key) == b.lettering.inputs.get(key)
            })
    }

    /// A named attribute such as a line style is not a number. The same
    /// selector may receive different local names in the two drawings.
    fn same_attribute(&self, x: &str, y: &str) -> bool {
        let [a, b] = self.drafts;
        let (Some(left), Some(right)) = (a.shared.formula(x), b.shared.formula(y)) else { return false };
        if left != right || left.contains("Value_") {
            return false;
        }
        crate::convert::words(&left).any(|key| a.named.contains_key(key)) && self.same_bindings(&left)
    }

    fn shifted(&self, a: &Value, b: &Value, by: f64) -> bool {
        self.old.number(a).zip(self.new.number(b)).is_some_and(|(x, y)| (x - (y + by)).abs() < 1e-6)
    }

    fn point(&self, a: &Value, b: &Value, by: &[f64]) -> bool {
        items(a).len() == by.len() && items(b).len() == by.len() && by.iter().enumerate().all(|(i, &d)| self.shifted(&a[i], &b[i], d))
    }

    fn same(&self, a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len() && a.iter().all(|(key, v)| b.get(key).is_some_and(|w| self.same(v, w)))
            }
            (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(v, w)| self.same(v, w)),
            // Local names belong to separate drafts, even if they look alike.
            (Value::String(x), Value::String(y)) if x == y && !x.contains("Value_") => self.same_bindings(x),
            (Value::String(x), Value::String(y)) if self.same_attribute(x, y) => true,
            _ if a.is_string() || a.is_number() => self.shifted(a, b, 0.),
            _ => a == b,
        }
    }

    fn same_solid(&self, x: &Value, y: &Value) -> bool {
        if x.get("allow_surface").is_none() && y["allow_surface"] == true {
            // A variable extrusion can become a surface at zero thickness.
            // This flag has no effect on a solid at the placed settings.
            let Some((lo, hi)) = self.old.number(&x["from"]).zip(self.old.number(&x["to"])) else { return false };
            if (hi - lo).abs() <= 1e-6 {
                return false;
            }
            let mut old = x.clone();
            old["allow_surface"] = Value::Bool(true);
            self.same(&old, y)
        } else {
            self.same(x, y)
        }
    }

    /// A moving intersection may add copies belonging only to other
    /// size intervals. Require all active marks in their original order.
    /// The two drafts need not use the same local names for their guards.
    fn ordered(&self, before: &Value, after: &Value, compare: fn(&Self, &Value, &Value) -> bool) -> bool {
        fn active(at: &At, symbols: &Value) -> Option<Vec<Value>> {
            let mut take = Vec::new();
            for symbol in symbols.as_array()? {
                if at.visible(symbol)? {
                    let mut visible = symbol.clone();
                    visible.as_object_mut()?.remove("visible");
                    take.push(visible);
                }
            }
            Some(take)
        }
        let (Some(a), Some(b)) = (active(&self.old, before), active(&self.new, after)) else { return false };
        a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| compare(self, a, b))
    }

    /// A translated shape has the same axes and angles, with every pivot
    /// translated with it. For a texture, the move places the map's origin.
    /// Earlier steps in that frame (stored last) do not move at all.
    fn transforms(&self, a: &Value, b: &Value, by: &[f64; 3], mut texture: bool) -> bool {
        let (a, b) = (items(a), items(b));
        if a.len() != b.len() {
            return false;
        }
        let mut local = false;
        for (x, y) in a.iter().zip(b) {
            if texture && x.get("move").is_some() {
                if !self.point(&x["move"], &y["move"], by) {
                    return false;
                }
                texture = false;
                local = true;
            } else if local || x.get("move").is_some() {
                if !self.same(x, y) {
                    return false;
                }
            } else {
                let (op, amount) = if x.get("turn").is_some() { ("turn", "degrees") } else { ("scale", "by") };
                let (x, y) = (&x[op], &y[op]);
                if x["axis"] != y["axis"] || !self.same(&x[amount], &y[amount]) || !self.point(&x["origin"], &y["origin"], by) {
                    return false;
                }
            }
        }
        !texture
    }

    fn texture(&self, a: &Value, b: &Value, by: &[f64; 3]) -> bool {
        let (Some(a), Some(b)) = (a.as_object(), b.as_object()) else { return false };
        a.len() == b.len()
            && a.contains_key("transforms")
            && a.iter().all(|(key, v)| {
                b.get(key).is_some_and(|w| if key == "transforms" { self.transforms(v, w, by, true) } else { self.same(v, w) })
            })
    }

    fn form(&self, old: &Value, new: &Value, offset: Option<[f64; 3]>) -> bool {
        let (Some(a), Some(b)) = (old.as_object(), new.as_object()) else { return false };
        if self.old.visible(old).zip(self.new.visible(new)).is_none_or(|(x, y)| x != y) {
            return false;
        }
        let count = |v: &serde_json::Map<String, Value>| v.keys().filter(|k| !matches!(k.as_str(), "visible" | "repeat")).count();
        if count(a) != count(b) {
            return false;
        }
        a.iter().all(|(key, v)| {
            if key == "visible" {
                return true;
            }
            let Some(w) = b.get(key) else { return false };
            let Some(by) = offset else { return self.same(v, w) };
            let [u, v_axis, normal] = match old["plane"].as_str() {
                Some("xy") => [0, 1, 2],
                Some("xz") => [0, 2, 1],
                Some("yz") => [1, 2, 0],
                _ => return false,
            };
            match key.as_str() {
                "profile" => {
                    items(v).len() >= 3
                        && items(v).len() == items(w).len()
                        && items(v).iter().zip(items(w)).all(|(p, q)| self.point(p, q, &[by[u], by[v_axis]]))
                }
                "from" | "to" => self.shifted(v, w, by[normal]),
                "transforms" => self.transforms(v, w, &by, false),
                "texture_map" => self.texture(v, w, &by),
                "material" => self.same(v, w),
                "plane" | "allow_surface" | "group" => v == w,
                _ => false,
            }
        })
    }

    fn covers(&self, old: &[Value], new: &[Value]) -> Option<()> {
        let mut prior = old.iter().peekable();
        for form in new {
            if let Some(rows) = form.get("repeat") {
                let [row] = items(rows) else { return None };
                let [n, x, y, z] = items(row) else { return None };
                let n = self.new.number(n)?;
                let step = [self.new.number(x)?, self.new.number(y)?, self.new.number(z)?];
                if !(1. ..=256.).contains(&n) || n.fract() != 0. || step.iter().all(|v| v.abs() < 1e-8) || form.get("profile").is_none() {
                    return None;
                }
                for i in 0..n as usize {
                    let by = step.map(|v| v * i as f64);
                    self.form(prior.next()?, form, Some(by)).then_some(())?;
                }
            } else if prior.peek().is_some_and(|piece| self.form(piece, form, None)) {
                prior.next();
            } else {
                // A fixed comparison may have selected just one of two
                // branches. No extra active form or cut is acceptable.
                if form.get("void").is_some() || self.new.visible(form)? {
                    return None;
                }
            }
        }
        prior.next().is_none().then_some(())
    }
}

/// A new profile can expose new, inactive alternatives. Compare the
/// complete sequence of visible solids, cuts and marks at the placement.
pub(super) fn same_rows(part: &Part, before: &Found, after: &Found) -> bool {
    let (a, b) = (&before.builder.data, &after.builder.data);
    let (Some(old), Some(new)) = (At::placement(part, before), At::placement(part, after)) else { return false };
    let check = Compare { old, new, drafts: [&before.builder, &after.builder] };
    check.ordered(&a["forms"], &b["forms"], Compare::same_solid)
        && check.ordered(&a["symbols"], &b["symbols"], Compare::same)
        && check.same(&a["plan_forms"], &b["plan_forms"])
}

pub(super) fn same_geometry(part: &Part, before: &Found, after: &Found) -> bool {
    let (Some(old), Some(new)) = (At::placement(part, before), At::placement(part, after)) else { return false };
    let check = Compare { old, new, drafts: [&before.builder, &after.builder] };
    let (a, b) = (&before.builder.data, &after.builder.data);
    let (left, right) = (items(&a["forms"]), items(&b["forms"]));
    left.len() == right.len()
        && left.iter().zip(right).all(|(x, y)| check.same_solid(x, y))
        && check.same(&a["symbols"], &b["symbols"])
        && check.same(&a["plan_forms"], &b["plan_forms"])
}

pub(super) fn equivalent(part: &Part, before: &Found, after: &Found) -> bool {
    let (a, b) = (&before.builder.data, &after.builder.data);
    let (old, new) = (items(&a["forms"]), items(&b["forms"]));
    let ordered = after.builder.ordered_plan;
    if old.iter().any(|f| f.get("repeat").is_some())
        || !ordered
            && (old.len() <= new.len()
                || new.iter().all(|f| f.get("repeat").is_none())
                || items(&a["symbols"]).len() != items(&b["symbols"]).len())
    {
        return false;
    }
    let (Some(old_at), Some(new_at)) = (At::placement(part, before), At::placement(part, after)) else { return false };
    let check = Compare { old: old_at, new: new_at, drafts: [&before.builder, &after.builder] };
    check.covers(old, new).is_some()
        && check.same(&a["plan_forms"], &b["plan_forms"])
        && if ordered { check.ordered(&a["symbols"], &b["symbols"], Compare::same) } else { check.same(&a["symbols"], &b["symbols"]) }
}

#[test]
fn opening_master_compact_rows_reject_a_changed_step_pivot_cut_or_plan() {
    use super::gdl;
    use serde_json::json;
    let form = |z: i32| {
        json!({
            "plane":"xz", "from":"Face", "to":"Face+20",
            "profile":[[0,z],[500,z],[500,z+10],[0,z+10]],
            "transforms":[{"turn":{"axis":[1,0,0],"degrees":15,"origin":[0,"Face",z]}}]
        })
    };
    let draft = |compact| {
        let mut builder = Builder::new();
        builder.input("Height", "length", json!(600)).unwrap();
        builder.input("Span", "length", json!(500)).unwrap();
        builder.named.insert("Input_dash".into(), ("line", "Thin".into()));
        builder.shared.on = true;
        if compact {
            builder.shared.named("Height+20".into(), 0).unwrap();
        }
        let style = builder.shared.named("if(Height>0,Input_dash,0)".into(), 0).unwrap();
        builder.data["symbols"] = json!([{"line":[[0,0],["Span",0]],"style":style}]);
        let cut = json!({"cuts":"host","void":true,"plane":"xz","profile":[[0,0],[500,0],[500,600],[0,600]]});
        builder.data["forms"] = if compact {
            let mut first = form(0);
            first["repeat"] = json!([["rounddown(Height / 200)", 0, 0, 200]]);
            json!([cut, first])
        } else {
            json!([cut, form(0), form(200), form(400)])
        };
        Found {
            builder,
            attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
            notes: Vec::new(),
            held: Default::default(),
        }
    };
    let (part, fixed) = (Part::default(), draft(false));
    assert!(equivalent(&part, &fixed, &draft(true)));
    let mut renamed = draft(true);
    renamed.builder.named.get_mut("Input_dash").unwrap().1 = "Wide".into();
    assert!(!equivalent(&part, &fixed, &renamed));
    let (mut original, mut unknown) = (draft(false), draft(true));
    for pair in [&mut original, &mut unknown] {
        pair.builder.data["symbols"][0]["line"][1][0] = json!("local[1][1]");
    }
    assert!(!equivalent(&part, &original, &unknown));
    for (path, changed) in [
        ("/parameters/1/value", json!(550)),
        ("/parameters/0/value", json!(650)),
        ("/forms/1/repeat/0/0", json!(2)),
        ("/forms/1/repeat/0/3", json!(201)),
        ("/forms/1/transforms/0/turn/origin/2", json!(10)),
        ("/forms/1/transforms/0/turn/axis/1", json!(1)),
        ("/forms/1/profile/1/0", json!("Missing")),
        ("/forms/0/profile/1/0", json!(501)),
        ("/symbols/0/line/1/0", json!(499)),
    ] {
        let mut other = draft(true);
        *other.builder.data.pointer_mut(path).unwrap() = changed;
        assert!(!equivalent(&part, &fixed, &other), "{path}");
    }
}
