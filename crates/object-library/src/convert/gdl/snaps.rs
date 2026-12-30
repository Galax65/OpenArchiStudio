//! GDL point identity, visibility and coordinates, kept separate from the plan drawing.
use super::*;

/// Ordinary plan snaps only. Reading them must not consume the buffer, register
/// an input, mark an unknown variable as zero, or choose a structural branch.
/// A parameter reference and flags describe an editing handle, not a snap.
pub(super) fn plan_point(b: &Builder, frame: &Frame, rest: &str) -> Option<(Value, bool)> {
    let args = arguments(rest).ok()?;
    let [x, y, id @ ..] = args.as_slice() else { return None };
    let scalar = |arg: &str| expr::snap_scalar(b, arg);
    let mut extended = false;
    let id = match id {
        [] => None,
        [id] => {
            let (value, false) = scalar(id)? else { return None };
            if let Some(n) = numeric(&value) {
                Some(json!(point_id(n)?))
            } else if b.guard.is_some() {
                // A preceding alternative can advance the ID counter on
                // just one path. Prove the ID after selecting the geometry.
                extended = true;
                Some(Value::String(limited(value).ok()?))
            } else {
                return None;
            }
        }
        _ => return None,
    };
    let (x, x_projected) = scalar(x)?;
    let (y, y_projected) = scalar(y)?;
    let [x, y] = frame.profile(&mm(&x), &mm(&y)).ok()?;
    let mut point = json!({"at":[limited(x).ok()?,limited(y).ok()?]});
    if let Some(id) = id {
        point["source_id"] = id;
    }
    if let Some(test) = &b.guard {
        point["visible"] = json!(test);
    }
    Some((point, extended || x_projected || y_projected))
}

/// A replay starts at the beginning of the plan. Keep an identical
/// prefix and suffix once and qualify the middle with the same test as
/// its geometry. Do not spend locals on optional points. ID conflicts
/// and unsafe formulas still pass through the normal point selection.
pub(super) fn replayed(shared: &Shared, test: &str, mut yes: Vec<Value>, mut no: Vec<Value>, partial: &mut bool) -> Option<Vec<Value>> {
    let prefix = yes.iter().zip(&no).take_while(|(a, b)| a == b).count();
    let tail = yes[prefix..].iter().rev().zip(no[prefix..].iter().rev()).take_while(|(a, b)| a == b).count();
    let mut excess = (yes.len() + no.len() - prefix - tail).saturating_sub(openarchistudio_oas::MAX_LINE_POINTS);
    if excess > 0 {
        // Nested replays may try several distinct values of one selector
        // at once. Do not spend the point limit on those impossible paths.
        // Keep shared anchors and whole ID groups out of this pruning.
        let mut parent = GuardFacts::default();
        let mut left = 128;
        let possible = shared.answers.iter().all(|(when, on)| {
            if *on { parent.admit(shared, when, 0, &mut left) } else { parent.admit(shared, &flow::negated(when), 0, &mut left) }
        });
        for (list, when) in [(&mut yes, test), (&mut no, &flow::negated(test))] {
            let mut arm = parent.clone();
            let active = possible && arm.admit(shared, when, 0, &mut 128);
            let end = list.len() - tail;
            for point in &mut list[prefix..end] {
                if point["source_id"].is_null()
                    && (!active || point["visible"].as_str().is_some_and(|s| !arm.clone().admit(shared, s, 0, &mut 128)))
                {
                    *point = Value::Null;
                }
            }
            list.retain(|p| !p.is_null());
        }
        excess = (yes.len() + no.len() - prefix - tail).saturating_sub(openarchistudio_oas::MAX_LINE_POINTS);
    }
    if excess > 0 {
        // Keep shared points and whole ID groups ahead of optional
        // anonymous marks, just as when reading a long ordinary plan.
        *partial = true;
        for list in [&mut no, &mut yes] {
            let end = list.len() - tail;
            for point in list[prefix..end].iter_mut().rev() {
                if excess > 0 && point["source_id"].is_null() {
                    *point = Value::Null;
                    excess -= 1;
                }
            }
            list.retain(|p| !p.is_null());
        }
        if excess > 0 {
            return None;
        }
    }
    let guard = |point: &mut Value, condition: &str| {
        let expr = match point["visible"].as_str() {
            Some(own) => format!("and({condition},{own})"),
            None => condition.to_owned(),
        };
        point["visible"] = Value::String(limited(expr).ok()?);
        Some(())
    };
    yes.truncate(yes.len() - tail);
    for point in &mut yes[prefix..] {
        guard(point, test)?;
    }
    let end = no.len() - tail;
    if end > prefix {
        let other = flow::negated(test);
        for point in &mut no[prefix..end] {
            guard(point, &other)?;
        }
    }
    yes.extend(no.into_iter().skip(prefix));
    Some(yes)
}

fn point_id(n: f64) -> Option<u32> {
    (n.fract() == 0. && (1.0..=f64::from(i32::MAX)).contains(&n)).then_some(n as u32)
}

/// Optional points are evaluated even when they are hidden. Admit only
/// arithmetic with a constant divisor, comparisons and total choices. Keep
/// both the traversal depth and the work of expanding shared locals bounded.
struct Allowed<'a> {
    shared: &'a Shared,
    geometry: BTreeSet<&'a str>,
    switches: BTreeSet<&'a str>,
    flags: BTreeSet<&'a str>,
    projected: bool,
}

#[derive(Default)]
struct Proof {
    visited: usize,
    /// A position and a switch admit different sets of inputs. A proof
    /// made deeper in the tree also works nearer its root, never vice versa.
    accepted: [BTreeMap<String, u8>; 2],
    /// Bounds of shared directions and masks, independent of the surrounding test.
    bounds: BTreeMap<String, f64>,
}

/// Bound the magnitude of an axis assembled by rotating the local frame.
/// A conditional turn selects one of the directions. This only proves the
/// bound: both factors still have to pass the ordinary arithmetic checks.
fn axis_bound(allowed: &Allowed<'_>, s: &str, bounds: &mut BTreeMap<String, f64>, left: &mut u8) -> Option<f64> {
    *left = left.checked_sub(1)?;
    if allowed.flags.contains(s) {
        return Some(1.);
    }
    if let Some(x) = numeric(s) {
        return Some(x.abs());
    }
    if let Some(inside) = algebra::inner(s) {
        return axis_bound(allowed, inside, bounds, left);
    }
    if s.starts_with("Value_") {
        if let Some(&known) = bounds.get(s) {
            return Some(known);
        }
        let bound = axis_bound(allowed, &allowed.shared.formula(s)?, bounds, left)?;
        bounds.insert(s.to_owned(), bound);
        return Some(bound);
    }
    if let Some((a, op, b)) = algebra::sides(s) {
        let (x, y) = (axis_bound(allowed, a, bounds, left)?, axis_bound(allowed, b, bounds, left)?);
        return match op {
            "+" | "-" => Some(x + y),
            "*" => Some(x * y),
            _ => None,
        }
        .filter(|n| n.is_finite());
    }
    let (function, parts) = s.strip_suffix(')')?.split_once('(')?;
    match (function, arguments(parts).ok()?.as_slice()) {
        ("sin" | "cos", [_]) => Some(1.),
        ("if", [_, a, b]) => Some(axis_bound(allowed, a, bounds, left)?.max(axis_bound(allowed, b, bounds, left)?)),
        _ => None,
    }
}

impl Allowed<'_> {
    fn accepts(&self, s: &str, test: bool, depth: u8, fuel: &mut Proof) -> bool {
        if depth > 32 || fuel.visited >= 1024 {
            return false;
        }
        fuel.visited += 1;
        let s = s.trim();
        let check = |part: &str, fuel: &mut Proof| self.accepts(part, test, depth + 1, fuel);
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
            // An angular projection has magnitude at most one. Still check
            // both operands: a unit multiplier cannot make 1 / input safe.
            if self.projected && op == "*" {
                let mut bounded = |v: &str| axis_bound(self, v, &mut fuel.bounds, &mut 64).is_some_and(|x| x <= 1e6);
                if bounded(b) || bounded(a) {
                    return check(a, fuel) && check(b, fuel);
                }
            }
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
            let kind = usize::from(test);
            if self.projected && fuel.accepted[kind].get(s).is_some_and(|d| *d >= depth) {
                return true;
            }
            let valid = self.shared.formula(s).is_some_and(|v| check(&v, fuel));
            if valid && self.projected {
                fuel.accepted[kind].insert(s.to_owned(), depth);
            }
            return valid;
        }
        let Some((function, args)) = s.strip_suffix(')').and_then(|s| s.split_once('(')) else {
            return false;
        };
        let Ok(parts) = arguments(args) else {
            return false;
        };
        match (function, parts.as_slice()) {
            ("sin" | "cos", [x]) if self.projected => check(x, fuel),
            ("min" | "max", [_, ..]) if self.projected => parts.iter().all(|x| check(x, fuel)),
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
fn alternative(shared: &Shared, points: &[Value], indices: &[usize], projected: bool) -> Option<Value> {
    let (&last, rest) = indices.split_last()?;
    let mut point = points[last].clone();
    let mut budget = 1024;
    for (n, &i) in rest.iter().enumerate().rev() {
        let a = points[i]["visible"].as_str()?;
        for &j in &indices[n + 1..] {
            let other = points[j]["visible"].as_str()?;
            if projected {
                let mut path = GuardFacts::default();
                if !path.admit(shared, a, 0, &mut budget) || !path.admit(shared, other, 0, &mut budget) {
                    continue;
                }
            }
            if !exclusive(shared, a, other, 0, &mut budget) {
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

/// A strict GDL equality is not a proof of disjoint native paths. The
/// editor tolerates float noise in "=" but uses strict inequalities. For
/// example a pitch just below 45 can also compare equal to 45. Keep the
/// original predicates, relying on opposite Boolean facts or separated
/// selector values only. Unresolved expressions never refute a path.
#[derive(Clone, Default)]
struct GuardFacts {
    facts: BTreeMap<String, bool>,
    modes: BTreeMap<String, f64>,
}

/// Even at the upper bound, the editor's 1e-9 relative tolerance cannot
/// bridge a whole unit between two different integral choices.
fn choice(s: &str) -> Option<(&str, f64)> {
    let (a, "=", b) = algebra::sides(s)? else { return None };
    let value = numeric(b)?;
    (value.fract() == 0. && value.abs() <= 1e6).then_some((a, value))
}

impl GuardFacts {
    fn known(&self, test: &str) -> Option<bool> {
        let (s, negative) = positive(test);
        if let Some(n) = numeric(s) {
            return Some((n != 0.) != negative);
        }
        if let Some(&v) = self.facts.get(s) {
            return Some(v != negative);
        }
        let (key, value) = choice(s)?;
        Some((*self.modes.get(key)? == value) != negative)
    }

    /// Take only conjuncts that must hold. Leaving parts out on reaching a
    /// limit weakens the premises and cannot create a new contradiction.
    fn admit(&mut self, shared: &Shared, test: &str, depth: u8, left: &mut usize) -> bool {
        if depth > 24 || *left == 0 {
            return true;
        }
        *left -= 1;
        if let Some(known) = self.known(test) {
            return known;
        }
        let (s, negative) = positive(test);
        self.facts.insert(s.to_owned(), !negative);
        if negative {
            return true;
        }
        if let Some((key, value)) = choice(s) {
            self.modes.insert(key.to_owned(), value);
        } else if let Some(local) = shared.formula(s) {
            return self.admit(shared, &local, depth + 1, left);
        } else if let Some(parts) = s.strip_prefix("and").and_then(algebra::inner)
            && let Ok(parts) = arguments(parts)
        {
            return parts.into_iter().all(|part| self.admit(shared, part, depth + 1, left));
        }
        true
    }

    /// Substitute only a branch forced by this exact visibility predicate.
    /// Use the normal arithmetic for the resulting constant ID expression.
    fn counter(&self, shared: &Shared, s: &str, depth: u8, left: &mut usize) -> Option<String> {
        if depth > 24 || *left == 0 {
            return None;
        }
        *left -= 1;
        let mut read = |s: &str| self.counter(shared, s, depth + 1, left);
        if numeric(s).is_some() {
            return Some(s.to_owned());
        }
        if let Some(local) = shared.formula(s) {
            return read(&local);
        }
        if let Some(inner) = algebra::inner(s) {
            return read(inner);
        }
        if let Some((a, op @ ("+" | "-" | "*" | "/"), b)) = algebra::sides(s) {
            return expr::combine(&read(a)?, op, &read(b)?).ok();
        }
        let args = arguments(s.strip_prefix("if").and_then(algebra::inner)?).ok()?;
        let [test, yes, no] = args.as_slice() else { return None };
        read(if self.known(test)? { yes } else { no })
    }
}

/// Add separately validated candidates without displacing an ordinary
/// point or splitting a shared source ID into unrelated snap references.
fn extend(allowed: &Allowed<'_>, points: &mut Vec<Value>, extra: Vec<Value>, blocked: &BTreeSet<u64>) -> bool {
    let mut partial = false;
    let mut groups = Vec::<Vec<Value>>::new();
    let mut claimed = BTreeMap::new();
    for mut point in extra {
        let guard = point["visible"].as_str();
        let mut path = GuardFacts::default();
        if guard.is_some_and(|test| !path.admit(allowed.shared, test, 0, &mut 128)) {
            continue;
        }
        if let Some(raw) = point["source_id"].as_str() {
            let Some(id) = path.counter(allowed.shared, raw, 0, &mut 128).as_deref().and_then(numeric).and_then(point_id) else {
                partial = true;
                continue;
            };
            point["source_id"] = json!(id);
        }
        if let Some(id) = point["source_id"].as_u64() {
            if blocked.contains(&id) {
                partial = true;
                continue;
            }
            let index = *claimed.entry(id).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[index].push(point);
        } else {
            groups.push(vec![point]);
        }
    }

    let known: BTreeMap<_, _> = points.iter().enumerate().filter_map(|(i, p)| Some((p["source_id"].as_u64()?, i))).collect();
    for mut group in groups {
        let existing = group[0]["source_id"].as_u64().and_then(|id| known.get(&id));
        if let Some(&i) = existing {
            group.insert(0, points[i].clone());
        } else if points.len() >= openarchistudio_oas::MAX_LINE_POINTS {
            partial = true;
            continue;
        }
        let point = if group.len() == 1 {
            group.swap_remove(0)
        } else if let Some(merged) = alternative(allowed.shared, &group, &(0..group.len()).collect::<Vec<_>>(), true) {
            merged
        } else {
            partial = true;
            continue;
        };
        let safe = |expr: &Value, test| expr.as_str().is_some_and(|s| allowed.accepts(s, test, 0, &mut Proof::default()));
        if !point["visible"].is_null() && !safe(&point["visible"], true) || !safe(&point["at"][0], false) || !safe(&point["at"][1], false) {
            partial = true;
            continue;
        }
        if let Some(&i) = existing {
            points[i] = point;
        } else {
            points.push(point);
        }
    }
    partial
}

impl Builder {
    /// Optional points are the last thing admitted to the selected definition.
    /// Keep the original points first. Spend spare capacity only on proven
    /// coordinates, including dimensions used exclusively for snapping.
    pub(in crate::convert) fn keep_plan_points(&mut self, issues: &mut Vec<String>) {
        if self.plan_points.is_empty() && self.projected_points.is_empty() {
            return;
        }
        let points = std::mem::take(&mut self.plan_points);
        let extra = std::mem::take(&mut self.projected_points);
        let points = self.select_plan_points(points, extra, issues);
        if !points.is_empty() {
            self.data["plan_points"] = Value::Array(points);
        }
    }

    /// Preview the actual selection for a larger model, including point-only inputs.
    pub(in crate::convert) fn retained_plan_points(&self) -> Vec<Value> {
        self.select_plan_points(self.plan_points.clone(), self.projected_points.clone(), &mut Vec::new())
    }

    fn select_plan_points(&self, mut points: Vec<Value>, mut extra: Vec<Value>, issues: &mut Vec<String>) -> Vec<Value> {
        // Check the full declaration budget including settings, lettering and
        // attributes, before the final pass removes unused parameters.
        let inputs = self.data["parameters"].as_array().map_or(&[][..], Vec::as_slice);
        let mut allowed = Allowed {
            shared: &self.shared,
            geometry: BTreeSet::new(),
            switches: BTreeSet::new(),
            flags: BTreeSet::new(),
            projected: false,
        };
        let room = inputs.len() + self.named.len() + self.lettering.inputs.len() <= self.input_limit;
        if room
            && (!extra.is_empty()
                || points
                    .iter()
                    .any(|p| !p["visible"].is_null() || (0..2).any(|axis| p["at"][axis].as_str().is_some_and(|s| numeric(s).is_none()))))
        {
            let used = self.read();
            for p in inputs {
                let Some(name) = p["name"].as_str() else {
                    continue;
                };
                if name.starts_with("Input_") && matches!(p["kind"].as_str(), Some("yesno" | "integer")) {
                    allowed.switches.insert(name);
                }
                if p["kind"] == "yesno" {
                    allowed.flags.insert(name);
                }
                if matches!(p["kind"].as_str(), Some("length" | "angle" | "number")) && (used.contains(name) || name.starts_with("Input_"))
                    || used.contains(name) && matches!(p["kind"].as_str(), Some("integer" | "yesno"))
                {
                    allowed.geometry.insert(name);
                }
            }
            // Use the strict GDL result only to preserve the original order
            // of the primary snaps, including those with no explicit ID.
            // A path near an angle boundary can still be active under the
            // editor's equality test. Check it again with the extra points.
            points.retain(|p| {
                if p["visible"].as_str().is_some_and(|test| settled(&self.shared, &None, test) == Some(0.)) {
                    extra.push(p.clone());
                    return false;
                }
                true
            });
        }
        let mut ids = BTreeMap::<u64, Vec<usize>>::new();
        for (index, p) in points.iter().enumerate() {
            if let Some(id) = p["source_id"].as_u64() {
                ids.entry(id).or_default().push(index);
            }
        }
        let mut collision = false;
        let mut blocked = BTreeSet::new();
        for (&id, indices) in ids.iter().filter(|(_, v)| v.len() > 1) {
            let mut plain = indices.iter().copied().filter(|&i| points[i]["visible"].is_null());
            let keep = if let Some(index) = plain.next() {
                collision = true;
                plain.next().is_none().then_some(index)
            } else if let Some(merged) = alternative(&self.shared, &points, indices, false) {
                points[indices[0]] = merged;
                Some(indices[0])
            } else {
                None
            };
            if keep.is_none() {
                if room && indices.iter().all(|&i| !points[i]["visible"].is_null()) {
                    // Retry the whole group. Never recover one path by
                    // forgetting a competing use of the same ID.
                    extra.extend(indices.iter().map(|&i| points[i].clone()));
                } else {
                    collision = true;
                    blocked.insert(id);
                }
            }
            for &i in indices {
                if Some(i) != keep {
                    points[i] = Value::Null;
                }
            }
        }
        points.retain(|p| !p.is_null());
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
            let keep = optional.is_none_or(|test| allowed.accepts(test, true, 0, &mut Proof::default()))
                && p["at"].as_array().into_iter().flatten().filter_map(Value::as_str).all(|value| {
                    !unchecked.contains(value) || (optional.is_some() && allowed.accepts(value, false, 0, &mut Proof::default()))
                });
            if !keep {
                extra.push(p.clone());
            }
            keep
        });
        let fits =
            |points: &[Value]| self.size + serde_json::to_string(points).map_or(MAX_DEFINITION + 1, |v| v.len() + 16) <= MAX_DEFINITION;
        let mut partial = collision;
        if !fits(&points) {
            partial = true;
            points.retain(|p| p["visible"].is_null());
            if !fits(&points) {
                points.clear();
            }
        } else if !extra.is_empty() && room {
            allowed.projected = true;
            let mut proposed = points.clone();
            partial |= extend(&allowed, &mut proposed, extra, &blocked);
            if fits(&proposed) {
                points = proposed;
            } else {
                partial = true;
            }
        } else if !extra.is_empty() {
            partial = true;
        }
        if partial && !issues.iter().any(|issue| issue == "hotspot2 requires mapping") {
            issues.push("hotspot2 requires mapping".into());
        }
        points
    }
}
