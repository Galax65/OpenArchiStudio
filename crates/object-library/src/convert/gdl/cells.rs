//! Cells of a list that the inputs choose. Read, one is each cell the index may come to, under the test that it does. Written,
//! each of them is the new value or what it was.
use super::*;

/// Stands around a formula inside a name, in place of the index it gives.
pub(super) const INDEX: char = '\u{5}';
/// How long a list is, where that is up to the inputs. It may have more cells than that.
pub(super) const OPEN: &str = "open:";
/// The most cells one index chooses from.
const MOST: usize = 64;

/// What stands before the first index left to the inputs, its formula, and what stands after.
fn opened(name: &str) -> Option<(&str, &str, &str)> {
    let (head, rest) = name.split_once(INDEX)?;
    let (formula, tail) = rest.split_once(INDEX)?;
    Some((head, formula, tail))
}

/// The whole numbers a formula may come to, where its own arms tell them all.
fn come(shared: &Shared, formula: &str, known: &mut BTreeMap<String, BTreeSet<i64>>, depth: usize) -> Option<BTreeSet<i64>> {
    if let Ok(x) = number(formula) {
        return (x.fract() == 0. && x.abs() <= 65536.).then(|| BTreeSet::from([x as i64]));
    }
    if depth > 256 {
        return None;
    }
    if let Some(found) = known.get(formula) {
        return Some(found.clone());
    }
    let each = |known: &mut BTreeMap<String, BTreeSet<i64>>, a: &str, b: &str, f: fn(i64, i64) -> i64| {
        let (a, b) = (come(shared, a, known, depth + 1)?, come(shared, b, known, depth + 1)?);
        (a.len() * b.len() <= 4096).then(|| a.iter().flat_map(|x| b.iter().map(|y| f(*x, *y))).collect::<BTreeSet<_>>())
    };
    let found = if algebra::is_test(formula) {
        BTreeSet::from([0, 1])
    } else if let Some(inner) = algebra::inner(formula) {
        come(shared, inner, known, depth + 1)?
    } else if let Some((a, op, b)) = algebra::sides(formula) {
        match op {
            "+" => each(known, a, b, |x, y| x + y)?,
            "-" => each(known, a, b, |x, y| x - y)?,
            "*" => each(known, a, b, |x, y| x.saturating_mul(y))?,
            "/" if each(known, a, b, |x, y| x.checked_rem(y).unwrap_or(1))? == BTreeSet::from([0]) => {
                each(known, a, b, |x, y| x.checked_div(y).unwrap_or(0))?
            }
            _ => return None,
        }
    } else if let Some((call, parts)) = formula.strip_suffix(')').and_then(|f| f.split_once('(')) {
        match (call, arguments(parts).ok()?.as_slice()) {
            ("if", [_, a, b]) => {
                let mut both = come(shared, a, known, depth + 1)?;
                both.extend(come(shared, b, known, depth + 1)?);
                both
            }
            ("rounddown", [a]) => match come(shared, a, known, depth + 1) {
                Some(found) => found,
                None => {
                    let (a, _, b) = algebra::sides(algebra::inner(a).unwrap_or(a)).filter(|(_, op, _)| *op == "/")?;
                    if come(shared, b, known, depth + 1)?.contains(&0) {
                        return None;
                    }
                    each(known, a, b, |x, y| x.checked_div(y).unwrap_or(0))?
                }
            },
            ("min", [a, b]) => each(known, a, b, i64::min)?,
            ("max", [a, b]) => each(known, a, b, i64::max)?,
            _ => return None,
        }
    } else {
        let named = shared.list.borrow().iter().find(|(name, _)| name == formula).map(|(_, formula)| formula.clone())?;
        come(shared, &named, known, depth + 1)?
    };
    if found.len() > MOST {
        return None;
    }
    known.insert(formula.to_owned(), found.clone());
    Some(found)
}

/// Whether a formula gives whole numbers only, whatever the inputs are.
fn counts(b: &Builder, formula: &str, known: &mut BTreeMap<String, bool>, depth: usize) -> bool {
    if let Ok(x) = number(formula) {
        return x.fract() == 0.;
    }
    if depth > 256 {
        return false;
    }
    if let Some(&found) = known.get(formula) {
        return found;
    }
    let mut all = |parts: &[&str]| parts.iter().all(|part| counts(b, part, known, depth + 1));
    let found = if algebra::is_test(formula) {
        true
    } else if let Some(inner) = algebra::inner(formula) {
        all(&[inner])
    } else if let Some((x, op, y)) = algebra::sides(formula) {
        matches!(op, "+" | "-" | "*") && all(&[x, y])
    } else if let Some((call, parts)) = formula.strip_suffix(')').and_then(|f| f.split_once('(')) {
        match (call, arguments(parts).as_deref()) {
            ("round" | "rounddown", Ok([_])) => true,
            ("if", Ok([_, x, y])) => all(&[x, y]),
            ("min" | "max" | "abs", Ok(parts)) => all(parts),
            _ => false,
        }
    } else {
        let local = b.shared.list.borrow().iter().find(|(name, _)| name == formula).map(|(_, formula)| formula.clone());
        let input = |p: &Value| p["name"] == formula && matches!(p["kind"].as_str(), Some("integer" | "yesno"));
        match local {
            Some(local) => all(&[&local]),
            None => b.data["parameters"].as_array().is_some_and(|inputs| inputs.iter().any(input)),
        }
    };
    known.insert(formula.to_owned(), found);
    found
}

/// What a parameter that counts takes a value as: the nearest whole number.
pub(super) fn nearest(b: &Builder, value: &str) -> Result<String> {
    match number(value) {
        Ok(x) if x.fract() == 0. => Ok(value.to_owned()),
        Ok(x) => Ok((x.round() + 0.).to_string()),
        Err(_) if counts(b, value, &mut BTreeMap::new(), 0) => Ok(value.to_owned()),
        Err(_) => b.shared.keep(format!("round({value})")),
    }
}

pub(super) fn whole(b: &Builder, formula: &str) -> Option<BTreeSet<i64>> {
    come(&b.shared, formula, &mut BTreeMap::new(), 0)
}

/// The cells `head` has: what its keys say after it, up to the bracket.
fn cells(vars: &BTreeMap<String, String>, head: &str) -> BTreeSet<i64> {
    let mut found = BTreeSet::new();
    for prefix in FIELDS {
        let start = format!("{prefix}{head}");
        found.extend(descendants(vars, start.clone()).filter_map(|(name, _)| name[start.len()..].split_once(']')?.0.parse::<i64>().ok()));
    }
    found
}

/// What an index that is `formula` may be in a list that starts with `head`.
fn choices(b: &Builder, head: &str, formula: &str) -> Result<Vec<i64>> {
    let mut found = whole(b, formula).unwrap_or_else(|| cells(&b.vars, head));
    found.retain(|k| (1..=65536).contains(k));
    if found.is_empty() || found.len() > MOST {
        b.need(formula);
        return Err("dynamic array index".into());
    }
    Ok(found.into_iter().collect())
}

/// What every cell `name` may stand for gives, read by `one`, each under the index that chooses it.
pub(super) fn read<T: PartialEq>(
    b: &Builder,
    name: &str,
    one: &impl Fn(&str) -> Result<T>,
    either: &impl Fn(&str, T, T) -> Result<T>,
) -> Result<T> {
    let Some((head, formula, tail)) = opened(name) else { return one(name) };
    let mut found: Option<T> = None;
    for k in choices(b, head, formula)?.into_iter().rev() {
        let value = read(b, &format!("{head}{k}{tail}"), one, either)?;
        found = Some(match found {
            Some(rest) if rest != value => either(&expr::equal(b, formula, k)?, value, rest).inspect_err(|_| b.need(formula))?,
            _ => value,
        });
    }
    found.ok_or_else(|| "dynamic array index".into())
}

/// The lists a name is in a cell of, and which.
fn holders(name: &str) -> impl Iterator<Item = (&str, i64)> {
    let name = name.split_once(':').map_or(name, |(_, name)| name);
    name.match_indices('[').filter_map(|(at, _)| Some((&name[..at], name[at + 1..].split_once(']')?.0.parse().ok()?)))
}

/// How long a list is as far as it is written: up to its last cell, or what the inputs make of it.
fn length(vars: &BTreeMap<String, String>, list: &str) -> String {
    let last = || cells(vars, &format!("{list}[")).last().copied().unwrap_or(0).to_string();
    vars.get(&format!("{OPEN}{list}")).cloned().unwrap_or_else(last)
}

/// Whether a list grows as it is written.
fn grows(vars: &BTreeMap<String, String>, list: &str) -> bool {
    vars.get(&format!("array:{list}")).is_none_or(|size| size.split(',').next() == Some("0"))
}

/// The lists that come out longer from one of two states than from the other, and how long each of them is.
pub(super) fn uneven(
    shared: &Shared,
    test: &str,
    written: impl Iterator<Item = String>,
    [yes, no]: [&BTreeMap<String, String>; 2],
) -> Result<Vec<(String, String)>> {
    let lists: BTreeSet<String> = written.flat_map(|name| holders(&name).map(|(list, _)| list.to_owned()).collect::<Vec<_>>()).collect();
    let mut found = Vec::new();
    for list in lists {
        let (a, c) = (length(yes, &list), length(no, &list));
        if a != c && (grows(yes, &list) || grows(no, &list)) {
            found.push((format!("{OPEN}{list}"), shared.keep(format!("if({test},{a},{c})"))?));
        }
    }
    Ok(found)
}

/// A list whose length is up to the inputs keeps it when a cell is written.
fn lengthen(b: &mut Builder, list: &str, before: &str, cell: &str) -> Result<()> {
    let length = expr::extreme(b, "max", &[before.to_owned(), cell.to_owned()])?;
    b.vars.insert(format!("{OPEN}{list}"), length);
    Ok(())
}

/// Set `name`, or every cell it may stand for to `value` where its index is that cell's.
pub(super) fn write(b: &mut Builder, name: String, value: Binding) -> Result<()> {
    let Some((head, formula, tail)) = opened(&name) else {
        let lists: Vec<_> = holders(&name).map(|(list, k)| (list.to_owned(), k)).collect();
        for (list, k) in lists {
            if let Some(before) = b.vars.get(&format!("{OPEN}{list}")).cloned() {
                lengthen(b, &list, &before, &k.to_string())?;
            }
        }
        return value.set(&mut b.vars, name);
    };
    let found = choices(b, head, formula)?;
    if tail.contains(INDEX) {
        b.need(formula);
        return Err("dynamic array index".into());
    }
    let list = head.strip_suffix('[').unwrap_or(head);
    let before = length(&b.vars, list);
    let had = cells(&b.vars, head);
    for k in &found {
        b.step()?;
        let cell = format!("{head}{k}{tail}");
        let value = if found.len() == 1 {
            value.clone()
        } else {
            let test = expr::equal(b, formula, *k)?;
            let known = if has_field(&b.vars, &cell) { Some(Binding::read(b, &cell)?) } else { None };
            match (known, &value) {
                (Some(known), _) => either(&b.shared, &test, value.clone(), known).inspect_err(|_| b.need(formula))?,
                // A script reads no cell before it sets it, but a number it has not set is 0.
                (None, Binding::Number(_) | Binding::Surface(..)) => {
                    either(&b.shared, &test, value.clone(), Binding::Number("0".into())).inspect_err(|_| b.need(formula))?
                }
                (None, value) => value.clone(),
            }
        };
        value.set(&mut b.vars, cell)?;
    }
    if grows(&b.vars, list) && !found.iter().all(|k| had.contains(k)) {
        lengthen(b, list, &before, formula)?;
    }
    Ok(())
}

/// A list handed on as a whole has as many cells as it says.
pub(super) fn closed(b: &Builder, list: &str) -> Result<()> {
    match b.vars.get(&format!("{OPEN}{list}")) {
        Some(length) if number(length).is_err() => {
            b.need(length);
            Err("dynamic array size".into())
        }
        _ => Ok(()),
    }
}

/// Every value of a list named on its own among others, row by row. What nobody has set is 0.
pub(super) fn spread(b: &mut Builder, name: &str) -> Result<Option<Vec<String>>> {
    let name = name.trim().to_lowercase();
    let Some(size) = b.vars.get(&format!("array:{name}")).cloned() else { return Ok(None) };
    closed(b, &name)?;
    let mut values: BTreeMap<[usize; 2], String> = BTreeMap::new();
    for kind in ["", "string:"] {
        let head = format!("{kind}{name}[");
        for (key, value) in b.vars.range(head.clone()..).take_while(|(key, _)| key.starts_with(&head)) {
            let mut at = key[head.len()..].trim_end_matches(']').split("][").map(str::parse::<usize>);
            if let (Some(Ok(row)), column @ (None | Some(Ok(_))), None) = (at.next(), at.next(), at.next()) {
                let value = if kind.is_empty() { value.clone() } else { json!(value).to_string() };
                values.insert([row, column.and_then(std::result::Result::ok).unwrap_or(1)], value);
            }
        }
    }
    let mut sizes = [1, 1];
    for (dim, given) in size.split(',').enumerate().take(2) {
        // One that grows is as long as it is written.
        let written = || values.keys().map(|at| at[dim]).max().unwrap_or(0);
        sizes[dim] = given.parse::<usize>().ok().filter(|n| *n != 0).unwrap_or_else(written);
    }
    if sizes[0].saturating_mul(sizes[1]) > 4096 {
        return Err("operand limit".into());
    }
    b.steps += sizes[0] * sizes[1];
    b.step()?;
    let every = (1..=sizes[0]).flat_map(|row| (1..=sizes[1]).map(move |column| [row, column]));
    Ok(Some(every.map(|at| values.remove(&at).unwrap_or_else(|| "0".into())).collect()))
}

/// `a` where `test` holds and `c` where it does not.
pub(super) fn either(shared: &Shared, test: &str, a: Binding, c: Binding) -> Result<Binding> {
    let number = |a: String, c: String| if a == c { Ok(a) } else { shared.keep(format!("if({test},{a},{c})")) };
    match (a, c) {
        (a, c) if a == c => Ok(a),
        (Binding::Number(a), Binding::Number(c)) => number(a, c).map(Binding::Number),
        (a @ (Binding::Number(_) | Binding::Surface(..)), c @ (Binding::Number(_) | Binding::Surface(..))) => {
            let parts = |x: Binding| match x {
                Binding::Surface(value, surface) => (value, surface),
                Binding::Number(value) => (value, "0".to_owned()),
                _ => Default::default(),
            };
            let ((a, own), (c, other)) = (parts(a), parts(c));
            Ok(Binding::Surface(number(a, c)?, number(own, other)?))
        }
        (Binding::Text(a), Binding::Text(c)) if flow::worded("string:", &a, &c) => Ok(Binding::Text(expr::chosen(test))),
        (Binding::Array(size, a), Binding::Array(other, c))
            if size == other
                && a.len() == c.len()
                && a.iter().zip(&c).all(|(x, y)| (x.0, &x.1) == (y.0, &y.1) && (x.0 != "string:" || x.2 == y.2)) =>
        {
            let cells = a.into_iter().zip(c).map(|((kind, at, x), (_, _, y))| Ok((kind, at, number(x, y)?)));
            Ok(Binding::Array(size, cells.collect::<Result<_>>()?))
        }
        (Binding::Dictionary(a), Binding::Dictionary(c)) => {
            let leaves = |fields: Vec<(String, String, String)>| fields.into_iter().map(|(kind, path, x)| ((kind, path), x)).collect();
            let (a, c): (BTreeMap<_, String>, BTreeMap<_, String>) = (leaves(a), leaves(c));
            let mut fields = Vec::new();
            for key in a.keys().chain(c.keys()).collect::<BTreeSet<_>>() {
                let value = match (key.0.as_str(), a.get(key), c.get(key)) {
                    (_, Some(x), Some(y)) if x == y => x.clone(),
                    ("" | SURFACE, x, y) => number(x.cloned().unwrap_or_else(|| "0".into()), y.cloned().unwrap_or_else(|| "0".into()))?,
                    ("string:", Some(x), Some(y)) if flow::worded("string:", x, y) => expr::chosen(test),
                    ("dict:" | OPEN, x, y) => x.or(y).cloned().unwrap_or_default(),
                    _ => return Err("conditional dictionary".into()),
                };
                fields.push((key.0.clone(), key.1.clone(), value));
            }
            Ok(Binding::Dictionary(fields))
        }
        _ => Err("conditional macro return".into()),
    }
}
