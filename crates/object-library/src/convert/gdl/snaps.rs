//! GDL point identity, visibility and coordinates, kept separate from the plan drawing.
use super::*;

/// Ordinary plan snaps only. Reading them must not consume the buffer, register
/// an input, mark an unknown variable as zero, or choose a structural branch.
/// A parameter reference and flags describe an editing handle, not a snap.
pub(super) fn plan_point(b: &Builder, frame: &Frame, rest: &str) -> Option<Value> {
    let args = arguments(rest).ok()?;
    let [x, y, id @ ..] = args.as_slice() else { return None };
    let scalar = |arg: &str| expr::snap_scalar(b, arg);
    let id = match id {
        [] => None,
        [id] => {
            let n = numeric(&scalar(id)?)?;
            if n.fract() != 0. || !(1.0..=f64::from(i32::MAX)).contains(&n) {
                return None;
            }
            Some(n as u32)
        }
        _ => return None,
    };
    let [x, y] = frame.profile(&mm(&scalar(x)?), &mm(&scalar(y)?)).ok()?;
    let mut point = json!({"at":[limited(x).ok()?,limited(y).ok()?]});
    if let Some(id) = id {
        point["source_id"] = json!(id);
    }
    if let Some(test) = &b.guard {
        point["visible"] = json!(test);
    }
    Some(point)
}

/// Optional points are evaluated even when they are hidden. Admit only
/// arithmetic with a constant divisor, comparisons and total choices. Keep
/// both the traversal depth and the work of expanding shared locals bounded.
struct Allowed<'a> {
    shared: &'a Shared,
    geometry: BTreeSet<&'a str>,
    switches: BTreeSet<&'a str>,
}

impl Allowed<'_> {
    fn accepts(&self, s: &str, test: bool, depth: u8, fuel: &mut usize) -> bool {
        if depth > 32 || *fuel == 0 {
            return false;
        }
        *fuel -= 1;
        let s = s.trim();
        let check = |part: &str, fuel: &mut usize| self.accepts(part, test, depth + 1, fuel);
        if let Some(value) = numeric(s) {
            return value.abs() <= 1e9;
        }
        if self.geometry.contains(s) || (test && self.switches.contains(s)) {
            return true;
        }
        if let Some(inner) = algebra::inner(s) {
            return check(inner, fuel);
        }
        if let Some((a, op, b)) = algebra::sides(s) {
            return check(a, fuel)
                && match op {
                    "*" if numeric(a).is_some_and(|x| x.abs() <= 1e6) => check(b, fuel),
                    "*" | "/" => numeric(b).is_some_and(|x| (1.0..=1e6).contains(&x.abs())),
                    "+" | "-" | "=" | "<" | ">" | "<=" | ">=" => check(b, fuel),
                    _ => false,
                };
        }
        if let Some(name) = s.strip_suffix(" / 1000") {
            return self.geometry.contains(name);
        }
        if s.starts_with("Value_") {
            return self.shared.formula(s).is_some_and(|v| check(&v, fuel));
        }
        let Some((function, args)) = s.strip_suffix(')').and_then(|s| s.split_once('(')) else {
            return false;
        };
        let Ok(parts) = arguments(args) else {
            return false;
        };
        match (function, parts.as_slice()) {
            ("not" | "abs", [x]) => check(x, fuel),
            ("and" | "or", [a, b]) => check(a, fuel) && check(b, fuel),
            // A switch can select a position without becoming a coordinate.
            ("if", [condition, a, b]) => self.accepts(condition, true, depth + 1, fuel) && check(a, fuel) && check(b, fuel),
            _ => false,
        }
    }
}

/// An ID may be repeated on mutually exclusive transformation paths. Prove
/// exclusion from the actual Boolean expressions, without guessing at angles
/// or comparing coordinates with a tolerance.
fn exclusive(shared: &Shared, a: &str, b: &str, depth: u8, fuel: &mut usize) -> bool {
    if *fuel == 0 || depth > 24 || a == b {
        return false;
    }
    *fuel -= 1;
    for (s, other) in [(a, b), (b, a)] {
        if s.strip_prefix("not").and_then(algebra::inner) == Some(other) {
            return true;
        }
        if let Some(local) = shared.formula(s) {
            return exclusive(shared, &local, other, depth + 1, fuel);
        }
    }
    // Transform branches commonly share a long prefix. Test the two
    // remaining choices directly instead of expanding that prefix twice.
    if let (Some(x), Some(y)) = (a.strip_prefix("and").and_then(algebra::inner), b.strip_prefix("and").and_then(algebra::inner))
        && let (Ok(x), Ok(y)) = (arguments(x), arguments(y))
        && let ([x1, x2], [y1, y2]) = (x.as_slice(), y.as_slice())
    {
        if x1 == y1 {
            return exclusive(shared, x2, y2, depth + 1, fuel);
        }
        if x2 == y2 {
            return exclusive(shared, x1, y1, depth + 1, fuel);
        }
    }
    for (s, other) in [(a, b), (b, a)] {
        if let Some((op, args)) = s.strip_suffix(')').and_then(|s| s.split_once('('))
            && matches!(op, "and" | "or")
            && let Ok(parts) = arguments(args)
            && !parts.is_empty()
        {
            let mut tests = parts.into_iter().rev().map(|p| exclusive(shared, p, other, depth + 1, fuel));
            let excludes = if op == "and" { tests.any(|x| x) } else { tests.all(|x| x) };
            if excludes {
                return true;
            }
        }
    }
    false
}

/// Preserve the original ID once. Expressions keep the source order,
/// and each new position must exclude every preceding position.
fn alternative(shared: &Shared, points: &[Value], indices: &[usize]) -> Option<Value> {
    let (&last, rest) = indices.split_last()?;
    let mut point = points[last].clone();
    let mut budget = 1024;
    for (n, &i) in rest.iter().enumerate().rev() {
        let a = points[i]["visible"].as_str()?;
        for &j in &indices[n + 1..] {
            if !exclusive(shared, a, points[j]["visible"].as_str()?, 0, &mut budget) {
                return None;
            }
        }
        let b = point["visible"].as_str()?;
        point["visible"] = json!(limited(format!("or({a},{b})")).ok()?);
        for axis in 0..2 {
            let x = points[i]["at"][axis].as_str()?;
            let y = point["at"][axis].as_str()?;
            if x != y {
                point["at"][axis] = json!(limited(format!("if({a},{x},{y})")).ok()?);
            }
        }
    }
    Some(point)
}

impl Builder {
    /// Optional points are the last thing admitted to the selected definition.
    /// Unconditional points may reuse the drawing's exact coordinates.
    /// A guarded point may also use bounded arithmetic on declared dimensions.
    pub(in crate::convert) fn keep_plan_points(&mut self, issues: &mut Vec<String>) {
        if self.plan_points.is_empty() {
            return;
        }
        let mut points = std::mem::take(&mut self.plan_points);
        // Check the full declaration budget including settings, lettering and
        // attributes, before the final pass removes unused parameters.
        let inputs = self.data["parameters"].as_array().map_or(&[][..], Vec::as_slice);
        let mut allowed = Allowed { shared: &self.shared, geometry: BTreeSet::new(), switches: BTreeSet::new() };
        if points.iter().any(|p| !p["visible"].is_null())
            && inputs.len() + self.named.len() + self.lettering.inputs.len() <= self.input_limit
        {
            let used = self.read();
            for p in inputs {
                let Some(name) = p["name"].as_str() else {
                    continue;
                };
                if name.starts_with("Input_") && matches!(p["kind"].as_str(), Some("yesno" | "integer")) {
                    allowed.switches.insert(name);
                }
                if matches!(p["kind"].as_str(), Some("length" | "angle" | "number")) && (used.contains(name) || name.starts_with("Input_"))
                    || used.contains(name) && matches!(p["kind"].as_str(), Some("integer" | "yesno"))
                {
                    allowed.geometry.insert(name);
                }
            }
            // A conditional transformation can produce several copies of a
            // single source ID. Remove only paths proven impossible for all
            // values before counting collisions, never just today's off state.
            points.retain(|p| p["visible"].as_str().is_none_or(|test| settled(&self.shared, &None, test) != Some(0.)));
        }
        let mut ids = BTreeMap::<u64, Vec<usize>>::new();
        for (index, p) in points.iter().enumerate() {
            if let Some(id) = p["source_id"].as_u64() {
                ids.entry(id).or_default().push(index);
            }
        }
        let mut collision = false;
        for indices in ids.values().filter(|v| v.len() > 1) {
            let mut plain = indices.iter().copied().filter(|&i| points[i]["visible"].is_null());
            let keep = if let Some(index) = plain.next() {
                collision = true;
                plain.next().is_none().then_some(index)
            } else if let Some(merged) = alternative(&self.shared, &points, indices) {
                points[indices[0]] = merged;
                Some(indices[0])
            } else {
                collision = true;
                None
            };
            for &i in indices {
                if Some(i) != keep {
                    points[i] = Value::Null;
                }
            }
        }
        points.retain(|p| !p.is_null());
        let count = points.len();
        let mut unchecked = BTreeSet::new();
        for point in &points {
            for value in point["at"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                if !numeric(value).is_some_and(|x| x.abs() <= 1e9) {
                    unchecked.insert(value.to_owned());
                }
            }
        }
        for mark in self.data["symbols"].as_array().into_iter().flatten() {
            if unchecked.is_empty() {
                break;
            }
            if !mark["visible"].is_null() {
                continue;
            }
            for node in [&mark["line"], &mark["arc"], &mark["dot"], &mark["fill"]["rings"]] {
                let mut coordinates = Vec::new();
                texts(node, &mut coordinates);
                for value in coordinates {
                    unchecked.remove(value);
                }
            }
        }
        points.retain(|p| {
            let optional = p["visible"].as_str();
            optional.is_none_or(|test| allowed.accepts(test, true, 0, &mut 1024))
                && p["at"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .all(|value| !unchecked.contains(value) || (optional.is_some() && allowed.accepts(value, false, 0, &mut 1024)))
        });
        let fits =
            |points: &[Value]| self.size + serde_json::to_string(points).map_or(MAX_DEFINITION + 1, |v| v.len() + 16) <= MAX_DEFINITION;
        if !fits(&points) {
            points.retain(|p| p["visible"].is_null());
            if !fits(&points) {
                points.clear();
            }
        }
        if (collision || points.len() != count) && !issues.iter().any(|issue| issue == "hotspot2 requires mapping") {
            issues.push("hotspot2 requires mapping".into());
        }
        if !points.is_empty() {
            self.data["plan_points"] = Value::Array(points);
        }
    }
}
