//! Read and evaluate native object formulas in both authoring and conversion.

/// The longest formula, in characters.
pub const MAX_FORMULA: usize = 1024;

/// The functions a formula calls.
const FUNCTIONS: &str =
    "if, and, or, not, min, max, abs, sqrt, round, roundup, rounddown, sin, cos, tan, asin, acos, atan, exp, ln, log and pi()";

/// How deep a formula may nest.
const MAX_DEPTH: usize = 64;

/// The units a number in a formula may be given in, each with what one of it is in the object's own: lengths in mm, areas in
/// mm², volumes in mm³. An angle's `°` (or `º`) is a degree, as angles already are.
const UNITS: [(&str, f64); 10] = [
    ("mm", 1.0),
    ("cm", 10.0),
    ("dm", 100.0),
    ("m", 1000.0),
    ("mm²", 1.0),
    ("cm²", 100.0),
    ("m²", 1.0e6),
    ("mm³", 1.0),
    ("cm³", 1000.0),
    ("m³", 1.0e9),
];

/// How long the word at the start of `chars` is (a letter, then letters, digits and `_`, `²` and `³` among them); none when
/// it doesn't start with a letter.
pub fn unit_word(chars: &[char]) -> Option<usize> {
    chars.first().filter(|c| c.is_alphabetic())?;
    Some(chars.iter().take_while(|c| c.is_alphanumeric() || **c == '_').count())
}

/// A formula, read.
pub enum Node {
    Number(f64),
    Name(String),
    Minus(Box<Node>),
    /// A sum's or a product's first term, then each operator and term after it: flat, so a long one
    /// doesn't nest.
    Chain(Box<Node>, Vec<(char, Node)>),
    Op(char, Box<Node>, Box<Node>),
    Call(String, Vec<Node>),
}

/// Reads a formula: comparisons over sums over products over powers, which are right-associative.
struct Reader {
    chars: Vec<char>,
    at: usize,
    depth: usize,
}

impl Reader {
    fn peek(&mut self) -> Option<char> {
        while self.chars.get(self.at).is_some_and(|c| c.is_whitespace()) {
            self.at += 1;
        }
        self.chars.get(self.at).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        self.at += usize::from(found);
        found
    }

    /// One level deeper; refused past `MAX_DEPTH`, so a hostile formula can't exhaust the stack.
    fn deeper(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH { Err(format!("it's nested too deep (more than {MAX_DEPTH} levels)")) } else { Ok(()) }
    }

    /// The unit a number just read is given in, as what one of it is in the object's own (mm, mm², mm³, degrees); none, 1.
    /// A word after a number is a unit or nothing a formula may say, since a number is never followed by a name.
    fn unit(&mut self) -> Result<f64, String> {
        let start = self.at;
        let Some(c) = self.peek() else { return Ok(1.0) };
        if matches!(c, '°' | 'º') {
            self.at += 1;
            return Ok(1.0);
        }
        let Some(len) = unit_word(self.chars.get(self.at..).unwrap_or_default()) else {
            self.at = start;
            return Ok(1.0);
        };
        let word: String = self.chars.get(self.at..self.at + len).unwrap_or_default().iter().collect();
        match UNITS.iter().find(|(u, _)| *u == word) {
            Some((_, x)) => {
                self.at += len;
                Ok(*x)
            }
            None => Err(format!("`{word}` isn't a unit a number takes: {}", UNITS.map(|(u, _)| u).join(", "))),
        }
    }

    fn compare(&mut self) -> Result<Node, String> {
        self.deeper()?;
        let a = self.sum()?;
        let op = match self.peek() {
            Some('<') => {
                self.at += 1;
                if self.eat('=') { 'l' } else { '<' }
            }
            Some('>') => {
                self.at += 1;
                if self.eat('=') { 'g' } else { '>' }
            }
            Some('=') => {
                self.at += 1;
                '='
            }
            _ => {
                self.depth -= 1;
                return Ok(a);
            }
        };
        let b = self.sum()?;
        self.depth -= 1;
        Ok(Node::Op(op, Box::new(a), Box::new(b)))
    }

    fn sum(&mut self) -> Result<Node, String> {
        let first = self.product()?;
        let mut rest = Vec::new();
        while let Some(op @ ('+' | '-')) = self.peek() {
            self.at += 1;
            rest.push((op, self.product()?));
        }
        Ok(if rest.is_empty() { first } else { Node::Chain(Box::new(first), rest) })
    }

    fn product(&mut self) -> Result<Node, String> {
        let first = self.power()?;
        let mut rest = Vec::new();
        while let Some(op @ ('*' | '/')) = self.peek() {
            self.at += 1;
            rest.push((op, self.power()?));
        }
        Ok(if rest.is_empty() { first } else { Node::Chain(Box::new(first), rest) })
    }

    fn power(&mut self) -> Result<Node, String> {
        let a = self.unary()?;
        if !self.eat('^') {
            return Ok(a);
        }
        self.deeper()?;
        let b = self.power()?;
        self.depth -= 1;
        Ok(Node::Op('^', Box::new(a), Box::new(b)))
    }

    fn unary(&mut self) -> Result<Node, String> {
        match self.peek() {
            Some(sign @ ('-' | '+')) => {
                self.at += 1;
                self.deeper()?;
                let a = self.unary()?;
                self.depth -= 1;
                Ok(if sign == '-' { Node::Minus(Box::new(a)) } else { a })
            }
            _ => self.atom(),
        }
    }

    fn atom(&mut self) -> Result<Node, String> {
        match self.peek() {
            Some('(') => {
                self.at += 1;
                let a = self.compare()?;
                if self.eat(')') { Ok(a) } else { Err("a `(` isn't closed".into()) }
            }
            Some(c) if c.is_ascii_digit() || c == '.' => {
                let start = self.at;
                while self.chars.get(self.at).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
                    self.at += 1;
                }
                // An exponent: 1e6, 2.5E-3.
                if self.chars.get(self.at).is_some_and(|c| matches!(c, 'e' | 'E')) {
                    let sign = usize::from(self.chars.get(self.at + 1).is_some_and(|c| matches!(c, '+' | '-')));
                    if self.chars.get(self.at + 1 + sign).is_some_and(char::is_ascii_digit) {
                        self.at += 1 + sign;
                        while self.chars.get(self.at).is_some_and(char::is_ascii_digit) {
                            self.at += 1;
                        }
                    }
                }
                let text: String = self.chars.get(start..self.at).unwrap_or_default().iter().collect();
                let x: f64 = text.parse().map_err(|_| format!("`{text}` isn't a number"))?;
                Ok(Node::Number(x * self.unit()?))
            }
            // A name may hold spaces, as Revit's do: `Leg Height`.
            Some(c) if c.is_alphabetic() || c == '_' => {
                let start = self.at;
                while self.chars.get(self.at).is_some_and(|c| c.is_alphanumeric() || *c == '_' || *c == ' ') {
                    self.at += 1;
                }
                let name: String = self.chars.get(start..self.at).unwrap_or_default().iter().collect::<String>().trim_end().to_string();
                if !self.eat('(') {
                    return Ok(Node::Name(name));
                }
                let mut args = Vec::new();
                if !self.eat(')') {
                    loop {
                        args.push(self.compare()?);
                        if self.eat(')') {
                            break;
                        }
                        if !self.eat(',') {
                            return Err(format!("`{name}(` needs a `,` or a `)`"));
                        }
                    }
                }
                Ok(Node::Call(name, args))
            }
            Some(c) => Err(format!("`{c}` can't start a value there")),
            None => Err("something's missing at its end".into()),
        }
    }
}

fn truth(b: bool) -> f64 {
    if b { 1.0 } else { 0.0 }
}

/// A fold supplies temporary operands and shares its operation budget
/// across the expressions that count, start and advance the sequence.
pub trait Step {
    fn charge(&self) -> Result<(), String>;
    fn slot(&self, name: &str) -> Option<f64>;
}

/// Follow a chain of IF choices using the same tests as numeric formulas.
/// The selected leaf may name a finish or line style rather than a number.
pub fn selected<'a>(formula: &str, mut node: &'a Node, get: &mut dyn FnMut(&str) -> Result<f64, String>) -> Result<&'a Node, String> {
    while let Node::Call(op, args) = node
        && op.eq_ignore_ascii_case("if")
        && let [test, yes, no] = args.as_slice()
    {
        node = if worked(formula, test, get)? != 0. { yes } else { no };
    }
    Ok(node)
}

/// The value of `n`. Branches and boolean guards read only the names they need.
/// Static validation walks all operands, including the ones skipped here.
pub fn evaluate_node(n: &Node, get: &mut dyn FnMut(&str) -> Result<f64, String>, step: Option<&dyn Step>) -> Result<f64, String> {
    if let Some(step) = step {
        step.charge()?;
    }
    let value = |child: &Node, get: &mut dyn FnMut(&str) -> Result<f64, String>| evaluate_node(child, get, step);
    let checked = |x: f64| {
        if step.is_some() && !x.is_finite() { Err("non-finite result in fold".to_string()) } else { Ok(x) }
    };
    checked(match n {
        Node::Number(x) => *x,
        Node::Name(name) => get(name)?,
        Node::Minus(a) => -value(a, get)?,
        Node::Chain(first, rest) => {
            let mut x = value(first, get)?;
            for (op, n) in rest {
                let y = value(n, get)?;
                x = checked(match op {
                    '+' => x + y,
                    '-' => x - y,
                    '*' => x * y,
                    _ => x / y,
                })?;
            }
            x
        }
        Node::Op(op, a, b) => {
            let (x, y) = (value(a, get)?, value(b, get)?);
            match op {
                '+' => x + y,
                '-' => x - y,
                '*' => x * y,
                '/' => x / y,
                '^' => x.powf(y),
                '<' => truth(x < y),
                '>' => truth(x > y),
                'l' => truth(x <= y),
                'g' => truth(x >= y),
                // Equal to within float noise, as Revit compares.
                _ => truth((x - y).abs() <= 1e-9 * x.abs().max(y.abs()).max(1.0)),
            }
        }
        Node::Call(f, args) => {
            if let Some(step) = step
                && args.is_empty()
                && let Some(x) = step.slot(f)
            {
                return Ok(x);
            }
            let one = |get: &mut dyn FnMut(&str) -> Result<f64, String>| match args.as_slice() {
                [a] => value(a, get),
                _ => Err(format!("`{f}` takes one value, not {}", args.len())),
            };
            let deg = |x: f64| x.to_radians();
            match f.to_lowercase().as_str() {
                "if" => match args.as_slice() {
                    [c, a, b] => value(if value(c, get)? != 0.0 { a } else { b }, get)?,
                    _ => return Err(format!("`{f}` takes a condition and two values, not {} values", args.len())),
                },
                name @ ("and" | "or" | "min" | "max") => {
                    if args.is_empty() {
                        return Err(format!("`{f}` takes one value or more"));
                    }
                    if matches!(name, "and" | "or") {
                        let decisive = name == "or";
                        for arg in args {
                            if (value(arg, get)? != 0.0) == decisive {
                                return Ok(truth(decisive));
                            }
                        }
                        truth(!decisive)
                    } else {
                        let mut x = value(&args[0], get)?;
                        for arg in &args[1..] {
                            let y = value(arg, get)?;
                            x = if name == "min" { x.min(y) } else { x.max(y) };
                        }
                        x
                    }
                }
                "not" => truth(one(get)? == 0.0),
                "abs" => one(get)?.abs(),
                "sqrt" => one(get)?.sqrt(),
                "round" => one(get)?.round(),
                "roundup" => one(get)?.ceil(),
                "rounddown" => one(get)?.floor(),
                "sin" => deg(one(get)?).sin(),
                "cos" => deg(one(get)?).cos(),
                "tan" => deg(one(get)?).tan(),
                "asin" => one(get)?.asin().to_degrees(),
                "acos" => one(get)?.acos().to_degrees(),
                "atan" => one(get)?.atan().to_degrees(),
                "exp" => one(get)?.exp(),
                "ln" => one(get)?.ln(),
                "log" => one(get)?.log10(),
                "pi" if args.is_empty() => std::f64::consts::PI,
                _ => return Err(format!("`{f}` isn't a function: there are {FUNCTIONS}")),
            }
        }
    })
}

/// `formula` worked out, its parameters' values from `get`: numbers, lengths in mm and angles in
/// degrees; a comparison is 1 when it holds, else 0.
pub fn eval(formula: &str, get: &mut dyn FnMut(&str) -> Result<f64, String>) -> Result<f64, String> {
    worked(formula, &parse(formula)?, get)
}

/// `formula`, read.
pub fn parse(formula: &str) -> Result<Node, String> {
    if formula.trim().is_empty() {
        return Err("a formula is empty".into());
    }
    let mut r = Reader { chars: formula.chars().collect(), at: 0, depth: 0 };
    // Where it stopped, a character of the formula counted from 1: what can't be read is worth
    // pointing at, not only naming.
    let node = match r.compare() {
        Ok(node) => node,
        Err(e) => return Err(format!("formula `{formula}`: {e} (character {})", r.at + 1)),
    };
    match r.peek() {
        Some(c) => Err(format!("formula `{formula}`: `{c}` follows where it should end (character {})", r.at + 1)),
        None => Ok(node),
    }
}

/// `formula`, read as `node`, worked out: a number, or why it isn't one.
pub fn worked(formula: &str, node: &Node, get: &mut dyn FnMut(&str) -> Result<f64, String>) -> Result<f64, String> {
    let said = |e: String| format!("formula `{formula}`: {e}");
    let x = evaluate_node(node, get, None).map_err(said)?;
    if x.is_finite() { Ok(x) } else { Err(said(format!("it comes to {x}, which isn't a number"))) }
}

/// The names `formula` reads, in every branch of its `if`s; or why it can't be worked out: it
/// doesn't read, or calls a function there isn't or with the wrong number of values.
pub fn names(formula: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    operands(&parse(formula)?, &mut out, false).map_err(|e| format!("formula `{formula}`: {e}"))?;
    Ok(out)
}

/// Check names and calls in every branch, including unselected alternatives.
/// Only fold steps can refer to the current iteration and carry.
pub fn operands(n: &Node, out: &mut Vec<String>, step: bool) -> Result<(), String> {
    let walk = |node: &Node, out: &mut Vec<String>| operands(node, out, step);
    match n {
        Node::Number(_) => {}
        Node::Name(name) if !out.contains(name) => out.push(name.clone()),
        Node::Name(_) => {}
        Node::Minus(a) => walk(a, out)?,
        Node::Chain(first, rest) => {
            walk(first, out)?;
            for (_, n) in rest {
                walk(n, out)?;
            }
        }
        Node::Op(_, a, b) => {
            walk(a, out)?;
            walk(b, out)?;
        }
        Node::Call(f, args) => {
            let fits = match f.to_lowercase().as_str() {
                "if" => args.len() == 3,
                "and" | "or" | "min" | "max" => !args.is_empty(),
                "pi" => args.is_empty(),
                "iteration" | "carry" if step => args.is_empty(),
                "not" | "abs" | "sqrt" | "round" | "roundup" | "rounddown" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "exp"
                | "ln" | "log" => args.len() == 1,
                _ => return Err(format!("`{f}` isn't a function: there are {FUNCTIONS}")),
            };
            if !fits {
                return Err(format!("`{f}` doesn't take {} values", args.len()));
            }
            for a in args {
                walk(a, out)?;
            }
        }
    }
    Ok(())
}
