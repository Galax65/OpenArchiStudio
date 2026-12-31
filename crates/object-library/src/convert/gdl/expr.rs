//! Fold constants and lower symbol-dependent expressions to the model's formula language.
use super::*;

struct Parser<'a> {
    tail: &'a str,
    b: &'a Builder,
    vars: &'a BTreeMap<String, String>,
    fuel: usize,
    /// Optional snaps can use arithmetic on known scalar names without
    /// registering formulas or changing the translation of the drawing.
    snap: bool,
    projected: bool,
    /// An index may be left to the inputs in a name ([`cells`]).
    open: bool,
    /// STR{2} can also write the extra digits to a second variable.
    outputs: Vec<(String, String)>,
}

pub(super) fn expr(b: &Builder, s: &str) -> Result<String> {
    let value = rhs(b, s)?;
    if value.starts_with('"') {
        return Err("expected numeric expression".into());
    }
    Ok(value)
}

pub(super) fn rhs(b: &Builder, s: &str) -> Result<String> {
    parser(b, s)?.complete()
}

/// Every operand ends here, most often at the end of the expression,
/// a comma or a closing bracket. Check a longer operator before its prefix.
fn operator(tail: &str) -> Option<(&'static str, u8)> {
    let starts = |word: &str| tail.get(..word.len()).is_some_and(|s| s.eq_ignore_ascii_case(word));
    Some(match tail.as_bytes() {
        [b'@', ..] => ("@", 0),
        [b'|', ..] => ("|", 1),
        [b'&', ..] => ("&", 2),
        [b'<', b'=', ..] => ("<=", 3),
        [b'>', b'=', ..] => (">=", 3),
        [b'<', b'>', ..] => ("<>", 3),
        [b'<', ..] => ("<", 3),
        [b'>', ..] => (">", 3),
        [b'=', ..] => ("=", 3),
        [b'#', ..] => ("#", 3),
        [b'+', ..] => ("+", 4),
        [b'-', ..] => ("-", 4),
        [b'*', b'*', ..] => ("**", 7),
        [b'%', ..] => ("%", 5),
        [b'*', ..] => ("*", 5),
        [b'/', ..] => ("/", 5),
        [b'^', ..] => ("^", 7),
        [b'e' | b'E', ..] if starts("exor") => ("exor", 0),
        [b'o' | b'O', ..] if starts("or") => ("or", 1),
        [b'a' | b'A', ..] if starts("and") => ("and", 2),
        [b'm' | b'M', ..] if starts("mod") => ("mod", 5),
        _ => return None,
    })
}

/// Only publish additional outputs after the whole expression has been read successfully.
pub(super) fn rhs_with_outputs(b: &mut Builder, s: &str) -> Result<String> {
    let mut p = parser(b, s)?;
    let result = p.complete()?;
    for (name, value) in p.outputs {
        Binding::Text(value).set(&mut b.vars, name)?;
    }
    Ok(result)
}

fn parser<'a>(b: &'a Builder, s: &'a str) -> Result<Parser<'a>> {
    if s.len() > 8192 {
        return Err("expression limit".into());
    }
    Ok(Parser { tail: s, b, vars: &b.vars, fuel: 1024, snap: false, projected: false, open: false, outputs: Vec::new() })
}

pub(super) fn snap_scalar(b: &Builder, s: &str) -> Option<(String, bool)> {
    let mut p = parser(b, s).ok()?;
    p.snap = true;
    p.fuel = 64;
    Some((p.complete().ok()?, p.projected))
}

/// A definition may have a name made with string addition and no comma before its first argument.
pub(super) fn prefix<'a>(b: &Builder, s: &'a str, minimum: u8) -> Result<(String, &'a str)> {
    let mut p = parser(b, s)?;
    let result = p.parse(minimum, 0)?;
    Ok((result, &s[s.len() - p.tail.len()..]))
}

pub(super) fn key(b: &Builder, s: &str) -> Result<String> {
    named(b, s, false)
}

/// The name of what is set or read, whose indices the inputs may choose.
pub(super) fn target(b: &Builder, s: &str) -> Result<String> {
    named(b, s, true)
}

/// A scalar name needing neither Unicode case folding nor subscript parsing.
pub(super) fn identifier(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.as_bytes()[0].is_ascii_digit()
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn named(b: &Builder, s: &str, open: bool) -> Result<String> {
    if identifier(s.trim()) {
        return Ok(s.trim().to_ascii_lowercase());
    }
    let s = s.to_lowercase();
    let mut p = Parser { tail: &s, b, vars: &b.vars, fuel: 128, snap: false, projected: false, open, outputs: Vec::new() };
    let k = p.variable(0, false)?;
    if !p.tail.trim().is_empty() {
        return Err("invalid assignment".into());
    }
    Ok(k)
}

/// The test that `formula` is `k`.
pub(super) fn equal(b: &Builder, formula: &str, k: i64) -> Result<String> {
    b.shared.keep(combine(formula, "=", &k.to_string())?).map(|test| b.shared.answered(test))
}

/// The test that `k` is from `least` to `most`, each with what it may come to.
pub(super) fn within(b: &Builder, k: i64, [least, most]: [(&str, &BTreeSet<i64>); 2]) -> Result<String> {
    let side = |set: &BTreeSet<i64>, holds: &dyn Fn(i64) -> bool, a: &str, c: &str| {
        let sure = set.iter().filter(|x| holds(**x)).count();
        if sure == set.len() || sure == 0 { Ok(u8::from(sure > 0).to_string()) } else { combine(a, "<=", c) }
    };
    let name = k.to_string();
    let (from, to) = (side(least.1, &|x| x <= k, least.0, &name)?, side(most.1, &|x| x >= k, &name, most.0)?);
    b.shared.keep(combine(&from, "and", &to)?).map(|test| b.shared.answered(test))
}

/// Stands around a formula inside a text, in place of the number it gives.
pub(super) const FOLLOWS: char = '\u{3}';
/// Stands around a test inside a text, in place of what the inputs choose by it.
pub(super) const CHOSEN: char = '\u{4}';

/// What stands in a text where the inputs choose one of two.
pub(super) fn chosen(shared: &Shared, test: &str, yes: &str, no: &str) -> String {
    // Refer to the arms by index so joining a branch never doubles all preceding text.
    let mut choices = shared.strings.borrow_mut();
    let i = choices.len();
    let bytes = test.len() + yes.len() + no.len();
    let total = shared.string_bytes.get().saturating_add(bytes);
    if i < MAX_NAMES && bytes <= 8192 && total <= MAX_DEFINITION {
        shared.string_bytes.set(total);
        choices.push([test.to_owned(), yes.to_owned(), no.to_owned()]);
        format!("{CHOSEN}{i}{CHOSEN}")
    } else {
        format!("{CHOSEN}!{test}{CHOSEN}")
    }
}

/// Whether nothing in a text is left to the inputs. The formulas that say what is become needs.
pub(super) fn settled(b: &Builder, text: &str) -> bool {
    for (mark, choice) in [(CHOSEN, true), (FOLLOWS, false)] {
        for formula in text.split(mark).skip(1).step_by(2) {
            if choice {
                let choices = b.shared.strings.borrow();
                let test = formula.parse::<usize>().ok().and_then(|i| choices.get(i));
                b.choose(test.map_or_else(|| formula.trim_start_matches('!'), |v| &v[0]));
            } else {
                b.need(formula.split_once(':').map_or(formula, |p| p.0));
            }
        }
    }
    !text.contains([CHOSEN, FOLLOWS])
}

/// Equality with a literal where a branch or a formatted value remains in the
/// text. Keep the tests as formulas rather than spelling out their combinations.
struct Comparison<'a> {
    b: &'a Builder,
    choices: &'a [[String; 3]],
    known: BTreeMap<(usize, String), String>,
    remaining: usize,
}

impl Comparison<'_> {
    fn bit(&self, test: &str) -> Option<String> {
        if let Ok(value) = number(test) {
            return Some(u8::from(value != 0.).to_string());
        }
        let yes_no = self.b.data["parameters"].as_array().into_iter().flatten().any(|p| p["name"] == test && p["kind"] == "yesno");
        if yes_no || algebra::is_test(test) { Some(test.into()) } else { self.b.shared.keep(format!("if({test},1,0)")).ok() }
    }

    fn inverse(&self, test: &str) -> Option<String> {
        if let Ok(value) = number(test) {
            return Some(u8::from(value == 0.).to_string());
        }
        if let Some(inner) = test.strip_prefix("not(").and_then(|s| s.strip_suffix(')')) {
            return self.bit(inner);
        }
        self.b.shared.keep(flow::negated(test)).ok()
    }

    fn choice(&mut self, id: usize, literal: &str, depth: usize) -> Option<String> {
        let key = (id, literal.to_owned());
        if let Some(value) = self.known.get(&key) {
            return Some(value.clone());
        }
        let choices = self.choices;
        let [test, yes, no] = choices.get(id)?;
        let test = self.b.shared.answered(test.clone());
        let result = if let Ok(answer) = number(&test) {
            self.equal(if answer == 0. { no } else { yes }, literal, id, depth + 1)?
        } else {
            let yes = self.equal(yes, literal, id, depth + 1)?;
            let no = self.equal(no, literal, id, depth + 1)?;
            match (yes.as_str(), no.as_str()) {
                (a, b) if a == b => yes,
                ("1", "0") => self.bit(&test)?,
                ("0", "1") => self.inverse(&test)?,
                _ => self.b.shared.keep(format!("if({test},{yes},{no})")).ok()?,
            }
        };
        self.known.insert(key, result.clone());
        Some(result)
    }

    fn equal(&mut self, text: &str, literal: &str, parent: usize, depth: usize) -> Option<String> {
        if depth > 32 {
            return None;
        }
        self.remaining = self.remaining.checked_sub(1 + text.len())?;
        let Some(first) = text.find([CHOSEN, FOLLOWS]) else { return Some(u8::from(text == literal).to_string()) };
        let last = text.rfind([CHOSEN, FOLLOWS])?;
        if first == last {
            return None;
        }
        let Some(needle) = literal.strip_prefix(&text[..first]).and_then(|s| s.strip_suffix(&text[last + 1..])) else {
            return Some("0".into());
        };
        let mut rest = &text[first..=last];
        let mut conditions = BTreeSet::new();
        let mut unknown = false;
        while let Some(mark) = rest.chars().next() {
            if !matches!(mark, CHOSEN | FOLLOWS) {
                return needle.is_empty().then(|| "0".to_owned());
            }
            let (field, tail) = rest[1..].split_once(mark)?;
            // A nonempty match across fields would need the lengths of all possible prefixes.
            if !needle.is_empty() && !tail.is_empty() {
                return None;
            }
            rest = tail;
            let test = if mark == CHOSEN {
                let id = field.parse::<usize>().ok().filter(|id| *id < parent)?;
                self.choice(id, needle, depth)?
            } else {
                // A separate accuracy field can be empty, as can the main part of a split
                // fraction under one inch. Plain text inputs also have no minimum length.
                let known = field.split_once(':').is_some_and(|(value, spec)| {
                    !value.is_empty()
                        && !spec.ends_with(":extra")
                        && !spec.contains("*7")
                        && openarchistudio_oas::number::dimension(spec, 0.).is_ok_and(|s| !s.is_empty())
                });
                if needle.is_empty() && known {
                    return Some("0".into());
                }
                unknown = true;
                continue;
            };
            if test == "0" {
                return Some(test);
            }
            if test != "1" {
                conditions.insert(test);
            }
        }
        if unknown {
            return None;
        }
        let mut result = "1".to_string();
        for condition in conditions {
            result = if result == "1" { condition } else { self.b.shared.keep(format!("and({result},{condition})")).ok()? };
        }
        Some(result)
    }
}

fn compare(b: &Builder, a: &str, op: &str, c: &str) -> Option<String> {
    if b.shared.structural || !matches!(op, "=" | "#" | "<>") || !a.starts_with('"') || !c.starts_with('"') {
        return None;
    }
    let (a, c) = (string(a).ok()?, string(c).ok()?);
    let (text, literal) = match (a.contains([CHOSEN, FOLLOWS]), c.contains([CHOSEN, FOLLOWS])) {
        (true, false) => (a, c),
        (false, true) => (c, a),
        _ => return None,
    };
    let choices = b.shared.strings.borrow();
    let mut comparison = Comparison { b, choices: &choices, known: BTreeMap::new(), remaining: 8192 };
    let equal = comparison.equal(&text, &literal, usize::MAX, 0)?;
    if op == "=" { Some(equal) } else { comparison.inverse(&equal) }
}

/// A text in quotes at the start of `source`, and what follows it.
pub(super) fn quoted(source: &str) -> Option<(&str, &str)> {
    let source = source.trim_start();
    let quote = source.chars().next().filter(|c| matches!(c, '"' | '\'' | '\u{60}'))?;
    source[1..].split_once(quote)
}

/// About how wide a text is in letters `size` high, in the units of `size`. What the inputs write in it counts as four digits.
pub(super) fn width(shared: &Shared, text: &str, size: &str) -> Result<String> {
    let mut letters = String::new();
    for (i, part) in text.split([CHOSEN, FOLLOWS]).enumerate() {
        letters.push_str(if i % 2 == 0 { part } else { "0000" });
    }
    let em: f64 = letters
        .chars()
        .map(|c| match c {
            'i' | 'j' | 'l' | '\'' | '|' => 0.22,
            ' ' | '.' | ',' | ':' | ';' | '!' | '/' | '\\' | 't' | 'f' | 'I' | '[' | ']' => 0.28,
            '(' | ')' | '-' | 'r' | '\u{60}' => 0.33,
            'm' | 'w' | 'M' | 'W' | '%' | '@' | 'ж' | 'м' | 'ш' | 'щ' | 'ю' | 'Ж' | 'М' | 'Ш' | 'Щ' | 'Ю' => 0.85,
            c if c.is_uppercase() => 0.7,
            _ => 0.55,
        })
        .sum();
    // The size of a letter is that of a capital, about 0.72 of the em.
    shared.keep(frame::scale(size, em / 0.72))
}

/// What SPLIT reads of a text until something does not fit: `%s` words, `%n` numbers and the text between them.
pub(super) fn split(text: &str, format: &str) -> Vec<Binding> {
    enum Token<'a> {
        Word,
        Number,
        Same(&'a str),
    }
    let mut tokens = Vec::new();
    let mut rest = format;
    while !rest.is_empty() {
        let found = [("%s", false), ("%^n", true), ("%n", true)]
            .into_iter()
            .filter_map(|(mark, number)| Some((rest.find(mark)?, mark, number)))
            .min();
        let (at, mark, number) = found.unwrap_or((rest.len(), "", false));
        if !rest[..at].trim().is_empty() {
            tokens.push(Token::Same(rest[..at].trim()));
        }
        if !mark.is_empty() {
            tokens.push(if number { Token::Number } else { Token::Word });
        }
        rest = &rest[at + mark.len()..];
    }
    let numeric = |s: &str| {
        let sign = usize::from(s.starts_with(['-', '+']));
        let digits = s[sign..].find(|c: char| !c.is_ascii_digit() && c != '.').map_or(s.len(), |n| n + sign);
        s[..digits].parse::<f64>().ok().filter(|x| x.is_finite()).map(|x| (x, digits))
    };
    let (mut rest, mut parts) = (text, Vec::new());
    for (i, token) in tokens.iter().enumerate() {
        rest = rest.trim_start();
        match token {
            Token::Same(text) => match rest.strip_prefix(text) {
                Some(after) => rest = after,
                None => break,
            },
            Token::Number => {
                let Some((value, length)) = numeric(rest) else { break };
                parts.push(Binding::Number(value.to_string()));
                rest = &rest[length..];
            }
            Token::Word => {
                if rest.is_empty() {
                    break;
                }
                // It ends where what comes next can begin, or at a space.
                let whole = rest.find(char::is_whitespace).unwrap_or(rest.len());
                let next = |at: usize| match tokens.get(i + 1) {
                    Some(Token::Number) => numeric(&rest[at..]).is_some(),
                    Some(Token::Same(text)) => rest[at..].starts_with(text),
                    _ => false,
                };
                let end = rest[..whole].char_indices().map(|(at, _)| at).skip(1).find(|at| next(*at)).unwrap_or(whole);
                parts.push(Binding::Text(rest[..end].to_owned()));
                rest = &rest[end..];
            }
        }
    }
    parts
}

/// The least or the greatest of values already read.
pub(super) fn extreme(b: &Builder, name: &str, values: &[String]) -> Result<String> {
    let mut values = values.iter();
    let mut found = values.next().ok_or("no values to compare")?.clone();
    for value in values {
        found = match (number(&found), number(value)) {
            (Ok(x), Ok(y)) => if name == "min" { x.min(y) } else { x.max(y) }.to_string(),
            _ if found == *value => found,
            _ => b.shared.keep(format!("{name}({found},{value})"))?,
        };
    }
    Ok(found)
}

fn checked(x: f64) -> Result<String> {
    if x.is_finite() && x.abs() < 1e100 { Ok(x.to_string()) } else { Err("non-finite result".into()) }
}

pub(super) fn combine(a: &str, op: &str, b: &str) -> Result<String> {
    if a.starts_with('"') != b.starts_with('"') {
        // Text is never a number.
        return match op {
            "=" => Ok("0".into()),
            "#" | "<>" => Ok("1".into()),
            // Nothing but a text is ever added to one: a name nobody has set stands for an empty one.
            "+" if b == "0" => Ok(a.to_owned()),
            "+" if a == "0" => Ok(b.to_owned()),
            _ => Err("text used as a number".into()),
        };
    }
    if a.starts_with('"') {
        let (x, y) = (string(a)?, string(b)?);
        if op == "+" {
            return limited(json!(x + &y).to_string());
        }
        let result = match op {
            "=" => x == y,
            "#" | "<>" => x != y,
            ">" => x > y,
            "<" => x < y,
            ">=" => x >= y,
            "<=" => x <= y,
            _ => return Err("unsupported text operator".into()),
        };
        return Ok(u8::from(result).to_string());
    }
    let text = match (number(a), number(b)) {
        (Ok(x), Ok(y)) => checked(match op {
            "+" => x + y,
            "-" => x - y,
            "*" => x * y,
            "/" => x / y,
            "^" => x.powf(y),
            "mod" => x - y * (x / y).floor(),
            "exor" => f64::from((x != 0.) != (y != 0.)),
            "<" => f64::from(x < y),
            ">" => f64::from(x > y),
            "<=" => f64::from(x <= y),
            ">=" => f64::from(x >= y),
            "=" => f64::from(x == y),
            "#" | "<>" => f64::from(x != y),
            "and" => f64::from(x != 0. && y != 0.),
            "or" => f64::from(x != 0. || y != 0.),
            _ => return Err("operator".into()),
        })?,
        _ if a == "0" && matches!(op, "*" | "/") || b == "0" && op == "*" => "0".into(),
        _ if let Some(x) = algebra::together(a, if op == "+" { 1. } else { -1. }, b)
            && matches!(op, "+" | "-" | "<" | ">" | "<=" | ">=" | "=" | "#" | "<>") =>
        {
            return combine(&checked(x)?, op, "0");
        }
        _ => match op {
            "+" | "-" if b == "0" => a.to_owned(),
            "+" if a == "0" => b.to_owned(),
            "*" | "/" if b == "1" => a.to_owned(),
            "*" if a == "1" => b.to_owned(),
            "and" if a == "0" || b == "0" => "0".into(),
            "or" if a == "1" || b == "1" => "1".into(),
            "and" if number(a).is_ok() && algebra::is_test(b) => b.to_owned(),
            "and" if number(b).is_ok() && algebra::is_test(a) => a.to_owned(),
            "or" if a == "0" && algebra::is_test(b) => b.to_owned(),
            "or" if b == "0" && algebra::is_test(a) => a.to_owned(),
            "exor" => format!("not(if({a},1,0)=if({b},1,0))"),
            "mod" => format!("(({a})-({b})*rounddown(({a})/({b})))"),
            "and" | "or" => format!("{op}({a},{b})"),
            "#" | "<>" => format!("not(({a})=({b}))"),
            _ => format!("({a}){op}({b})"),
        },
    };
    limited(text)
}

// Parse only a complete inch literal. Never consume part of an ordinary
// division or confuse the feet/inch separator with subtraction.
fn inches(whole: f64, suffix: &str) -> Option<(f64, &str)> {
    let (base, numerator, rest) = if let Some(tail) = suffix.strip_prefix(' ') {
        let n = tail.bytes().take_while(u8::is_ascii_digit).count();
        (whole, number(&tail[..n]).ok()?, &tail[n..])
    } else {
        (0., whole, suffix)
    };
    if let Some(tail) = rest.strip_prefix('/') {
        let n = tail.bytes().take_while(u8::is_ascii_digit).count();
        return Some((base + numerator / number(&tail[..n]).ok()?, tail[n..].strip_prefix('"')?));
    }
    Some((whole, suffix.strip_prefix('"')?))
}

/// Both outputs of one STR, as literals or as formatted fields of one live value.
/// If the format itself is a choice, apply it separately on each side before joining.
fn formatted(b: &Builder, spec: &str, value: &str, extra: bool, budget: &mut usize) -> Result<[String; 2]> {
    use openarchistudio_oas::number::dimension;
    if *budget == 0 || spec.len() > 1024 {
        return Err("STR format choice limit".into());
    }
    *budget -= 1;
    if let Some((head, rest)) = spec.split_once(CHOSEN) {
        let (id, tail) = rest.split_once(CHOSEN).ok_or("invalid STR choice")?;
        let [test, yes, no] =
            id.parse::<usize>().ok().and_then(|i| b.shared.strings.borrow().get(i).cloned()).ok_or("unresolved STR choice")?;
        let mut branch = |part: &str| formatted(b, &format!("{head}{part}{tail}"), value, extra, budget);
        if let Some(answer) = cases::settled(&b.shared, &b.guard, &test) {
            return branch(if answer == 0. { &no } else { &yes });
        }
        let yes = branch(&yes)?;
        let no = branch(&no)?;
        return Ok(std::array::from_fn(|i| if yes[i] == no[i] { yes[i].clone() } else { chosen(&b.shared, &test, &yes[i], &no[i]) }));
    }
    if spec.contains(FOLLOWS) {
        settled(b, spec);
        return Err("dynamic STR format".into());
    }
    if spec.contains(':') || value.starts_with('"') {
        return Err("invalid STR argument".into());
    }
    let spec = if spec.is_empty() { "%.3m" } else { spec };
    let write = |spec: &str| -> Result<String> {
        if let Ok(n) = number(value) {
            return dimension(spec, n);
        }
        dimension(spec, 0.)?;
        Ok(format!("{FOLLOWS}{value}:{spec}{FOLLOWS}"))
    };
    let text = write(spec)?;
    let additional = if extra && ["*1", "*2", "*3", "*4", "*7"].iter().any(|flag| spec.contains(flag)) {
        write(&format!("{spec}:extra"))?
    } else {
        String::new()
    };
    Ok([text, additional])
}

impl<'a> Parser<'a> {
    fn complete(&mut self) -> Result<String> {
        let result = self.parse(0, 0)?;
        if !self.tail.trim().is_empty() {
            return Err(format!("untranslated expression near {}", short(self.tail)));
        }
        Ok(result)
    }

    fn str_value(&mut self, depth: u8) -> Result<String> {
        let separate = self.eat("{2}");
        if !self.eat("(") {
            return Err("expected STR arguments".into());
        }
        let first = self.parse(0, depth + 1)?;
        if !self.eat(",") {
            return Err("missing STR value".into());
        }
        let second = self.parse(0, depth + 1)?;
        let (spec, value, output) = if first.starts_with('"') {
            let out = if separate && self.eat(",") { Some(self.variable(depth + 1, true)?) } else { None };
            (string(&first)?, second, out)
        } else {
            if separate || !self.eat(",") {
                return Err("missing STR decimals".into());
            }
            let third = self.parse(0, depth + 1)?;
            let known = |text: &str| {
                number(text).ok().or_else(|| cases::settled(&self.b.shared, &self.b.guard, text)).ok_or_else(|| {
                    self.b.need(text);
                    "dynamic STR precision"
                })
            };
            let (width, decimals) = (known(&second)?, known(&third)?);
            if width.fract() != 0.
                || decimals.fract() != 0.
                || width.abs() > 100.
                || !(0.0..=20.).contains(&decimals)
                || decimals >= width.abs()
            {
                return Err("unsupported STR format".into());
            }
            (format!("%{}.{}", width as i32, decimals as usize), first, None)
        };
        if !self.eat(")") {
            return Err("unsupported STR output".into());
        }
        let [text, extra] = formatted(self.b, &spec, &value, output.is_some(), &mut 63)?;
        if let Some(output) = output {
            self.outputs.push((output, extra));
        }
        Ok(json!(text).to_string())
    }
    fn eat(&mut self, token: &str) -> bool {
        if let Some(tail) = self.tail.trim_start().strip_prefix(token) {
            self.tail = tail;
            true
        } else {
            false
        }
    }

    fn keep(&self, formula: String) -> Result<String> {
        if self.snap { limited(formula) } else { self.b.shared.keep(formula) }
    }

    /// A name, with the index or the field it is read by. A field of what is no dictionary only when `any`.
    fn variable(&mut self, depth: u8, any: bool) -> Result<String> {
        self.tail = self.tail.trim_start();
        let name = self.tail.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or_default();
        if name.is_empty() || name.len() > 128 || name.starts_with(|c: char| c.is_ascii_digit()) {
            return Err("expected variable".into());
        }
        self.tail = &self.tail[name.len()..];
        let mut key = name.to_lowercase();
        // The place of a part went by short names once.
        if matches!(key.as_str(), "x" | "y" | "z")
            && let Some(tail) = self.tail.strip_prefix('~')
        {
            key = format!("symb_pos_{key}");
            self.tail = tail;
        }
        let (mut indices, mut field_of) = (0, false);
        loop {
            if self.eat(".") {
                if !any && !self.vars.contains_key(&format!("dict:{}", name.to_lowercase())) {
                    return Err(format!("undeclared dictionary {}", short(name)));
                }
                let field = self.tail.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or_default();
                if field.is_empty() || field.starts_with(|c: char| c.is_ascii_digit()) {
                    return Err("invalid dictionary key".into());
                }
                key.push('.');
                key.push_str(&field.to_lowercase());
                if key.len() > 255 {
                    return Err("dictionary path limit".into());
                }
                self.tail = &self.tail[field.len()..];
                (indices, field_of) = (0, true);
                continue;
            }
            if !self.eat("[") {
                break;
            }
            indices += 1;
            if indices > 2 || indices > 1 && field_of {
                return Err("invalid array dimensions".into());
            }
            let open = std::mem::take(&mut self.open);
            let index = self.parse(0, depth + 1)?;
            self.open = open;
            if open && number(&index).is_err() && !index.starts_with('"') {
                if !self.eat("]") {
                    return Err("invalid array index".into());
                }
                key.push_str(&format!("[{0}{index}{0}]", cells::INDEX));
                continue;
            }
            let i = self.b.fixed::<usize>(&index, "dynamic array index")?;
            // A list in a dictionary has no first cell before its first. It reads as nothing.
            if !self.eat("]") || !(usize::from(!field_of)..=65536).contains(&i) {
                return Err("invalid array index".into());
            }
            key.push_str(&format!("[{i}]"));
        }
        Ok(key)
    }

    /// The functions of text, which count characters from one.
    fn text(&self, name: &str, args: &[String]) -> Result<String> {
        let made = |text: String| limited(json!(text).to_string());
        if !args.iter().all(|text| !text.starts_with('"') || string(text).is_ok_and(|text| settled(self.b, &text))) {
            return Err("text that follows the inputs taken apart".into());
        }
        match (name, args) {
            ("strlen", [text]) => Ok(string(text)?.chars().count().to_string()),
            ("strtoupper", [text]) => made(string(text)?.to_uppercase()),
            ("strtolower", [text]) => made(string(text)?.to_lowercase()),
            ("strtrim", [text]) => made(string(text)?.trim().to_owned()),
            ("strstr", [text, part, ..]) => {
                let (text, part) = (string(text)?, string(part)?);
                let whole = args.get(2).is_some_and(|flag| flag == "1");
                let (text, part) = if whole { (text.to_lowercase(), part.to_lowercase()) } else { (text, part) };
                Ok(text.find(&part).map_or(0, |at| text[..at].chars().count() + 1).to_string())
            }
            ("strsub", [text, from, count]) => {
                let place = |v: &str| self.b.fixed::<f64>(v, "dynamic text").map(|x| x.max(0.) as usize);
                let (from, count) = (place(from)?.max(1), place(count)?);
                made(string(text)?.chars().skip(from - 1).take(count).collect())
            }
            _ => Err(format!("invalid {name}")),
        }
    }

    fn atom(&mut self, depth: u8) -> Result<String> {
        self.tail = self.tail.trim_start();
        if let Some(quote @ ('"' | '\'' | '\u{60}')) = self.tail.chars().next() {
            if self.snap {
                return Err("text in snap".into());
            }
            let (inner, tail) = self.tail[1..].split_once(quote).ok_or("unclosed text")?;
            self.tail = tail;
            return limited(json!(inner).to_string());
        }
        if self.eat("(") {
            let x = self.parse(0, depth + 1)?;
            if !self.eat(")") {
                return Err("missing closing parenthesis".into());
            }
            return Ok(x);
        }
        if self.eat("-") {
            let v = self.parse(8, depth + 1)?;
            return self.keep(combine("0", "-", &v)?);
        }
        if self.eat("+") {
            return self.parse(8, depth + 1);
        }
        if self.tail.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            let mut n = 0;
            let mut exponent = false;
            for (i, c) in self.tail.char_indices() {
                if matches!(c, 'e' | 'E') && !exponent {
                    exponent = true
                } else if !(c.is_ascii_digit()
                    || c == '.'
                    || (matches!(c, '+' | '-') && i > 0 && self.tail.as_bytes()[i - 1].eq_ignore_ascii_case(&b'e')))
                {
                    break;
                }
                n = i + 1;
            }
            let x = number(&self.tail[..n])?;
            self.tail = &self.tail[n..];
            if let Some((inch, rest)) = inches(x, self.tail) {
                self.tail = rest;
                return checked(inch * 0.0254);
            }
            if let Some(rest) = self.tail.strip_prefix('\'') {
                self.tail = rest;
                if let Some(tail) =
                    Some(rest.strip_prefix('-').unwrap_or(rest)).filter(|tail| tail.starts_with(|c: char| c.is_ascii_digit()))
                {
                    let n = tail.bytes().take_while(|c| c.is_ascii_digit() || *c == b'.').count();
                    if let Ok(whole) = number(&tail[..n])
                        && let Some((inch, after)) = inches(whole, &tail[n..])
                    {
                        self.tail = after;
                        return checked((x * 12. + inch) * 0.0254);
                    }
                }
                return checked(x * 0.3048);
            }
            return checked(x);
        }
        if self.snap {
            let name = self.tail.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or_default();
            if !identifier(name) {
                return Err("invalid snap variable".into());
            }
            self.tail = &self.tail[name.len()..];
            let name = name.to_ascii_lowercase();
            // These projections are total, bounded and do not touch the
            // parameter buffer. Do not enter the normal function evaluator.
            if matches!(name.as_str(), "sin" | "cos") && self.eat("(") {
                let argument = self.parse(0, depth + 1)?;
                if !self.eat(")") {
                    return Err("invalid snap projection".into());
                }
                self.projected = true;
                if let Some(angle) = numeric(&argument) {
                    let angle = angle.to_radians();
                    return checked(if name == "sin" { angle.sin() } else { angle.cos() });
                }
                return self.keep(format!("{name}({argument})"));
            }
            if tagged(self.vars, "string:", &name).is_none()
                && let Some(value) = self.vars.get(&name)
            {
                return Ok(value.clone());
            }
            return Err("unresolved snap variable".into());
        }
        let loose = {
            let head = self.tail.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or_default();
            self.tail[head.len()..].trim_start().starts_with(['.', '[', '~']) && self.b.vars.never_set(&head.to_lowercase())
        };
        let open = std::mem::replace(&mut self.open, true);
        let name = self.variable(depth, loose);
        self.open = open;
        let name = name?;
        if name == "not" {
            // NOT(x) is a function. In NOT(flag) * width, multiplication
            // belongs to the caller, even if width is a constant.
            let v = self.parse(if self.tail.trim_start().starts_with('(') { 8 } else { 3 }, depth + 1)?;
            if let Ok(x) = number(&v) {
                return Ok(u8::from(x == 0.).to_string());
            }
            return self.keep(format!("not({v})")).map(|test| self.b.shared.answered(test));
        }
        let name = match name.as_str() {
            "atn" => "atan".into(),
            "sqr" => "sqrt".into(),
            "acs" => "acos".into(),
            "asn" => "asin".into(),
            _ => name,
        };
        if name == "str" {
            return self.str_value(depth);
        }
        if self.eat("(") {
            if name == "ntr" {
                let depth = self.vars.get("ntr").cloned().unwrap_or_else(|| "0".into());
                return if self.eat(")") { Ok(depth) } else { Err("invalid NTR".into()) };
            }
            if name == "haskey" {
                let key = self.variable(depth + 1, true)?;
                if !key.contains('.') || !self.eat(")") {
                    return Err("invalid HASKEY".into());
                }
                return Ok(u8::from(has_field(self.vars, &key)).to_string());
            }
            if matches!(name.as_str(), "strlen" | "strstr" | "strsub" | "strtoupper" | "strtolower" | "strtrim") {
                let mut args = vec![self.parse(0, depth + 1)?];
                while self.eat(",") {
                    args.push(self.parse(0, depth + 1)?);
                }
                if !self.eat(")") {
                    return Err("unclosed function".into());
                }
                return self.text(&name, &args);
            }
            if name == "ind" {
                let kind = self.variable(depth + 1, true)?;
                let named = self.eat(",").then(|| self.parse(0, depth + 1)).transpose()?;
                let named = named.filter(|_| self.eat(")")).ok_or("invalid IND")?;
                if kind == "material"
                    && let Ok(label) = string(&named)
                    && let Some(index) = self.vars.get(&super::materials::key(&label))
                {
                    return Ok(index.clone());
                }
                // Other attributes of a standalone library have no project index here.
                return Ok("0".into());
            }
            if name == "stw" {
                let source = self.tail;
                let text = self.parse(0, depth + 1)?;
                let input = source.get(..source.len().saturating_sub(self.tail.len()));
                if !self.eat(")") {
                    return Err("unclosed function".into());
                }
                let size = self.vars.get(super::STYLE).map_or("3", String::as_str);
                let text = if text.starts_with('"') { string(&text)? } else { format!("{FOLLOWS}{text}{FOLLOWS}") };
                if let Some(value) = input.and_then(|s| super::labels::measured_input(self.b, s, &text)) {
                    return Ok(value);
                }
                self.b.lettering.estimated_width.set(true);
                return super::labels::measure::string_width(&self.b.shared, &text, size);
            }
            if matches!(name.as_str(), "vardim1" | "vardim2") {
                let key = self.variable(depth + 1, true)?;
                if !self.eat(")") {
                    return Err("invalid VARDIM".into());
                }
                let dim = usize::from(name == "vardim2");
                let sizes = self.vars.get(&format!("array:{key}"));
                if dim == 0
                    && sizes.is_none_or(|sizes| sizes.split(',').next() == Some("0"))
                    && let Some(length) = self.vars.get(&format!("{}{key}", cells::OPEN))
                {
                    return Ok(length.clone());
                }
                if sizes.is_none() && key.contains('.') {
                    // A dictionary entry can be an array of dictionaries.
                    // It grows by assignment without a preceding DIM.
                    let mut high = 0usize;
                    for prefix in FIELDS {
                        let head = format!("{prefix}{key}[");
                        for (name, _) in descendants(self.vars, head.clone()) {
                            if let Some((index, _)) = name[head.len()..].split_once(']') {
                                high = high.max(index.parse::<usize>().map_err(|_| "invalid dictionary index")?);
                            }
                        }
                    }
                    if high > 0 {
                        return Ok(if dim == 0 { high } else { 0 }.to_string());
                    }
                }
                // What nothing has made a list has no size.
                let Some(sizes) = sizes else {
                    self.unavailable(&key, true);
                    return Ok("0".into());
                };
                // The second dimension may itself be a conditional expression.
                let Some(declared) = sizes.splitn(2, ',').nth(dim) else { return Ok("0".into()) };
                if declared != "0" {
                    return Ok(declared.into());
                }
                let prefix = format!("{key}[");
                let high = self
                    .vars
                    .keys()
                    .filter_map(|s| {
                        let cell = s.strip_prefix("string:").unwrap_or(s);
                        cell.strip_prefix(&prefix)?.split("][").nth(dim)?.trim_end_matches(']').parse::<usize>().ok()
                    })
                    .max()
                    .unwrap_or(0);
                return Ok(high.to_string());
            }
            if !matches!(
                name.as_str(),
                "abs"
                    | "sqrt"
                    | "sin"
                    | "cos"
                    | "tan"
                    | "asin"
                    | "acos"
                    | "atan"
                    | "min"
                    | "max"
                    | "sgn"
                    | "int"
                    | "ceil"
                    | "exp"
                    | "log"
                    | "lgt"
                    | "round_int"
                    | "fra"
                    | "rnd"
                    | "bittest"
                    | "bitset"
            ) {
                return Err(format!("unsupported function {name}"));
            }
            let mut args = vec![self.parse(0, depth + 1)?];
            while self.eat(",") {
                args.push(self.parse(0, depth + 1)?)
            }
            if !self.eat(")") {
                return Err("unclosed function".into());
            }
            if name == "bittest" || name == "bitset" {
                if args.len() != 2 && (name != "bitset" || args.len() != 3) {
                    return Err("invalid bit operation".into());
                }
                let bit = args[1].parse::<u32>().ok().filter(|n| *n < 32).ok_or("invalid bit number")?;
                let a = &args[0];
                let test = if let Ok(x) = a.parse::<i32>() {
                    ((x >> bit) & 1).to_string()
                } else {
                    let m = 1_u64 << bit;
                    format!("(rounddown(({a})/{m})-2*rounddown(({a})/{}))", m * 2)
                };
                if name == "bittest" {
                    return self.keep(test);
                }
                let val = args.get(2).map_or("1", String::as_str);
                if let (Ok(x), Ok(v)) = (a.parse::<i32>(), val.parse::<i32>()) {
                    return Ok((if v == 0 { x & !(1 << bit) } else { x | (1 << bit) }).to_string());
                }
                if bit == 31 {
                    return Err("dynamic sign bit".into());
                }
                return self.keep(format!("(({a})+{}*(if({val},1,0)-{test}))", 1_u64 << bit));
            }
            if name == "rnd" && args.len() == 1 {
                // An object looks the same each time it is drawn, so chance takes the middle.
                return self.keep(combine(&args[0], "/", "2")?);
            }
            if args.len() != 1 && name != "min" && name != "max" {
                return Err("invalid function arguments".into());
            }
            // Fold source constants before deciding whether an array index,
            // transform or loop is dynamic. GDL measures angles in degrees.
            if let Ok(values) = args.iter().map(|s| number(s)).collect::<Result<Vec<_>>>() {
                let first = values[0];
                return checked(match name.as_str() {
                    "min" => values.into_iter().fold(first, f64::min),
                    "max" => values.into_iter().fold(first, f64::max),
                    "int" => first.floor(),
                    "ceil" => first.ceil(),
                    "exp" => first.exp(),
                    "log" => first.ln(),
                    "lgt" => first.log10(),
                    "round_int" => first.round(),
                    "fra" => first - first.floor(),
                    "abs" => first.abs(),
                    "sqrt" => first.sqrt(),
                    "sgn" => {
                        if first == 0. {
                            0.
                        } else {
                            first.signum()
                        }
                    }
                    "sin" => first.to_radians().sin(),
                    "cos" => first.to_radians().cos(),
                    "tan" => first.to_radians().tan(),
                    "asin" => first.asin().to_degrees(),
                    "acos" => first.acos().to_degrees(),
                    "atan" => first.atan().to_degrees(),
                    _ => return Err(format!("unsupported function {name}")),
                });
            }
            if name == "sgn" {
                let a = &args[0];
                return self.keep(format!("if(({a})>0,1,if(({a})<0,-1,0))"));
            }
            if name == "ceil" {
                return self.keep(format!("(0-rounddown(0-({})))", args[0]));
            }
            if matches!(name.as_str(), "exp" | "log" | "lgt") {
                self.b.need(&args[0]);
                return Err(format!("dynamic {name}"));
            }
            if name == "fra" {
                return self.keep(format!("(({})-rounddown({}))", args[0], args[0]));
            }
            // Of two that stay as far apart, the same one is always it.
            if let ("min" | "max", [a, c]) = (name.as_str(), args.as_slice())
                && let Some(apart) = algebra::together(a, -1., c)
            {
                return Ok(if (apart < 0.) == (name == "min") { a.clone() } else { c.clone() });
            }
            let name = match name.as_str() {
                "int" => "rounddown",
                "round_int" => "round",
                name => name,
            };
            return self.keep(format!("{name}({})", args.join(",")));
        }
        let either = |test: &str, a: String, c: String| match (a.starts_with('"'), c.starts_with('"')) {
            (true, true) if flow::worded("string:", &string(&a)?, &string(&c)?) => {
                Ok(json!(chosen(&self.b.shared, test, &string(&a)?, &string(&c)?)).to_string())
            }
            (false, false) => self.keep(format!("if({test},{a},{c})")),
            _ => Err("dynamic array index".into()),
        };
        cells::read(self.b, &name, &|name| self.value(name), &either)
    }

    /// Called only on reads that already have a zero fallback. The component
    /// context belongs to a particular macro invocation, so check the bindings
    /// here, before restoring the caller's variables. A local list can have
    /// empty cells or no rows without using a host global.
    fn unavailable(&self, name: &str, extent: bool) {
        const LISTS: &[(&str, &[&str])] = &[
            (
                "stair",
                &[
                    "stair_tread_geometry",
                    "stair_tread_flags",
                    "stair_riser_geometry",
                    "stair_riser_flags",
                    "stair_structure_geometry",
                    "stair_structure_flags",
                    "stair2d_layout_types",
                    "stair2d_polylines_geom",
                    "stair2d_polylines_flags",
                    "stair2d_struct_attributes",
                    "stair2d_description_position",
                    "stair2d_full_walkline_geom",
                ],
            ),
            (
                "railing",
                &[
                    "rail_polyline_geometry",
                    "rail_segment_flags",
                    "rail_cuts",
                    "railingpanel_geometry",
                    "railingpanel_flags",
                    "railingpost_segment_cuts",
                ],
            ),
            ("curtain wall", &["cwframe_bottom_cutplane", "cwframe_top_cutplane"]),
            ("wall", &["wall_skins_params"]),
        ];
        const VALUES: &[(&str, &[&str])] = &[
            ("stair", &["tread_thickness", "riser_height", "stair2d_currstory_location", "stair2d_visibility", "stair2d_customdisplay"]),
            ("railing", &["rail_type", "railingpanel_type", "railingpost_type"]),
            ("curtain wall", &["cwframe_bottom_cuttype", "cwframe_top_cuttype"]),
            ("wall", &["wall_comps_name"]),
            ("model view options", &["glob_mvo_cwframe_detlevel", "glob_mvo_stair_floor_plan_comp", "glob_mvo_stair_floor_plan_opt"]),
        ];
        if self.snap || self.b.component.get().is_some() || name.contains('.') {
            return;
        }
        let root = name.split_once('[').map_or(name, |(base, _)| base);
        let values = if extent || root != name { &[] } else { VALUES };
        for &(source, keys) in LISTS.iter().chain(values) {
            if let Some(&key) = keys.iter().find(|&&k| k == root) {
                if !self.b.vars.known.contains(key)
                    && !self.b.vars.initially_zero.contains(key)
                    && !self.vars.contains_key(key)
                    && ["string:", "dict:", "array:", cells::OPEN].iter().all(|tag| tagged(self.vars, tag, key).is_none())
                {
                    self.b.component.set(Some((source, key)));
                }
                return;
            }
        }
    }

    /// What a name stands for.
    fn value(&self, name: &str) -> Result<String> {
        if name == "glob_modpar_name"
            && let Some(edited) = self.vars.get(settings::EDITING)
        {
            return limited(json!(edited).to_string());
        }
        if let Some(text) = tagged(self.vars, "string:", name) {
            // Two different group handles cannot be used as one. A replay
            // of the selecting branch gives this read its concrete handle.
            if text.starts_with('\u{1}') && !settled(self.b, text) {
                return Err("group the inputs choose".into());
            }
            return limited(json!(text).to_string());
        }
        match name {
            "pi" => Ok(std::f64::consts::PI.to_string()),
            "true" => Ok("1".into()),
            "false" => Ok("0".into()),
            _ => match self.vars.get(name) {
                Some(value) => Ok(value.clone()),
                None if name.contains("[0]") => Ok("0".into()),
                None if self.b.vars.never_set(name.split(['.', '[']).next().unwrap_or(name)) => {
                    if let Some(value) = self.b.lettering.placement_default(name) {
                        return Ok(value);
                    }
                    if self.b.vars.initially_zero.contains(name) {
                        return Ok("0".into());
                    }
                    self.unavailable(name, false);
                    if let Some(local) = settings::unknown_scalar(self.b, name) {
                        return Ok(local);
                    }
                    self.b.unset.borrow_mut().insert(name.to_owned());
                    Ok("0".into())
                }
                None => Err(format!("unknown variable {}", short(name))),
            },
        }
    }

    /// Every placement in the group has a GUID, but the strings themselves
    /// can differ. Only comparisons to an empty or null ID have a known
    /// answer. Never substitute one instance's ID for the rest.
    fn assigned_test(&mut self) -> Option<String> {
        const KEY: &str = "glob_intguid";
        let text = self.tail.trim_start();
        if !text.get(..KEY.len())?.eq_ignore_ascii_case(KEY) {
            return None;
        }
        let rest = text[KEY.len()..].trim_start();
        let op = ["=", "<>", "#"].into_iter().find(|op| rest.starts_with(*op))?;
        let (null, tail) = quoted(&rest[op.len()..])?;
        let next = tail.trim_start();
        if !matches!(null, "" | "{00000000-0000-0000-0000-000000000000}")
            || !(next.is_empty()
                || next.starts_with([')', ',', '|', '&', '@'])
                || ["and", "or", "exor"].iter().any(|op| next.get(..op.len()).is_some_and(|word| word.eq_ignore_ascii_case(op))))
        {
            return None;
        }
        self.tail = tail;
        Some(u8::from(op != "=").to_string())
    }

    fn parse(&mut self, minimum: u8, depth: u8) -> Result<String> {
        if depth > 32 || self.fuel == 0 {
            return Err("expression complexity limit".into());
        }
        self.fuel -= 1;
        let mut a = if !self.snap
            && self.b.vars.assigned
            && minimum <= 3
            && let Some(test) = self.assigned_test()
        {
            test
        } else {
            self.atom(depth)?
        };
        loop {
            let tail = self.tail.trim_start();
            let Some((op, level)) = operator(tail) else { break };
            if level < minimum {
                break;
            }
            if self.snap && !matches!(op, "+" | "-" | "*" | "/") {
                return Err("invalid snap operator".into());
            }
            self.tail = &tail[op.len()..];
            let op = match op {
                "**" => "^",
                "%" => "mod",
                "|" => "or",
                "&" => "and",
                "@" => "exor",
                _ => op,
            };
            let b = self.parse(level + 1, depth + 1)?;
            if self.snap && op == "/" && numeric(&b).is_none_or(|divisor| divisor == 0.) {
                return Err("snap needs a constant nonzero divisor".into());
            }
            if let Some(test) = compare(self.b, &a, op, &b) {
                a = test;
            } else {
                if op != "+"
                    && ![&a, &b].into_iter().all(|text| !text.starts_with('"') || string(text).is_ok_and(|text| settled(self.b, &text)))
                {
                    return Err("text that follows the inputs compared".into());
                }
                a = self.keep(combine(&a, op, &b)?)?;
            }
            if level <= 3 {
                a = self.b.shared.answered(a);
            }
        }
        limited(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_worker_slots_keep_string_priority_and_remove_stale_surface_and_input_links() {
        let mut b = Builder::new();
        let key = "a".repeat(128);
        b.vars.insert(key.clone(), "3".into());
        b.vars.insert(format!("{SURFACE}{key}"), "Finish".into());
        let upper = key.to_ascii_uppercase();
        assert!(matches!(Binding::read(&mut b, &upper).unwrap(), Binding::Surface(v, s) if v == "3" && s == "Finish"));
        b.vars.insert(format!("string:{key}"), "words".into());
        b.vars.insert(format!("{}{key}", labels::INPUT), format!("{key}\0words"));
        assert!(matches!(Binding::read(&mut b, &upper).unwrap(), Binding::Text(v) if v == "words"));
        Binding::Number("7".into()).set(&mut b.vars, key.clone()).unwrap();
        assert!(matches!(Binding::read(&mut b, &upper).unwrap(), Binding::Number(v) if v == "7"));
        assert!(!b.vars.contains_key(&format!("{}{key}", labels::INPUT)));
        b.vars.open_branch();
        Binding::Number("7".into()).set(&mut b.vars, key.clone()).unwrap();
        Binding::Number("8".into()).set(&mut b.vars, key.clone()).unwrap();
        let writes = b.vars.finish_branch().unwrap();
        assert_eq!(b.vars[&key], "7");
        assert_eq!(writes[&key].as_deref(), Some("8"));
        assert!(target(&b, &format!("{key}a")).is_err());
    }

    #[test]
    fn placement_worker_slots_keep_complete_dictionary_keys_indices_and_legacy_coordinates() {
        let mut b = Builder::new();
        let path = format!("record.{}", "я".repeat(74));
        let input = format!("RECORD.{}", "Я".repeat(74));
        b.vars.insert("dict:record".into(), String::new());
        Binding::Text("x".into()).set(&mut b.vars, path.clone()).unwrap();
        assert_eq!(key(&b, &input).unwrap(), path);
        assert!(matches!(Binding::read(&mut b, &input).unwrap(), Binding::Text(v) if v == "x"));
        assert_eq!(key(&b, " X~ ").unwrap(), "symb_pos_x");
        assert_eq!(key(&b, "A[1+2]").unwrap(), "a[3]");
        assert!(key(&b, "1a").is_err());
        assert!(key(&b, "a + 2").is_err());
    }

    #[test]
    fn plan_text_compare_empty_keeps_both_toggles_and_a_repeated_choice() {
        let mut b = Builder::new();
        b.shared.on = true;
        let left = chosen(&b.shared, "Show", "Метка", "");
        let right = chosen(&b.shared, "Room", "", "Комната");
        b.vars.insert("string:title".into(), format!("{left}{right}{left}"));
        let empty = expr(&b, r#"title = """#).unwrap();
        let present = expr(&b, r#""" <> title"#).unwrap();
        for (guard, expected) in [("and(not(Show),Room)", 1.), ("Show", 0.), ("not(Room)", 0.)] {
            let guard = Some(guard.to_string());
            assert_eq!(cases::settled(&b.shared, &guard, &empty), Some(expected), "{empty}");
            assert_eq!(cases::settled(&b.shared, &guard, &present), Some(1. - expected), "{present}");
        }
        assert!(b.needs.borrow().is_empty());
        assert!(b.shared.choice.borrow().is_none());
    }

    #[test]
    fn plan_text_compare_literal_reads_the_selected_arm_not_the_choice_number() {
        let mut b = Builder::new();
        b.shared.on = true;
        b.input("Flag", "yesno", json!(false)).unwrap();
        let arm = chosen(&b.shared, "Flag", "вход", "выход");
        b.vars.insert("string:word".into(), arm);
        assert_eq!(expr(&b, r#""А: " + word + "." = "А: вход.""#).unwrap(), "Flag");
        assert_eq!(expr(&b, r##""выход" # word"##).unwrap(), "Flag");
        assert_eq!(expr(&b, r#"word = "окно""#).unwrap(), "0");
        assert_eq!(expr(&b, r#"word <> """#).unwrap(), "1");
        assert!(b.needs.borrow().is_empty());
    }

    #[test]
    fn plan_text_compare_never_guesses_a_split_number_is_nonempty() {
        let mut b = Builder::new();
        b.shared.on = true;
        b.vars.insert("length".into(), "Width".into());
        assert_eq!(expr(&b, r#"str("%.2mm",length) <> """#).unwrap(), "1");
        Binding::read(&mut b, r#"str{2}("%*7.16fi",length,fraction)"#).unwrap();
        assert_eq!(expr(&b, r#"fraction + " " = """#).unwrap(), "0");
        assert!(b.needs.borrow().is_empty());
        for source in [r#"fraction = """#, r#"str{2}("%*7.16fi",length) <> """#, r#"str("%.2m",length) = "1.00""#] {
            assert!(expr(&b, source).is_err(), "{source}");
        }
        assert!(b.needs.borrow().iter().any(|need| need.formula == "Width"));
    }

    #[test]
    fn plan_text_compare_shared_arms_stay_bounded_and_unknowns_need_a_retry() {
        let mut b = Builder::new();
        b.shared.on = true;
        let mut text = chosen(&b.shared, "Show", "Label", "");
        for _ in 0..18 {
            text = chosen(&b.shared, "Aux", &text, &text);
        }
        b.vars.insert("string:name".into(), text);
        let empty = expr(&b, r#"name = """#).unwrap();
        assert_eq!(cases::settled(&b.shared, &Some("Show".into()), &empty), Some(0.));
        assert_eq!(cases::settled(&b.shared, &Some("not(Show)".into()), &empty), Some(1.));
        assert!(b.needs.borrow().is_empty());
        b.vars.insert("string:missing".into(), format!("{CHOSEN}!Mode{CHOSEN}"));
        assert!(expr(&b, r#"missing = """#).is_err());
        assert!(b.needs.borrow().iter().any(|need| need.formula == "Mode"));
    }

    #[test]
    fn plan_text_str_separates_extra_accuracy_for_a_second_label() {
        let mut b = Builder::new();
        let Binding::Text(whole) = Binding::read(&mut b, r#"str{2}("%*7.16ffi", 0.32385, fraction)"#).unwrap() else { panic!() };
        assert_eq!(whole, "1'-");
        assert_eq!(b.vars["string:fraction"], "3/4\"");
        let Binding::Text(whole) = Binding::read(&mut b, r#"str{2}("%*2.0mm", 1.23475, fraction)"#).unwrap() else { panic!() };
        assert_eq!(whole, "1234");
        assert_eq!(b.vars["string:fraction"], "75");
        b.vars.insert("length".into(), "Length".into());
        let Binding::Text(whole) = Binding::read(&mut b, r#"str{2}("%*7.16ffi", length, fraction)"#).unwrap() else { panic!() };
        assert_eq!(whole, format!("{FOLLOWS}Length:%*7.16ffi{FOLLOWS}"));
        let extra = b.vars["string:fraction"].trim_matches(FOLLOWS).strip_prefix("Length:").unwrap();
        assert_eq!(openarchistudio_oas::number::dimension(extra, 0.32385).unwrap(), "3/4\"");
        assert_eq!(openarchistudio_oas::number::dimension(extra, 0.3048).unwrap(), "");
        Binding::read(&mut b, r#"str{2}("%.1mm", length, fraction)"#).unwrap();
        assert_eq!(b.vars["string:fraction"], "");
    }

    #[test]
    fn plan_text_str_padding_also_follows_adjustable_values() {
        let mut b = Builder::new();
        b.vars.insert("length".into(), "Length".into());
        let label = |source| string(&rhs(&b, source).unwrap()).unwrap();
        assert_eq!(label("str(12.5,-8,2)"), "12.50   ");
        assert_eq!(label("str(length,-8,2)"), format!("{FOLLOWS}Length:%-8.2{FOLLOWS}"));
        assert_eq!(label("str(5,100,20)").chars().count(), 100);
        for bad in ["str(1,-101,1)", "str(1,32,21)", "str(1,2.5,1)", "str(1,3,1.5)"] {
            assert!(rhs(&b, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn plan_text_str_uses_the_chosen_format_for_the_number() {
        let mut b = Builder::new();
        b.shared.on = true;
        b.vars.insert("length".into(), "Length".into());
        b.vars.insert("string:unit".into(), chosen(&b.shared, "Flag", "mm", "cm"));
        let sides = |source| {
            let result = string(&rhs(&b, source).unwrap()).unwrap();
            let index = result.trim_matches(CHOSEN).parse::<usize>().unwrap();
            b.shared.strings.borrow()[index].clone()
        };
        assert_eq!(sides(r#"str("%.1" + unit, 1.25)"#), ["Flag", "1250.0", "125.0"].map(str::to_owned));
        assert_eq!(
            sides(r#"str{2}("%.1" + unit, length)"#),
            ["Flag".to_owned(), format!("{FOLLOWS}Length:%.1mm{FOLLOWS}"), format!("{FOLLOWS}Length:%.1cm{FOLLOWS}")]
        );
    }
}
