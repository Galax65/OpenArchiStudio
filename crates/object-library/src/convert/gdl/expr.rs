//! Fold constants and lower symbol-dependent expressions to the model's formula language.
use super::*;

struct Parser<'a> {
    tail: &'a str,
    b: &'a Builder,
    vars: &'a BTreeMap<String, String>,
    fuel: usize,
    /// An index may be left to the inputs in a name ([`cells`]).
    open: bool,
}

pub(super) fn expr(b: &Builder, s: &str) -> Result<String> {
    let value = rhs(b, s)?;
    if value.starts_with('"') {
        return Err("expected numeric expression".into());
    }
    Ok(value)
}

pub(super) fn rhs(b: &Builder, s: &str) -> Result<String> {
    if s.len() > 8192 {
        return Err("expression limit".into());
    }
    let mut p = Parser { tail: s, b, vars: &b.vars, fuel: 1024, open: false };
    let result = p.parse(0, 0)?;
    if !p.tail.trim().is_empty() {
        return Err(format!("untranslated expression near {}", short(p.tail)));
    }
    Ok(result)
}

pub(super) fn key(b: &Builder, s: &str) -> Result<String> {
    named(b, s, false)
}

/// The name of what is set or read, whose indices the inputs may choose.
pub(super) fn target(b: &Builder, s: &str) -> Result<String> {
    named(b, s, true)
}

fn named(b: &Builder, s: &str, open: bool) -> Result<String> {
    let s = s.to_lowercase();
    let mut p = Parser { tail: &s, b, vars: &b.vars, fuel: 128, open };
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
const FOLLOWS: char = '\u{3}';
/// Stands around a test inside a text, in place of what the inputs choose by it.
const CHOSEN: char = '\u{4}';

/// What stands in a text where the inputs choose one of two.
pub(super) fn chosen(test: &str) -> String {
    format!("{CHOSEN}{test}{CHOSEN}")
}

/// Whether nothing in a text is left to the inputs. The formulas that say what is become needs.
pub(super) fn settled(b: &Builder, text: &str) -> bool {
    for (mark, choice) in [(CHOSEN, true), (FOLLOWS, false)] {
        for formula in text.split(mark).skip(1).step_by(2) {
            if choice { b.choose(formula) } else { b.need(formula) }
        }
    }
    !text.contains([CHOSEN, FOLLOWS])
}

/// A text in quotes at the start of `source`, and what follows it.
pub(super) fn quoted(source: &str) -> Option<(&str, &str)> {
    let source = source.trim_start();
    let quote = source.chars().next().filter(|c| matches!(c, '"' | '\'' | '\u{60}'))?;
    source[1..].split_once(quote)
}

/// About how wide a text is in letters `size` high, in the units of `size`. What the inputs write in it counts as four digits.
fn width(shared: &Shared, text: &str, size: &str) -> Result<String> {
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

/// A number as a format of STR writes it: flags, a width, decimals and a unit.
fn dimension(format: &str, x: f64) -> Result<String> {
    if format.ends_with("fi") {
        return fraction(format, x);
    }
    let unsupported = "unsupported STR format";
    // Without a format it is written as the project writes lengths.
    let body = if format.is_empty() { "%.3m" } else { format }.strip_prefix('%').ok_or(unsupported)?;
    let digits = |text: &str| text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    let start = body.find(|c: char| !matches!(c, '-' | '+' | ' ' | '#' | '0' | '~' | '^' | '*')).unwrap_or(body.len());
    let (flags, rest) = body.split_at(start);
    let (width, rest) = rest.split_at(digits(rest));
    let (decimals, unit) = match rest.strip_prefix('.').map(|tail| tail.split_at(digits(tail))) {
        Some(("", unit)) => ("0", unit),
        Some(parts) => parts,
        None => ("", rest),
    };
    let by = match unit {
        // Without a unit it is the number as it stands.
        "" | "m" | "sqm" | "cum" | "dd" => 1.,
        "dm" => 10.,
        "cm" => 100.,
        "mm" | "l" => 1000.,
        "sqcm" => 1e4,
        "sqmm" | "cucm" => 1e6,
        "cumm" => 1e9,
        "df" => 1. / 0.3048,
        "di" => 1. / 0.0254,
        "sqf" => 1. / (0.3048 * 0.3048),
        "sqi" => 1. / (0.0254 * 0.0254),
        "cuy" => 1. / (0.9144 * 0.9144 * 0.9144),
        "cuf" => 1. / (0.3048 * 0.3048 * 0.3048),
        "cui" => 1. / (0.0254 * 0.0254 * 0.0254),
        // 231 cubic inches.
        "gal" => 1. / (231. * 0.0254 * 0.0254 * 0.0254),
        "pt" => 72. / 0.0254,
        "gr" => 400. / 360.,
        "rad" => std::f64::consts::PI / 180.,
        _ => return Err(unsupported.into()),
    };
    let decimals = if decimals.is_empty() { 2 } else { decimals.parse::<usize>().ok().filter(|n| *n <= 12).ok_or(unsupported)? };
    let width = if width.is_empty() { 0 } else { width.parse::<usize>().ok().filter(|n| *n <= 64).ok_or(unsupported)? };
    let mut text = format!("{:.decimals$}", x * by);
    if text.trim_start_matches('-').chars().all(|c| matches!(c, '0' | '.')) {
        text = text.trim_start_matches('-').to_owned();
    }
    if let Some((whole, part)) = text.split_once('.')
        && (flags.contains('#') || flags.contains('~') && part.bytes().all(|c| c == b'0'))
    {
        let part = part.trim_end_matches('0');
        text = if part.is_empty() { whole.to_owned() } else { format!("{whole}.{part}") };
    }
    if x >= 0. && flags.contains('+') {
        text.insert(0, '+');
    }
    Ok(if flags.contains('-') { format!("{text:<width$}") } else { format!("{text:>width$}") })
}

fn fraction(format: &str, x: f64) -> Result<String> {
    let mut denominator = format
        .strip_prefix("%0.")
        .and_then(|v| v.strip_suffix("fi"))
        .and_then(|d| d.parse::<u32>().ok())
        .filter(|d| d.is_power_of_two() && *d <= 256)
        .ok_or("unsupported STR format")?;
    let ticks = (x.abs() / 0.0254 * f64::from(denominator)).round() as u64;
    let whole = ticks / u64::from(denominator);
    let mut remainder = (ticks % u64::from(denominator)) as u32;
    let mut result = format!("{}{whole}", if x < 0. && ticks > 0 { "-" } else { "" });
    if remainder > 0 {
        while remainder.is_multiple_of(2) {
            denominator /= 2;
            remainder /= 2;
        }
        result.push_str(&format!(" {remainder}/{denominator}"));
    }
    result.push('"');
    Ok(result)
}

impl<'a> Parser<'a> {
    fn eat(&mut self, token: &str) -> bool {
        if let Some(tail) = self.tail.trim_start().strip_prefix(token) {
            self.tail = tail;
            true
        } else {
            false
        }
    }

    fn keep(&self, formula: String) -> Result<String> {
        self.b.shared.keep(formula)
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
        let loose = {
            let head = self.tail.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or_default().to_lowercase();
            self.b.vars.never_set(&head)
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
            self.eat("{2}");
            if !self.eat("(") {
                return Err("expected STR arguments".into());
            }
            let first = self.parse(0, depth + 1)?;
            if !self.eat(",") {
                return Err("missing STR value".into());
            }
            let second = self.parse(0, depth + 1)?;
            let known = |v: &str| number(v).map_err(|_| "dynamic text".to_owned());
            // A number the inputs choose is written where the text is shown. No script can tell what it says.
            let shown = |v: &str| Ok(json!(format!("{FOLLOWS}{v}{FOLLOWS}")).to_string());
            if first.starts_with('"') && self.eat(",") {
                self.variable(depth + 1, true)?;
            }
            let text = if first.starts_with('"') {
                if string(&first)?.contains([CHOSEN, FOLLOWS]) {
                    return if self.eat(")") { Ok(first) } else { Err("unsupported STR output".into()) };
                }
                match known(&second) {
                    Ok(value) => dimension(&string(&first)?, value)?,
                    Err(_) => return if self.eat(")") { shown(&second) } else { Err("unsupported STR output".into()) },
                }
            } else {
                // A number, how wide it is at least and how many decimals it has.
                if !self.eat(",") {
                    return Err("missing STR decimals".into());
                }
                let (width, decimals) = (known(&second)?, known(&self.parse(0, depth + 1)?)?);
                let Ok(value) = known(&first) else {
                    return if self.eat(")") { shown(&first) } else { Err("unsupported STR output".into()) };
                };
                if !(0.0..=64.).contains(&width) || !(0.0..=12.).contains(&decimals) {
                    return Err("unsupported STR format".into());
                }
                format!("{value:>width$.decimals$}", width = width as usize, decimals = decimals as usize)
            };
            if !self.eat(")") {
                return Err("unsupported STR output".into());
            }
            return Ok(json!(text).to_string());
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
                // The attributes of the library have no index here.
                self.variable(depth + 1, true)?;
                let named = self.eat(",").then(|| self.parse(0, depth + 1)).transpose()?;
                return if named.is_some() && self.eat(")") { Ok("0".into()) } else { Err("invalid IND".into()) };
            }
            if name == "stw" {
                let text = self.parse(0, depth + 1)?;
                if !self.eat(")") {
                    return Err("unclosed function".into());
                }
                let size = self.vars.get(super::STYLE).map_or("3", String::as_str);
                let text = if text.starts_with('"') { string(&text)? } else { format!("{FOLLOWS}{text}{FOLLOWS}") };
                return width(&self.b.shared, &text, size);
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
                let Some(sizes) = sizes else { return Ok("0".into()) };
                let Some(declared) = sizes.split(',').nth(dim) else { return Ok("0".into()) };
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
                if args.len() != if name == "bitset" { 3 } else { 2 } {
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
                let val = &args[2];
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
            (true, true) if flow::worded("string:", &string(&a)?, &string(&c)?) => Ok(json!(chosen(test)).to_string()),
            (false, false) => self.keep(format!("if({test},{a},{c})")),
            _ => Err("dynamic array index".into()),
        };
        cells::read(self.b, &name, &|name| self.value(name), &either)
    }

    /// What a name stands for.
    fn value(&self, name: &str) -> Result<String> {
        if let Some(text) = self.vars.get(&format!("string:{name}")) {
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
                    self.b.unset.borrow_mut().insert(name.to_owned());
                    Ok("0".into())
                }
                None => Err(format!("unknown variable {}", short(name))),
            },
        }
    }

    fn parse(&mut self, minimum: u8, depth: u8) -> Result<String> {
        if depth > 32 || self.fuel == 0 {
            return Err("expression complexity limit".into());
        }
        self.fuel -= 1;
        let mut a = self.atom(depth)?;
        loop {
            let tail = self.tail.trim_start();
            let Some((op, level)) = [
                ("exor", 0),
                ("@", 0),
                ("|", 1),
                ("&", 2),
                ("or", 1),
                ("and", 2),
                ("<=", 3),
                (">=", 3),
                ("<>", 3),
                ("<", 3),
                (">", 3),
                ("=", 3),
                ("#", 3),
                ("+", 4),
                ("-", 4),
                ("**", 7),
                ("mod", 5),
                ("%", 5),
                ("*", 5),
                ("/", 5),
                ("^", 7),
            ]
            .into_iter()
            .find(|(op, _)| tail.get(..op.len()).is_some_and(|s| s.eq_ignore_ascii_case(op))) else {
                break;
            };
            if level < minimum {
                break;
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
            if op != "+"
                && ![&a, &b].into_iter().all(|text| !text.starts_with('"') || string(text).is_ok_and(|text| settled(self.b, &text)))
            {
                return Err("text that follows the inputs compared".into());
            }
            a = self.keep(combine(&a, op, &b)?)?;
            if level <= 3 {
                a = self.b.shared.answered(a);
            }
        }
        limited(a)
    }
}
