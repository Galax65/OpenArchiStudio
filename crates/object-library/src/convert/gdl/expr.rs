//! Fold constants and lower symbol-dependent expressions to the model's formula language.
use super::*;

struct Parser<'a> {
    tail: &'a str,
    b: &'a Builder,
    vars: &'a BTreeMap<String, String>,
    fuel: usize,
}

pub(super) fn expr(b: &Builder, s: &str) -> Result<String> {
    let value = rhs(b, s)?;
    if value.starts_with('"') {
        return Err("expected numeric expression".into());
    }
    Ok(value)
}

pub(super) fn rhs(b: &Builder, s: &str) -> Result<String> {
    if s.len() > 2048 {
        return Err("expression limit".into());
    }
    let mut p = Parser { tail: s, b, vars: &b.vars, fuel: 384 };
    let result = p.parse(0, 0)?;
    if !p.tail.trim().is_empty() {
        return Err(format!("untranslated expression near {}", short(p.tail)));
    }
    Ok(result)
}

pub(super) fn key(b: &Builder, s: &str) -> Result<String> {
    let s = s.to_lowercase();
    let mut p = Parser { tail: &s, b, vars: &b.vars, fuel: 128 };
    let k = p.variable(0)?;
    if !p.tail.trim().is_empty() {
        return Err("invalid assignment".into());
    }
    Ok(k)
}

fn checked(x: f64) -> Result<String> {
    if x.is_finite() && x.abs() < 1e100 { Ok(x.to_string()) } else { Err("non-finite result".into()) }
}

fn combine(a: &str, op: &str, b: &str) -> Result<String> {
    if a.starts_with('"') || b.starts_with('"') {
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
            "mod" => x % y,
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
        _ => match op {
            "+" | "-" if b == "0" => a.to_owned(),
            "+" if a == "0" => b.to_owned(),
            "*" | "/" if b == "1" => a.to_owned(),
            "*" if a == "1" => b.to_owned(),
            "and" if a == "0" || b == "0" => "0".into(),
            "or" if a == "1" || b == "1" => "1".into(),
            "exor" => format!("not(if({a},1,0)=if({b},1,0))"),
            "mod" => return Err(format!("dynamic {op}")),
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

fn dimension(format: &str, x: f64) -> Result<String> {
    if format == "%.0mm" {
        return Ok(format!("{:.0}", (x * 1000.).round()));
    }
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

    fn variable(&mut self, depth: u8) -> Result<String> {
        self.tail = self.tail.trim_start();
        let name = self.tail.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or_default();
        if name.is_empty() || name.len() > 128 || name.starts_with(|c: char| c.is_ascii_digit()) {
            return Err("expected variable".into());
        }
        self.tail = &self.tail[name.len()..];
        let mut key = name.to_lowercase();
        let mut indices = 0;
        loop {
            if self.eat(".") {
                if !self.vars.contains_key(&format!("dict:{}", name.to_lowercase())) {
                    return Err("undeclared dictionary".into());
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
                indices = 0;
                continue;
            }
            if !self.eat("[") {
                break;
            }
            indices += 1;
            if indices > 2 || indices > 1 && key.contains('.') {
                return Err("invalid array dimensions".into());
            }
            let index = self.parse(0, depth + 1)?;
            let i = self.b.fixed::<usize>(&index, "dynamic array index")?;
            if !self.eat("]") || !(1..=65536).contains(&i) {
                return Err("invalid array index".into());
            }
            key.push_str(&format!("[{i}]"));
        }
        Ok(key)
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
                if let Some(tail) = rest.strip_prefix('-') {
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
        let name = self.variable(depth)?;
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
            let fmt = string(&self.parse(0, depth + 1)?)?;
            if !self.eat(",") {
                return Err("missing STR value".into());
            }
            let value = number(&self.parse(0, depth + 1)?)?;
            if !self.eat(")") {
                return Err("unsupported STR output".into());
            }
            return Ok(json!(dimension(&fmt, value)?).to_string());
        }
        if self.eat("(") {
            if name == "haskey" {
                let key = self.variable(depth + 1)?;
                if !key.contains('.') || !self.eat(")") {
                    return Err("invalid HASKEY".into());
                }
                return Ok(u8::from(has_field(self.vars, &key)).to_string());
            }
            if matches!(name.as_str(), "vardim1" | "vardim2") {
                let key = self.variable(depth + 1)?;
                if !self.eat(")") {
                    return Err("invalid VARDIM".into());
                }
                let dim = usize::from(name == "vardim2");
                let sizes = self.vars.get(&format!("array:{key}"));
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
                let sizes = sizes.ok_or("unknown array")?;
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
                    | "round_int"
                    | "fra"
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
            if name == "fra" {
                return self.keep(format!("(({})-rounddown({}))", args[0], args[0]));
            }
            let name = match name.as_str() {
                "int" => "rounddown",
                "round_int" => "round",
                name => name,
            };
            return self.keep(format!("{name}({})", args.join(",")));
        }
        if let Some(text) = self.vars.get(&format!("string:{name}")) {
            return limited(json!(text).to_string());
        }
        match name.as_str() {
            "pi" => Ok(std::f64::consts::PI.to_string()),
            "true" => Ok("1".into()),
            "false" => Ok("0".into()),
            _ => match self.vars.get(&name) {
                Some(value) => Ok(value.clone()),
                None if self.b.vars.never_set(&name) => {
                    self.b.unset.borrow_mut().insert(name);
                    Ok("0".into())
                }
                None => Err(format!("unknown variable {}", short(&name))),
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
            a = self.keep(combine(&a, op, &b)?)?;
            if level <= 3 {
                a = self.b.shared.answered(a);
            }
        }
        limited(a)
    }
}
