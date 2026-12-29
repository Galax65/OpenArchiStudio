//! Plan lettering. Style, paragraph and block names are local script variables. Only styles actually
//! drawn become native types. Text choices become visible alternatives and numbers stay formula fields.
use super::*;
use std::rc::Rc;

pub(super) mod measure;

// Baseline pitch in cap heights, as in formats::text::LINE_PITCH.
const LINE_PITCH: f64 = 1.6;
pub(super) const FACE: &str = "\u{2}face";
const PARA: &str = "\u{2}paragraph:";
const BLOCK: &str = "\u{2}block:";

pub(super) fn definition_id(key: &str) -> bool {
    key.starts_with(PARA) || key.starts_with(BLOCK)
}

type Attributes = BTreeMap<String, String>;

fn bytes(attrs: &Attributes) -> usize {
    attrs.iter().map(|(name, expr)| name.len() + expr.len() + 64).sum()
}

#[derive(Clone, Debug, PartialEq)]
struct Style {
    family: String,
    height: String,
    anchor: usize,
    face: u8,
    attrs: Attributes,
}

impl Default for Style {
    fn default() -> Self {
        Self { family: "Arial".into(), height: "3".into(), anchor: 7, face: 0, attrs: Default::default() }
    }
}

#[derive(Clone, Debug)]
struct Change {
    at: usize,
    style: Option<Rc<Style>>,
    pen: Option<String>,
}

#[derive(Clone, Debug)]
struct Paragraph {
    style: Rc<Style>,
    pen: Option<String>,
    text: String,
    changes: Vec<Change>,
    spacing: f64,
    align: usize,
    /// First line, following lines, right margin, then tab stops, in the block's units.
    margins: Vec<String>,
    attrs: Attributes,
}

impl Paragraph {
    fn size(&self) -> usize {
        // A style is immutable and shared across all occurrences. Only the default style can
        // be owned by this paragraph alone, having no corresponding definition.
        let own = if Rc::strong_count(&self.style) == 1 { self.style.family.len() + self.style.height.len() + 128 } else { 0 };
        let pens: usize = self.changes.iter().filter_map(|c| c.pen.as_ref()).map(String::len).sum();
        own + self.text.len()
            + self.pen.as_ref().map_or(0, String::len)
            + self.margins.iter().map(|m| m.len() + size_of::<String>()).sum::<usize>()
            + bytes(&self.attrs)
            + 160
            + self.changes.capacity() * size_of::<Change>()
            + pens
    }

    fn change(&mut self) -> Result<&mut Change> {
        let at = self.text.len();
        if self.changes.last().is_none_or(|last| last.at != at) {
            if self.changes.len() >= 256 {
                return Err("paragraph style limit".into());
            }
            self.changes.push(Change { at, style: None, pen: None });
        }
        self.changes.last_mut().ok_or_else(|| "missing text boundary".into())
    }
}

#[derive(Clone, Debug)]
struct Block {
    paragraphs: Vec<Rc<Paragraph>>,
    width: String,
    anchor: usize,
    angle: String,
    wide: f64,
    tracking: f64,
    paper: bool,
    attrs: Attributes,
}

#[derive(Default)]
pub(in crate::convert) struct Definitions {
    /// When a plan would otherwise overflow, store alternatives on a single label.
    pub(in crate::convert) compact: bool,
    pub(in crate::convert) inputs: BTreeMap<String, String>,
    pub(super) used_defaults: std::cell::Cell<bool>,
    pub(super) estimated_width: std::cell::Cell<bool>,
    styles: Vec<Rc<Style>>,
    paragraphs: Vec<Rc<Paragraph>>,
    blocks: Vec<Block>,
    bytes: usize,
}

impl Definitions {
    /// Older labels get their typography from the placement. For a library part on its own,
    /// use the native style and neutral multipliers. Keep the caption entirely script supplied.
    pub(super) fn placement_default(&self, name: &str) -> Option<String> {
        let value = match name {
            "label_font_name" => json!(Style::default().family).to_string(),
            "label_text_size" => Style::default().height,
            "label_font_style" | "label_font_style2" => "0".into(),
            "label_text_align" | "label_text_leading" | "label_text_width_fact" | "label_text_charspace_fact" => "1".into(),
            _ => return None,
        };
        self.used_defaults.set(true);
        Some(value)
    }

    fn reserve(&mut self, bytes: usize) -> Result<()> {
        self.bytes = self.bytes.saturating_add(bytes);
        if self.bytes > 4 << 20 || self.styles.len() + self.paragraphs.len() + self.blocks.len() >= 8192 {
            return Err("text definition limit".into());
        }
        Ok(())
    }
}

fn key(s: &str) -> Result<String> {
    if s.len() > 512 || s.chars().any(char::is_control) {
        return Err("dynamic or invalid name".into());
    }
    Ok(s.to_lowercase())
}

fn header<'a>(b: &Builder, source: &'a str) -> Result<(String, Vec<&'a str>)> {
    let source = source.trim();
    // The comma after a name is optional. Stop before a logical operator in the next operand
    // but do read concatenation, including names with array indices or STR calls.
    let (value, rest) = expr::prefix(b, source, 4).or_else(|why| {
        // A variable followed by a parenthesized width looks like a function call.
        let at = source.find('(').filter(|at| source[..*at].ends_with(char::is_whitespace)).ok_or(why)?;
        Ok::<_, String>((expr::rhs(b, &source[..at])?, &source[at..]))
    })?;
    let name = if value.starts_with('"') { string(&value)? } else { number(&value)?.to_string() };
    Ok((name, arguments(rest.trim_start().trim_start_matches(','))?))
}

fn fixed(b: &Builder, raw: &str) -> Result<f64> {
    let value = expr::expr(b, raw)?;
    cases::settled(&b.shared, &b.guard, &value).filter(|x| x.is_finite()).ok_or_else(|| "dynamic text attribute".into())
}

/// Keep instance-dependent formatting on the mark, so the shared type stays unchanged.
fn attribute(b: &Builder, attrs: &mut Attributes, name: &str, raw: &str, fallback: f64, factor: f64) -> Result<f64> {
    let value = expr::expr(b, raw)?;
    if let Some(number) = cases::settled(&b.shared, &b.guard, &value).filter(|x| x.is_finite()) {
        return Ok(number);
    }
    let value = if factor == 1. { value } else { frame::scale(&value, factor) };
    attrs.insert(name.to_owned(), b.shared.keep(value)?);
    Ok(fallback)
}

fn index(b: &Builder, raw: &str, max: usize, attrs: &mut Attributes) -> Result<usize> {
    let (key, default) = if max == 9 { ("anchor", 7.) } else { ("paragraph", 1.) };
    let n = attribute(b, attrs, key, raw, default, 1.)?;
    if n.fract() != 0. || !(1.0..=max as f64).contains(&n) {
        return Err("invalid alignment".into());
    }
    Ok(n as usize)
}

fn lookup<'a, T>(b: &Builder, key: &str, items: &'a [T]) -> Option<&'a T> {
    let id = cases::settled(&b.shared, &b.guard, b.vars.get(key)?)?;
    items.get((id as usize).checked_sub(1)?)
}

/// A name or the active style can be set on both arms of a conditional. Read the joined
/// reference, including named intermediate results, without forcing a value on its switch.
fn selections(b: &Builder, outer: &Option<String>, reference: &str) -> Result<Alternatives<Option<usize>>> {
    let mut pending = vec![(outer.clone(), reference.to_owned())];
    let mut selected = Vec::new();
    let mut steps = 0;
    while let Some((guard, value)) = pending.pop() {
        steps += 1;
        // Following an intermediate name need not consume a drawing alternative.
        if steps > 256 || selected.len() + pending.len() >= 64 {
            return Err("text selection limit".into());
        }
        if let Some(id) = cases::settled(&b.shared, &guard, &value) {
            if id < 0. || id.fract() != 0. {
                return Err("missing text definition".into());
            }
            selected.push((guard, (id as usize).checked_sub(1)));
        } else if let Some(index) = value.strip_prefix("Value_").and_then(|v| v.parse::<usize>().ok()).and_then(|n| n.checked_sub(1)) {
            let list = b.shared.list.borrow();
            let (_, formula) = list.get(index).ok_or("unknown text reference")?;
            pending.push((guard, formula.clone()));
        } else if let Some(inner) = value.strip_prefix("if(").and_then(|s| s.strip_suffix(')')) {
            let args = arguments(inner)?;
            let [test, yes, no] = args[..] else { return Err("invalid text reference".into()) };
            for (cond, arm) in [(flow::negated(test), no), (test.to_owned(), yes)] {
                if cases::settled(&b.shared, &guard, &cond) != Some(0.) {
                    pending.push((flow::guard(&b.shared, &guard, &cond)?, arm.to_owned()));
                }
            }
        } else {
            return Err("unresolved text reference".into());
        }
    }
    Ok(selected)
}

/// Expand one choice consistently at every occurrence in a composed name.
fn name_choice(b: &Builder, text: &str) -> Result<Option<[String; 3]>> {
    let Some((_, rest)) = text.split_once(expr::CHOSEN) else { return Ok(None) };
    let (id, _) = rest.split_once(expr::CHOSEN).ok_or("invalid text choice")?;
    let choices = b.shared.strings.borrow();
    let [test, yes, no] = id.parse::<usize>().ok().and_then(|i| choices.get(i)).ok_or("unresolved text choice")?;
    Ok(Some([test.clone(), substitute(text, id, yes)?, substitute(text, id, no)?]))
}

/// A paragraph or block can be declared under the name selected by an input.
/// Update each possible name only where selected, retaining its earlier definition
/// elsewhere. Zero denotes a name that did not previously exist.
fn bind(b: &mut Builder, prefix: &str, name: String, id: String) -> Result<()> {
    if !name.contains(expr::CHOSEN) {
        b.vars.insert(format!("{prefix}{}", key(&name)?), id);
        return Ok(());
    }
    let mut pending = vec![(None, name)];
    let mut updates = BTreeMap::new();
    let mut left = 63;
    while let Some((guard, name)) = pending.pop() {
        if left == 0 || name.len() > 8192 {
            return Err("text name choice limit".into());
        }
        left -= 1;
        if let Some([test, yes, no]) = name_choice(b, &name)? {
            for (cond, part) in [(flow::negated(&test), no), (test, yes)] {
                if cases::settled(&b.shared, &guard, &cond) != Some(0.) {
                    pending.push((flow::guard(&b.shared, &guard, &cond)?, part));
                }
            }
        } else {
            let slot = format!("{prefix}{}", key(&name)?);
            let test = guard.ok_or("invalid text choice")?;
            let prior = updates.get(&slot).or_else(|| b.vars.get(&slot)).map_or("0", String::as_str);
            let value = b.shared.keep(format!("if({test},{id},{prior})"))?;
            updates.insert(slot, value);
        }
    }
    for (slot, value) in updates {
        b.vars.insert(slot, value);
    }
    Ok(())
}

/// Keep the condition on a name so later redefinitions cannot change earlier paragraphs.
/// For a block, ID zero leaves the missing branch to be checked where it is drawn.
fn reference(b: &Builder, prefix: &str, value: &str) -> Result<Option<String>> {
    fn resolve(b: &Builder, prefix: &str, text: &str, left: &mut usize) -> Result<Option<String>> {
        if *left == 0 || text.len() > 8192 {
            return Err("text name choice limit".into());
        }
        *left -= 1;
        if let Some([test, yes, no]) = name_choice(b, text)? {
            let a = resolve(b, prefix, &yes, left)?;
            let c = resolve(b, prefix, &no, left)?;
            if a == c {
                return Ok(a);
            }
            let (a, c) = match (a, c) {
                (Some(a), Some(c)) => (a, c),
                (Some(a), None) if prefix == BLOCK => (a, "0".into()),
                (None, Some(c)) if prefix == BLOCK => ("0".into(), c),
                _ => return Err("incomplete text reference".into()),
            };
            return b.shared.keep(format!("if({test},{a},{c})")).map(Some);
        }
        if text.len() > 512 || text.chars().any(char::is_control) {
            return Ok(None);
        }
        Ok(b.vars.get(&format!("{prefix}{}", text.to_lowercase())).cloned())
    }
    if value.starts_with('"') {
        resolve(b, prefix, &string(value)?, &mut 63)
    } else {
        Ok(number(value).ok().and_then(|n| b.vars.get(&format!("{prefix}{n}")).cloned()))
    }
}

fn selected_style(b: &Builder, prefix: &str, source: &str) -> Result<Option<String>> {
    let literal = source.trim().to_lowercase();
    if !b.vars.contains_key(&format!("string:{literal}"))
        && b.vars.never_set(&literal)
        && let Some(id) = b.vars.get(&format!("{prefix}{literal}"))
    {
        return Ok(Some(id.clone()));
    }
    reference(b, prefix, &expr::rhs(b, source)?)
}

type Alternatives<T> = Vec<(Option<String>, T)>;

/// Build only the reachable combinations. Each row or span resolves under the conditions
/// already chosen for the preceding ones.
fn select_each<T: Clone>(
    b: &Builder,
    alternatives: &mut Alternatives<T>,
    selector: &str,
    apply: impl Fn(&mut T, usize) -> Result<()>,
) -> Result<()> {
    for (guard, mut item) in std::mem::take(alternatives) {
        let mut branches = selections(b, &guard, selector)?;
        if branches.len() + alternatives.len() > 64 {
            return Err("text selection limit".into());
        }
        let Some((last_guard, last_id)) = branches.pop() else { return Err("missing text definition".into()) };
        for (test, id) in branches {
            let mut other = item.clone();
            if let Some(id) = id {
                apply(&mut other, id)?;
            }
            alternatives.push((test, other));
        }
        if let Some(id) = last_id {
            apply(&mut item, id)?;
        }
        alternatives.push((last_guard, item));
    }
    Ok(())
}

fn register<T>(b: &mut Builder, alternatives: Alternatives<T>, put: impl Fn(&mut Definitions, T) -> Result<usize>) -> Result<String> {
    let mut result: Option<String> = None;
    for (guard, item) in alternatives.into_iter().rev() {
        let id = put(&mut b.lettering, item)?.to_string();
        result = Some(match result {
            Some(other) => {
                let test = guard.ok_or("incomplete text selection")?;
                b.shared.keep(format!("if({test},{id},{other})"))?
            }
            None => id,
        });
    }
    result.ok_or_else(|| "empty text selection".into())
}

/// Several independent style names need not multiply into a paragraph per
/// combination. The native run already has expressions for its height and
/// three face bits. Only combine styles whose remaining properties agree.
fn packed_style(b: &Builder, selector: &str) -> Result<Option<Style>> {
    let arms = selections(b, &b.guard, selector)?;
    if arms.len() < 2 {
        return Ok(None);
    }
    let style = |id: Option<usize>| b.lettering.styles.get(id?).map(Rc::as_ref);
    let Some(base) = arms.last().and_then(|(_, id)| style(*id)) else { return Ok(None) };
    if arms.iter().any(|(_, id)| {
        style(*id).is_none_or(|s| {
            s.family != base.family
                || s.anchor != base.anchor
                || s.attrs.get("anchor") != base.attrs.get("anchor")
                || (s.face ^ base.face) & !7 != 0
                || number(&s.height).is_ok_and(|h| h <= 0. || h > 100.)
        })
    }) {
        return Ok(None);
    }
    let mut result = base.clone();
    for (guard, id) in arms.into_iter().rev().skip(1) {
        let test = guard.ok_or("incomplete text selection")?;
        let own = style(id).ok_or("unknown paragraph style")?;
        let choose = |yes: &str, no: &str| b.shared.keep(format!("if({test},{yes},{no})"));
        if own.height != result.height {
            result.height = choose(&own.height, &result.height)?;
        }
        for (bit, key) in [(1, "bold"), (2, "italic"), (4, "underline")] {
            let value = |s: &Style| s.attrs.get(key).cloned().unwrap_or_else(|| u8::from(s.face & bit != 0).to_string());
            let (yes, no) = (value(own), value(&result));
            if yes != no {
                result.attrs.insert(key.into(), choose(&yes, &no)?);
            }
        }
    }
    Ok(Some(result))
}

fn rows(b: &Builder, item: Paragraph, faces: &[(usize, String)]) -> Result<Alternatives<Paragraph>> {
    let mut rows = vec![(b.guard.clone(), item)];
    for &(index, ref selector) in faces {
        select_each(b, &mut rows, selector, |p, id| {
            let style = b.lettering.styles.get(id).ok_or("unknown paragraph style")?.clone();
            if index == 0 {
                p.style = style;
            } else {
                p.changes[index - 1].style = Some(style);
            }
            Ok(())
        })?;
    }
    Ok(rows)
}

fn row(b: &mut Builder, item: Paragraph, mut faces: Vec<(usize, String)>) -> Result<String> {
    let alternatives = if faces.len() < 2 {
        rows(b, item, &faces)?
    } else {
        match rows(b, item.clone(), &faces) {
            Err(why) if why == "text selection limit" => {
                for (_, selector) in &mut faces {
                    if let Some(style) = packed_style(b, selector)? {
                        *selector = remember_style(b, style)?;
                    }
                }
                rows(b, item, &faces)?
            }
            other => {
                // Count a default style owned only by the finished paragraph
                // against the same budget as a paragraph with a single span.
                drop(item);
                other?
            }
        }
    };
    register(b, alternatives, |defs, p| {
        defs.reserve(p.size())?;
        defs.paragraphs.push(Rc::new(p));
        Ok(defs.paragraphs.len())
    })
}

fn substitute(s: &str, id: &str, part: &str) -> Result<String> {
    let mut joined = String::new();
    for (i, piece) in s.split(expr::CHOSEN).enumerate() {
        if i % 2 == 0 {
            joined.push_str(piece);
        } else if piece == id {
            joined.push_str(part);
        } else {
            joined.push(expr::CHOSEN);
            joined.push_str(piece);
            joined.push(expr::CHOSEN);
        }
        if joined.len() > 8192 {
            return Err("text choice limit".into());
        }
    }
    Ok(joined)
}

pub(super) fn define(b: &mut Builder, source: &str, rich: bool) -> Result<()> {
    let (name, args) = header(b, source)?;
    let key = key(&name)?;
    let mut attrs = Attributes::new();
    let (family, height, anchor, face) = match args[..] {
        [family, height, face] if rich => (family, height, 7, face),
        [family, height, anchor, face] => (family, height, index(b, anchor, 9, &mut attrs)?, face),
        _ => return Err("invalid definition".into()),
    };
    let family = string(&expr::rhs(b, family)?)?;
    let height = expr::expr(b, height)?;
    b.vars.insert(format!("{STYLE}{key}"), height.clone());
    if family.trim().is_empty() || family.chars().count() > 250 || family.chars().any(char::is_control) {
        return Err("missing or invalid font".into());
    }
    let value = expr::expr(b, face)?;
    let face = if let Some(face) = cases::settled(&b.shared, &b.guard, &value) {
        face
    } else {
        let n = b.shared.keep(value)?;
        for (bit, key) in [(1, "bold"), (2, "italic"), (4, "underline")] {
            let expr = format!("(rounddown(({n})/{bit})-2*rounddown(({n})/{}))", bit * 2);
            attrs.insert(key.into(), b.shared.keep(expr)?);
        }
        0.
    };
    if !(0.0..=255.0).contains(&face) {
        return Err("invalid face".into());
    }
    let id = remember_style(b, Style { family, height, anchor, face: face as u8, attrs })?;
    b.vars.insert(format!("{FACE}{key}"), id);
    Ok(())
}

fn remember_style(b: &mut Builder, style: Style) -> Result<String> {
    if b.lettering.styles.last().map(Rc::as_ref) != Some(&style) {
        b.lettering.reserve(style.family.len() + style.height.len() + bytes(&style.attrs) + 128)?;
        b.lettering.styles.push(Rc::new(style));
    }
    Ok(b.lettering.styles.len().to_string())
}

pub(super) fn select(b: &mut Builder, source: &str) -> Result<()> {
    for prefix in [STYLE, FACE] {
        let own = selected_style(b, prefix, source)?;
        if let Some(value) = own {
            b.vars.insert(prefix.into(), value);
        } else {
            b.vars.remove(prefix);
        }
    }
    if !b.vars.contains_key(FACE) {
        return Err("unresolved style".into());
    }
    Ok(())
}

/// Keep a direct, unmodified text parameter live in STW. Equality of
/// two defaults is not evidence that they refer to the same input.
pub(super) fn measured_input(b: &Builder, source: &str, actual: &str) -> Option<String> {
    let source = source.trim();
    if !b.shared.on || source.len() > 255 || !source.chars().all(|c| c == '_' || c.is_alphanumeric()) {
        return None;
    }
    let key = source.to_lowercase();
    let (field, original) = b.vars.get(&format!("{INPUT}{key}"))?.split_once('\0')?;
    if field.starts_with('\u{2}') || original != actual || original.is_empty() || original.chars().count() > 256 {
        return None;
    }
    let id = cases::settled(&b.shared, &b.guard, b.vars.get(FACE)?)?;
    let style = b.lettering.styles.get((id as usize).checked_sub(1)?)?;
    let input = format!("Input_{field}");
    let flag = |name: &str, bit: u8| style.attrs.get(name).cloned().unwrap_or_else(|| u8::from(style.face & bit != 0).to_string());
    let (bold, italic) = (flag("bold", 1), flag("italic", 2));
    let height = &style.height;
    let mut measures = b.shared.measures.borrow_mut();
    let key = format!("advance({input},{id},{height},{bold},{italic})");
    if measures.len() >= openarchistudio_oas::MAX_TEXT_TYPES && !b.shared.names.borrow().contains_key(&key) {
        return None;
    }
    let name = b.shared.named(key, 0).ok()?;
    measures.entry(name.clone()).or_insert_with(|| {
        let local = json!({"name":name,"formula":height,"measure":{"input":input,"font":style.family,"bold":bold,"italic":italic}});
        (local, original.to_owned())
    });
    Some(name)
}

fn current(b: &Builder) -> Rc<Style> {
    lookup(b, FACE, &b.lettering.styles)
        .cloned()
        .unwrap_or_else(|| Rc::new(Style { height: b.vars.get(STYLE).cloned().unwrap_or_else(|| "3".into()), ..Default::default() }))
}

/// The script reads ordinary strings throughout. Beside a string, remember
/// either its source parameter or a template constructed from such parameters.
/// A control character distinguishes a template from a source identifier.
pub(super) const INPUT: &str = "\u{2}input:";

pub(super) fn associate(vars: &mut Variables, key: &str, template: &str) {
    if vars.len() < MAX_VARIABLES
        && template.len() <= 4096
        && !template.contains('\0')
        && let Some(actual) = vars.get(&format!("string:{key}"))
    {
        vars.insert(format!("{INPUT}{key}"), format!("\u{2}{template}\0{actual}"));
    }
}

/// Keep only direct names, concrete cells and concatenation with quoted
/// strings. The exact value check rejects stale links; equality alone
/// never establishes one. In particular a transformation is not a copy.
pub(super) fn passing(b: &mut Builder, mut source: &str, actual: &str) -> Option<String> {
    if !b.shared.on || source.len() > 8192 {
        return None;
    }
    let (mut text, mut template, mut linked) = (String::new(), String::new(), false);
    for _ in 0..64 {
        if let Some((literal, rest)) = expr::quoted(source) {
            text.push_str(literal);
            template.push_str(literal);
            source = rest;
        } else {
            let end = source.find('+').unwrap_or(source.len());
            let part = source[..end].trim();
            if !part.chars().all(|c| c.is_alphanumeric() || c.is_whitespace() || matches!(c, '_' | '[' | ']')) {
                return None;
            }
            let key = expr::target(b, part).ok()?;
            if key.contains(cells::INDEX) {
                return None;
            }
            let value = b.vars.get(&format!("string:{key}"))?;
            text.push_str(value);
            if let Some((field, original)) = b.vars.get(&format!("{INPUT}{key}")).and_then(|v| v.split_once('\0')) {
                if original != value {
                    return None;
                }
                if let Some(copy) = field.strip_prefix('\u{2}') {
                    template.push_str(copy);
                } else {
                    let input = format!("Input_{field}");
                    b.lettering.inputs.insert(input.clone(), value.clone());
                    template.push_str(&format!("{}{input}{}", expr::FOLLOWS, expr::FOLLOWS));
                }
                linked = true;
            } else {
                template.push_str(value);
            }
            source = &source[end..];
        }
        if template.len() > 4096 || text.len() > actual.len() {
            return None;
        }
        source = source.trim_start();
        if source.is_empty() {
            return (linked && text == actual).then_some(template);
        }
        source = source.strip_prefix('+')?;
    }
    None
}

/// Appending a field only when it is nonempty is still a copy when
/// the destination is an empty literal. A separator chosen from the old
/// destination must then be empty too. Preserve this identity for display
/// without executing a skipped arm or assigning its temporary variables.
pub(super) fn optional_append(b: &mut Builder, condition: &str, body: &flow::Lines) {
    fn ident(name: &str) -> Option<String> {
        let name = name.trim();
        (name.len() <= 255
            && name.starts_with(|c: char| c.is_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_alphanumeric() || c == '_'))
        .then(|| name.to_lowercase())
    }
    fn literal(raw: &str) -> Option<&str> {
        let (part, tail) = expr::quoted(raw)?;
        tail.trim().is_empty().then_some(part)
    }
    fn nonempty(check: &str) -> Option<String> {
        let (name, value) = check.split_once("<>")?;
        if !literal(value)?.is_empty() {
            return None;
        }
        ident(name)
    }
    fn copy(condition: &str, body: &flow::Lines) -> Option<(String, String)> {
        if !matches!(body.len(), 1 | 6) || body.iter().any(|(_, line)| line.len() > 8192) {
            return None;
        }
        let source = nonempty(condition)?;
        let ((_, store), setup) = body.split_last()?;
        let (target, rhs) = store.split_once('=')?;
        let target = ident(target)?;
        let (prefix, field) = rhs.rsplit_once('+')?;
        if ident(field)? != source || source == target {
            return None;
        }
        let row = if let [(_, test), (_, yes), (_, otherwise), (_, no), (_, end)] = setup {
            let lower = test.to_ascii_lowercase();
            let guard = lower.strip_prefix("if")?.strip_suffix("then")?;
            let (yes_name, yes_value) = yes.split_once('=')?;
            let (no_name, no_value) = no.split_once('=')?;
            let (row, sep) = prefix.split_once('+')?;
            let sep = ident(sep)?;
            if nonempty(guard)? != target
                || !otherwise.eq_ignore_ascii_case("else")
                || !end.eq_ignore_ascii_case("endif")
                || sep == target
                || sep == source
                || ident(yes_name)? != sep
                || ident(no_name)? != sep
                || literal(yes_value).is_none()
                || !literal(no_value)?.is_empty()
            {
                return None;
            }
            row
        } else {
            prefix
        };
        (ident(row)? == target).then_some((target, source))
    }
    if b.shared.on
        && let Some((target, source)) = copy(condition, body)
        && b.vars.get(&format!("string:{target}")).is_some_and(String::is_empty)
        && !b.vars.contains_key(&format!("{INPUT}{target}"))
        && let Some(template) = passing(b, &source, "")
    {
        associate(&mut b.vars, &target, &template);
    }
}

fn display(b: &mut Builder, source: &str, value: String) -> Result<String> {
    if value.starts_with('"') {
        let text = string(&value)?;
        return Ok(passing(b, source, &text).unwrap_or(text));
    }
    if number(&value).is_ok() {
        return Ok(value);
    }
    Ok(format!("{}{}{}", expr::FOLLOWS, value, expr::FOLLOWS))
}

pub(super) fn paragraph(b: &mut Builder, source: &str, lines: &flow::Lines) -> Result<()> {
    let (name, args) = header(b, source)?;
    // A block accepts both literals and paragraph names. Reserve zero for a failed
    // declaration so that a later reference never prints its name or an older definition.
    let mut warnings = BTreeSet::new();
    let id = match paragraph_content(b, &args, lines, &mut warnings) {
        Ok(id) => id,
        Err(why) => {
            bind(b, PARA, name, "0".into())?;
            return Err(why);
        }
    };
    bind(b, PARA, name, id)?;
    warnings_result(warnings)
}

fn paragraph_content(b: &mut Builder, args: &[&str], lines: &flow::Lines, warnings: &mut BTreeSet<String>) -> Result<String> {
    let [align, first, left, right, spacing, ref tabs @ ..] = args[..] else { return Err("invalid paragraph".into()) };
    let mut attrs = Attributes::new();
    let mut item = Paragraph {
        style: current(b),
        pen: b.vars.get(PEN).cloned(),
        text: String::new(),
        changes: Vec::new(),
        spacing: attribute(b, &mut attrs, "line_spacing", spacing, 1., LINE_PITCH)?,
        align: index(b, align, 4, &mut attrs)?,
        margins: Vec::new(),
        attrs,
    };
    let offsets = [first, left, right].into_iter().chain(tabs.iter().copied());
    if tabs.len() > 256 {
        warnings.insert("too many tab stops".to_owned());
    } else {
        for raw in offsets {
            match expr::expr(b, raw).and_then(|v| b.shared.keep(v)) {
                Ok(value) => item.margins.push(value),
                Err(why) => {
                    item.margins.push("0".to_owned());
                    warnings.insert(format!("paragraph offset: {why}"));
                }
            }
        }
        if item.margins.iter().all(|s| number(s) == Ok(0.)) {
            item.margins.clear();
        }
    }
    let mut faces: Vec<_> = b.vars.get(FACE).map(|id| (0, id.clone())).into_iter().collect();
    for (_, line) in lines {
        b.step()?;
        let (op, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let (op, rest) =
            if op.eq_ignore_ascii_case("set") { rest.trim().split_once(char::is_whitespace).unwrap_or((rest, "")) } else { (op, rest) };
        if op.eq_ignore_ascii_case("style") {
            let style = match selected_style(b, FACE, rest) {
                Ok(Some(style)) => style,
                Ok(None) => {
                    warnings.insert("unknown paragraph style".to_owned());
                    continue;
                }
                Err(problem) => {
                    warnings.insert(problem);
                    continue;
                }
            };
            if item.text.is_empty() {
                faces.clear();
            } else {
                item.change()?;
            }
            faces.push((item.changes.len(), style));
        } else if op.eq_ignore_ascii_case("pen") {
            let own = pen(b, rest, &mut Default::default())?;
            if item.text.is_empty() {
                item.pen = Some(own);
            } else {
                item.change()?.pen = Some(own);
            }
        } else {
            let text = display(b, line, expr::rhs(b, line)?)?;
            if item.text.len() + text.len() > 4096 {
                return Err("paragraph length limit".into());
            }
            item.text.push_str(&text);
        }
    }
    row(b, item, faces)
}

fn warnings_result(warnings: BTreeSet<String>) -> Result<()> {
    if warnings.is_empty() { Ok(()) } else { Err(warnings.into_iter().collect::<Vec<_>>().join(", ")) }
}

fn block(b: &mut Builder, source: &str, counted: bool) -> Result<()> {
    let (name, args) = header(b, source)?;
    let [width, anchor, angle, wide, tracking, paper, rows @ ..] = &args[..] else { return Err("invalid block".into()) };
    let mut rows = rows;
    if counted {
        let (count, rest) = rows.split_first().ok_or("missing paragraph count")?;
        if fixed(b, count)? != rest.len() as f64 {
            return Err("invalid paragraph count".into());
        }
        rows = rest;
    }
    let mut attrs = Attributes::new();
    let group = Block {
        paragraphs: Vec::new(),
        width: expr::expr(b, width)?,
        anchor: index(b, anchor, 9, &mut attrs)?,
        angle: expr::expr(b, angle)?,
        wide: attribute(b, &mut attrs, "width_factor", wide, 1., 1.)?,
        tracking: attribute(b, &mut attrs, "tracking", tracking, 1., 1.)?,
        attrs,
        paper: fixed(b, paper)? != 0.,
    };
    let mut groups = vec![(b.guard.clone(), group)];
    for arg in rows {
        let value = expr::rhs(b, arg)?;
        let id = match reference(b, PARA, &value)? {
            Some(id) => id,
            None => {
                let item = Paragraph {
                    changes: Vec::new(),
                    text: display(b, arg, value)?,
                    style: current(b),
                    pen: b.vars.get(PEN).cloned(),
                    spacing: 1.,
                    align: 1,
                    margins: Vec::new(),
                    attrs: Default::default(),
                };
                let faces = b.vars.get(FACE).map(|id| (0, id.clone())).into_iter().collect();
                row(b, item, faces)?
            }
        };
        select_each(b, &mut groups, &id, |group, id| {
            group.paragraphs.push(b.lettering.paragraphs.get(id).ok_or("missing paragraph")?.clone());
            Ok(())
        })?;
    }
    let id = register(b, groups, |defs, group| {
        defs.reserve(group.width.len() + group.angle.len() + bytes(&group.attrs) + group.paragraphs.capacity() * 8 + 128)?;
        defs.blocks.push(group);
        Ok(defs.blocks.len())
    })?;
    bind(b, BLOCK, name, id)
}

/// A sequence of independent insertions has exponentially many spellings. Keep its shared
/// subexpressions as conditional fields, with a separate budget for each emitted mark.
#[derive(Default)]
struct Choices {
    ids: BTreeMap<usize, String>,
    names: BTreeMap<[String; 3], String>,
    bytes: usize,
    visited: usize,
}

impl Choices {
    fn field(&mut self, b: &Builder, id: usize) -> Result<String> {
        if let Some(name) = self.ids.get(&id) {
            return Ok(name.clone());
        }
        self.visited += 1;
        if self.visited > 63 {
            return Err("text choice limit".into());
        }
        let choices = b.shared.strings.borrow();
        let [test, yes, no] = choices.get(id).ok_or("unresolved text choice")?;
        // Each entry may reference only earlier choices, including in an untrusted string.
        let key = [test.clone(), self.template(b, yes, id)?, self.template(b, no, id)?];
        let name = if let Some(existing) = self.names.get(&key) {
            existing.clone()
        } else {
            self.bytes += key.iter().map(String::len).sum::<usize>();
            if self.bytes > 8192 || self.names.len() >= 32 {
                return Err("text choice limit".into());
            }
            let name = format!("Choice_{}", self.names.len() + 1);
            self.names.insert(key, name.clone());
            name
        };
        self.ids.insert(id, name.clone());
        Ok(name)
    }

    fn template(&mut self, b: &Builder, mut text: &str, parent: usize) -> Result<String> {
        let mut value = String::new();
        while let Some(at) = text.find([expr::FOLLOWS, expr::CHOSEN, '{']) {
            value.push_str(&text[..at]);
            let marker = text.as_bytes()[at] as char;
            if marker == '{' {
                return Err("literal brace in symbol text".into());
            }
            let (piece, rest) = text[at + 1..].split_once(marker).ok_or("invalid text field")?;
            text = rest;
            let name = if marker == expr::CHOSEN {
                let id = piece.parse::<usize>().ok().filter(|i| *i < parent).ok_or("unresolved text choice")?;
                self.field(b, id)?
            } else {
                let (formula, spec) = piece.split_once(':').map_or((piece, ""), |(v, _)| (v, &piece[v.len()..]));
                let name = if b.lettering.inputs.contains_key(formula) {
                    formula.to_owned()
                } else {
                    let name = b.shared.named(formula.to_owned(), 0)?;
                    if !name.starts_with("Value_") {
                        return Err("unbound text formula".into());
                    }
                    name
                };
                format!("{name}{spec}")
            };
            value.push_str(&format!("{{{name}}}"));
        }
        value.push_str(text);
        if value.chars().filter(|c| *c != BREAK).count() > 256
            || value.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t' | BREAK))
            || parent != usize::MAX && value.contains(BREAK)
        {
            return Err("invalid or oversized label".into());
        }
        Ok(value)
    }

    fn fields(self) -> Value {
        let mut result = json!({});
        for ([test, yes, no], name) in self.names {
            result[name] = json!({"test":test, "yes":yes, "no":no});
        }
        result
    }
}

/// Keep short alternatives as ordinary editable marks. A repeated field asks the same question
/// only once, including when a paragraph occurs on several lines.
fn versions(b: &Builder, text: &str, fields: &mut Choices) -> Result<Vec<(Option<String>, String)>> {
    if text.len() > 8192 {
        return Err("text choice limit".into());
    }
    let mut todo = vec![(b.guard.clone(), text.to_owned())];
    let mut done = Vec::new();
    let mut steps = 0;
    let mut compact = b.lettering.compact;
    while let Some((guard, s)) = todo.pop() {
        steps += 1;
        if steps > 63 {
            if !compact && text.contains(BREAK) {
                // A long suffix can have many independent fields. Expand only
                // the prefix that decides which run supplies the base style.
                compact = true;
                steps = 0;
                done.clear();
                todo.clear();
                todo.push((b.guard.clone(), text.to_owned()));
                continue;
            }
            return Ok(vec![(b.guard.clone(), fields.template(b, text, usize::MAX)?)]);
        }
        if let Some((prefix, rest)) = s.split_once(expr::CHOSEN)
            && (!compact || prefix.trim_matches([BREAK, '\n']).is_empty() && rest.contains(BREAK))
        {
            let (id, _) = rest.split_once(expr::CHOSEN).ok_or("invalid text choice")?;
            let choices = b.shared.strings.borrow();
            let [test, yes, no] = id.parse::<usize>().ok().and_then(|i| choices.get(i)).ok_or("unresolved text choice")?;
            for (cond, part) in [(flow::negated(test), no), (test.clone(), yes)] {
                if cases::settled(&b.shared, &guard, &cond) != Some(0.) {
                    let joined = substitute(&s, id, part)?;
                    todo.push((flow::guard(&b.shared, &guard, &cond)?, joined));
                }
            }
            continue;
        }
        let value = fields.template(b, &s, usize::MAX)?;
        if !value.trim().is_empty() {
            done.push((guard, value));
        }
    }
    Ok(done)
}

// A boundary stays with its text through the expansion of a conditional or numeric field.
// It never goes to the object. Runs there address characters of the resulting template.
const BREAK: char = '\u{1}';

struct Run<'a> {
    row: &'a Paragraph,
    style: &'a Style,
    pen: Option<&'a str>,
}

impl Run<'_> {
    fn overrides(&self, group: &Block, base: &Self, fallback: &str, solid: bool, warnings: &mut BTreeSet<String>) -> (Value, Value) {
        let style = self.style;
        let mut run = json!({});
        let mut binding = json!({});
        let pen = self.pen.unwrap_or(fallback);
        if pen != base.pen.unwrap_or(fallback) {
            binding["pen"] = json!(pen);
        }
        let align = (self.row.align - 1).min(2);
        if self.row.align != 4 && (align != (group.anchor - 1) % 3 || group.width != "0") {
            run["align"] = json!(["left", "center", "right"][align]);
        }
        if style.family != base.style.family {
            run["font"] = json!(style.family);
        }
        for (bit, name) in [(1, "bold"), (2, "italic"), (4, "underline")] {
            let own = style.attrs.get(name);
            let inherited = base.style.attrs.get(name);
            if let Some(expr) = own {
                if Some(expr) != inherited {
                    binding[name] = json!(expr);
                }
            } else if inherited.is_some() || (style.face ^ base.style.face) & bit != 0 {
                // A fixed regular face must clear a dynamic bold, italic or underline.
                run[name] = json!(style.face & bit != 0);
            }
        }
        if style.height != base.style.height {
            let height = if group.paper { style.height.clone() } else { mm(&style.height) };
            match number(&height) {
                Ok(h) if h > 0. && h <= 100. => run["size"] = json!(h),
                Ok(h) if h <= 0. || group.paper && !solid => {
                    warnings.insert(format!("invalid inline text height {h} mm, using the base height"));
                }
                _ => binding["size"] = json!(height),
            }
        }
        if style.face & !7 != 0 {
            warnings.insert(format!("extra face simplified (unsupported face bits {:#x})", style.face & !7));
        }
        (run, binding)
    }
}

fn formatted(group: &Block) -> Result<(String, Vec<Run<'_>>)> {
    let mut rich = String::new();
    let mut runs = Vec::new();
    for (i, p) in group.paragraphs.iter().enumerate() {
        if p.text.contains(BREAK) {
            return Err("invalid control character".into());
        }
        if i != 0 {
            rich.push('\n');
        }
        let mut last = 0;
        let mut style = p.style.as_ref();
        let mut pen = p.pen.as_deref();
        for change in p.changes.iter().map(Some).chain([None]) {
            let end = change.map_or(p.text.len(), |c| c.at);
            if rich.len() + end - last > 8192 || runs.len() >= 1000 {
                return Err("text block length limit".into());
            }
            if !runs.is_empty() {
                rich.push(BREAK);
            }
            rich.push_str(&p.text[last..end]);
            runs.push(Run { row: p, style, pen });
            if let Some(change) = change {
                style = change.style.as_deref().unwrap_or(style);
                pen = change.pen.as_deref().or(pen);
            }
            last = end;
        }
    }
    Ok((rich, runs))
}

struct Placement<'a> {
    frame: &'a Frame,
    at: [String; 2],
    depth: Option<String>,
}

fn label(b: &mut Builder, place: &Placement<'_>, group: &Block, base: &Run<'_>) -> Result<Value> {
    let (style, first) = (base.style, base.row);
    let at = &place.at;
    let height = if group.paper { style.height.clone() } else { mm(&style.height) };
    let width = if group.paper { group.width.clone() } else { mm(&group.width) };
    // A solid carries the whole frame, including reflections. Only turn the
    // block about its own anchor before applying that frame.
    let angle = if place.depth.is_some() { group.angle.clone() } else { place.frame.baseline(&group.angle, &b.shared)? };
    if number(&height).is_ok_and(|h| h <= 0.) {
        return Err("nonpositive text height".into());
    }
    let size = number(&height).ok().filter(|x| *x > 0. && *x <= 100.).unwrap_or(3.);
    let face = style.face;
    let pitch = LINE_PITCH * first.spacing;
    if !(0.1..=10.).contains(&group.wide) || !(0.1..=10.).contains(&group.tracking) || !(0.5..=10.).contains(&pitch) {
        return Err("invalid spacing".into());
    }
    let data = json!({"font":style.family,"size":size,"bold":face&1!=0,"italic":face&2!=0,"underline":face&4!=0,
        "width_factor":group.wide,"tracking":group.tracking,"line_spacing":pitch});
    if b.data["text_types"].is_null() {
        b.data["text_types"] = json!({});
    }
    let types = b.data["text_types"].as_object_mut().ok_or("text types")?;
    let name = if let Some((name, _)) = types.iter().find(|(_, t)| **t == data) {
        name.clone()
    } else {
        if types.len() >= openarchistudio_oas::MAX_TEXT_TYPES {
            return Err("too many text types".into());
        }
        let name = format!("{} {}", style.family, types.len() + 1);
        types.insert(name.clone(), data);
        name
    };
    let align = ["left", "center", "right"][(group.anchor - 1) % 3];
    let valign = ["top", "middle", "bottom"][(group.anchor - 1) / 3];
    let mut label = json!({"at":at,"height":height,"align":align,"valign":valign,"angle":angle,"text_type":name});
    let mut attrs = style.attrs.clone();
    attrs.remove("anchor");
    attrs.extend(first.attrs.clone());
    attrs.remove("paragraph");
    attrs.extend(group.attrs.clone());
    if !attrs.is_empty() {
        label["overrides"] = json!(attrs);
    }
    // The block's insertion anchor and each paragraph's alignment are independent.
    // Carry actual distances and the individual line pitch even when fields change length.
    if group.paragraphs.iter().any(|p| {
        !p.margins.is_empty()
            || p.align == 4
            || p.spacing != first.spacing
            || p.attrs.contains_key("paragraph")
            || p.attrs.get("line_spacing") != first.attrs.get("line_spacing")
    }) {
        let length = |s: &String| if group.paper { s.clone() } else { mm(s) };
        let mut paragraphs = Vec::new();
        for p in &group.paragraphs {
            let align = p.attrs.get("paragraph").cloned().unwrap_or_else(|| p.align.to_string());
            let spacing = p.attrs.get("line_spacing").cloned().unwrap_or_else(|| (LINE_PITCH * p.spacing).to_string());
            let indents = p.margins.get(..3).map_or_else(|| json!([0, 0, 0]), |m| json!(m.iter().map(length).collect::<Vec<_>>()));
            let mut row = json!({"align":align,"line_spacing":spacing,"indents":indents});
            if let Some(tabs) = p.margins.get(3..).filter(|tabs| !tabs.is_empty()) {
                row["tabs"] = json!(tabs.iter().map(length).collect::<Vec<_>>());
            }
            paragraphs.push(row);
        }
        label["overrides"]["paragraphs"] = Value::Array(paragraphs);
    }
    if !group.paper || place.depth.is_some() {
        label["size_mode"] = json!("model");
    } else if number(&height).is_err() {
        label["size_mode"] = json!("paper");
    }
    if number(&width).is_err() || number(&width).is_ok_and(|w| w > 0.) {
        label["wrap"] = json!(width);
    }
    Ok(label)
}

fn emit(b: &mut Builder, place: &Placement<'_>, group: &Block) -> Result<()> {
    let (rich, runs) = formatted(group)?;
    let mut choices = Choices::default();
    let values = versions(b, &rich, &mut choices)?;
    let fields = (!choices.names.is_empty()).then(|| choices.fields());
    let mut warnings = BTreeSet::new();
    let outer = b.guard.take();
    let before = b.vars.get(PEN).cloned();
    let result = values.into_iter().try_for_each(|(guard, value)| {
        if value.split(BREAK).count() != runs.len() {
            return Err("invalid text boundaries".into());
        }
        // The first fragment can be empty in just one spelling. In that case the next one
        // supplies the base type, including its dynamic height, face and pen.
        let parts = value.split(BREAK).zip(&runs);
        let Some((_, base)) = parts.clone().find(|(part, _)| !part.trim_matches('\n').is_empty()) else { return Ok(()) };
        let mut spans = Vec::new();
        let mut styles = Vec::new();
        let mut indices = BTreeMap::new();
        let mut words = String::new();
        let mut start = 0;
        for (part, run) in parts {
            if part.is_empty() {
                continue;
            }
            words.push_str(part);
            let end = start + part.chars().count();
            if part.trim_matches('\n').is_empty() {
                start = end;
                continue;
            }
            let (mut span, binding) = run.overrides(group, base, before.as_deref().unwrap_or(OWN), place.depth.is_some(), &mut warnings);
            if binding.as_object().is_some_and(|o| !o.is_empty()) {
                let id = *indices.entry(binding.to_string()).or_insert_with(|| {
                    styles.push(binding);
                    styles.len() - 1
                });
                span["binding"] = json!(id);
            }
            if span.as_object().is_some_and(|o| !o.is_empty()) {
                span["from"] = json!(start);
                span["to"] = json!(end);
                spans.push(span);
            }
            start = end;
        }
        if words.trim().is_empty() {
            return Ok(());
        }
        let mut label = label(b, place, group, base)?;
        if !styles.is_empty() {
            label["overrides"]["run_styles"] = Value::Array(styles);
        }
        if let Some(fields) = &fields {
            label["overrides"]["choices"] = fields.clone();
        }
        if let Some(pen) = base.pen.or(before.as_deref()) {
            b.vars.insert(PEN.into(), pen.to_owned());
        } else {
            b.vars.remove(PEN);
        }
        if words.split('{').skip(1).filter_map(|s| s.split_once('}')).any(|(name, _)| b.lettering.inputs.contains_key(name)) {
            label["overrides"]["hide_empty"] = json!(true);
        }
        label["value"] = json!(words);
        label["runs"] = json!(spans);
        b.guard = guard;
        if let Some(depth) = &place.depth {
            let mut form = json!({"inscription":label,"to":depth,"material":b.surface,"allow_surface":true});
            place.frame.hold(&mut form)?;
            return b.body(form);
        }
        b.push("symbols", json!({"text":label}))
    });
    b.guard = outer;
    if let Some(pen) = before {
        b.vars.insert(PEN.into(), pen);
    } else {
        b.vars.remove(PEN);
    }
    result?;
    warnings_result(warnings)
}

/// A conditional name and the test for drawing it can ask the same questions
/// about several long text expressions. Expanding those expressions can exhaust
/// the case budget. Expose just the conjunctions along this path and let the
/// same solver treat each local as an independent value. A contradiction even
/// with that extra freedom proves the absent definition cannot be requested.
fn unreachable_name(shared: &Shared, guard: &Option<String>) -> bool {
    let Some(guard) = guard.as_ref().filter(|g| !shared.answers.is_empty() || g.contains("Value_")) else { return false };
    let mut pending = vec![guard.clone()];
    // A replay starts the view with an empty guard. Its answers still
    // constrain every declaration and use, even before the two drawings
    // are joined. Keep the final name selection as the question below.
    for (test, yes) in &shared.answers {
        pending.push(if *yes { test.clone() } else { flow::negated(test) });
    }
    let mut terms = Vec::new();
    let mut left = 64;
    while let Some(term) = pending.pop() {
        if left == 0 {
            return false;
        }
        left -= 1;
        let local = shared.formula(&term);
        if let Some(inner) = local.as_ref().unwrap_or(&term).strip_prefix("and").and_then(algebra::inner) {
            let Ok(parts) = arguments(inner) else { return false };
            if parts.len() > left {
                return false;
            }
            pending.extend(parts.into_iter().rev().map(str::to_owned));
        } else {
            terms.push(term);
        }
    }
    let Some(last) = terms.pop() else { return false };
    if terms.is_empty() || shared.answers.is_empty() && !last.contains("Value_") {
        return false;
    }
    let opaque = Shared { limits: shared.limits.clone(), ..Default::default() };
    cases::settled(&opaque, &Some(format!("and({})", terms.join(","))), &last) == Some(0.)
}

/// A simplification warning on one alternative must not suppress the other ones.
fn draw_each(b: &mut Builder, selector: &str, mut draw: impl FnMut(&mut Builder, usize) -> Result<()>) -> Result<()> {
    let alternatives = selections(b, &b.guard, selector)?;
    let outer = b.guard.take();
    let mut warnings = BTreeSet::new();
    for (guard, id) in alternatives {
        b.guard = guard;
        let result = match id {
            Some(id) => draw(b, id),
            None if unreachable_name(&b.shared, &b.guard) => Ok(()),
            None => Err("missing text definition".into()),
        };
        if let Err(why) = result {
            warnings.insert(why);
            if b.size > b.byte_limit {
                break;
            }
        }
    }
    b.guard = outer;
    warnings_result(warnings)
}

pub(super) fn command(b: &mut Builder, frame: &Frame, op: &str, source: &str, buffer: &mut queue::Buffer) -> Result<()> {
    if op.starts_with("textblock") {
        return block(b, source, op == "textblock_");
    }
    let args = arguments(source)?;
    let read = |b: &mut Builder, raw: &str| expr::expr(b, raw);
    let (at, depth, text) = match (op, args.as_slice()) {
        ("text2" | "richtext2", &[x, y, text]) => {
            let x = taken(b, x, buffer, read)?;
            let y = taken(b, y, buffer, read)?;
            (frame.profile(&mm(&x), &mm(&y))?, None, text)
        }
        ("text", &[d, reserved, text]) | ("richtext", &[_, _, d, reserved, text]) => {
            let at = if op == "richtext" {
                [mm(&taken(b, args[0], buffer, read)?), mm(&taken(b, args[1], buffer, read)?)]
            } else {
                ["0".into(), "0".into()]
            };
            let depth = mm(&taken(b, d, buffer, read)?);
            let reserved = taken(b, reserved, buffer, read)?;
            if cases::settled(&b.shared, &b.guard, &reserved) != Some(0.) {
                return Err("reserved operand must be zero".into());
            }
            (at, Some(depth), text)
        }
        _ => return Err("invalid label operands".into()),
    };
    let place = Placement { frame, at, depth };
    if matches!(op, "richtext" | "richtext2") {
        let reference = reference(b, BLOCK, &expr::rhs(b, text)?)?.ok_or("missing block")?;
        draw_each(b, &reference, |b, id| {
            let group = b.lettering.blocks.get(id).ok_or("missing block")?.clone();
            emit(b, &place, &group)
        })
    } else {
        let value = taken(b, text, buffer, |b, raw| expr::rhs(b, raw))?;
        let words = display(b, text, value)?;
        if let Some(reference) = b.vars.get(FACE).cloned() {
            draw_each(b, &reference, |b, id| {
                let style = b.lettering.styles.get(id).ok_or("missing style")?.clone();
                plain(b, &place, style, words.clone())
            })
        } else {
            plain(b, &place, current(b), words)
        }
    }
}

fn plain(b: &mut Builder, place: &Placement<'_>, style: Rc<Style>, words: String) -> Result<()> {
    let anchor = style.anchor;
    let mut attrs = Attributes::new();
    if let Some(a) = style.attrs.get("anchor") {
        attrs.insert("anchor".into(), a.clone());
    }
    let para = Paragraph {
        attrs: Default::default(),
        changes: Vec::new(),
        style,
        pen: b.vars.get(PEN).cloned(),
        text: words,
        spacing: 1.,
        align: (anchor - 1) % 3 + 1,
        margins: Vec::new(),
    };
    let group =
        Block { attrs, paragraphs: vec![Rc::new(para)], anchor, width: "0".into(), angle: "0".into(), wide: 1., tracking: 1., paper: true };
    emit(b, place, &group)
}

#[test]
fn plan_text_conditional_declaration_omits_only_impossible_missing_names() {
    let mut b = Builder::new();
    b.shared.on = true;
    let a = b.shared.named("if(and(A,B,C,D,E),1,0)".into(), 0).unwrap();
    let z = b.shared.named("if(and(F,G,H,I,J),1,0)".into(), 0).unwrap();
    let selector = format!("if(and({a},{z}),1,if(and(not({a}),{z}),2,if(and({a},not({z})),3,0)))");
    let visible = b.shared.named(format!("and(Draw,or({a},{z}))"), 0).unwrap();
    b.guard = Some(visible);
    let mut drawn = Vec::new();
    draw_each(&mut b, &selector, |_, id| {
        drawn.push(id);
        Ok(())
    })
    .unwrap();
    assert_eq!(drawn, [0, 1, 2]);
    b.guard = Some("Draw".into());
    assert_eq!(draw_each(&mut b, &selector, |_, _| Ok(())).unwrap_err(), "missing text definition");
}

#[test]
fn plan_text_conditional_declaration_uses_replay_answers_only_inside_their_view() {
    let mut b = Builder::new();
    b.shared.on = true;
    let a = b.shared.named("if(and(A,B,C,D,E),1,0)".into(), 0).unwrap();
    let z = b.shared.named("if(and(F,G,H,I,J),1,0)".into(), 0).unwrap();
    // Each of the two single fields names its own block. The combined
    // block is declared and drawn in the other replay.
    let selector = format!("if(and(not({a}),{z}),1,if(and({a},not({z})),2,0))");
    b.guard = Some(format!("or({a},{z})"));
    let both = format!("and({a},{z})");
    b.shared.answers.push((both.clone(), false));
    let mut drawn = Vec::new();
    draw_each(&mut b, &selector, |_, id| {
        drawn.push(id);
        Ok(())
    })
    .unwrap();
    assert_eq!(drawn, [0, 1]);
    b.shared.answers.pop();
    assert_eq!(draw_each(&mut b, &selector, |_, _| Ok(())).unwrap_err(), "missing text definition");
    b.shared.answers.push((both, true));
    assert_eq!(draw_each(&mut b, &selector, |_, _| Ok(())).unwrap_err(), "missing text definition");
}

#[test]
fn plan_text_conditional_declaration_renames_only_the_selected_paragraph_and_block() {
    let entry = Entry {
        path: "Card.gsm".into(),
        part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
        ..Entry::default()
    };
    let mut own = source::Scripts::default();
    own.scalar("upper", "yesno", 1.).unwrap();
    own.by_role.insert(
        "2DSC".into(),
        r#"paragraph "row.a" 1,0,0,0,1
            "Original"
        endparagraph
        textblock "block.a" 0,1,0,1,1,1,"row.a"
        if upper then suffix = "A" else suffix = "B"
        paragraph "row." + suffix 1,0,0,0,1
            "Updated"
        endparagraph
        textblock "block." + suffix 0,1,0,1,1,1,"row." + suffix
        richtext2 0,0,"block.a"
        richtext2 1,0,"block." + suffix"#
            .into(),
    );
    let (result, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((own, None)));
    let def = result.definition.unwrap();
    let marks = def["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 3, "{marks:?}");
    let original = marks.iter().find(|m| m["text"]["value"] == "Original").unwrap();
    assert!(original["visible"].as_str().is_some_and(|s| s.contains("not(Input_upper)")), "{original}");
    let updated = marks.iter().filter(|m| m["text"]["value"] == "Updated").collect::<Vec<_>>();
    assert_eq!(updated.len(), 2);
    assert!(updated.iter().any(|m| m["visible"] == "Input_upper"), "{updated:?}");
    assert!(updated.iter().any(|m| m["visible"].is_null()), "{updated:?}");
}

#[test]
fn plan_text_conditional_declaration_is_atomic_on_invalid_names() {
    let mut b = Builder::new();
    b.shared.on = true;
    bind(&mut b, BLOCK, "prior".into(), "1".into()).unwrap();
    let name = expr::chosen(&b.shared, "Flag", "prior", &"x".repeat(513));
    assert!(bind(&mut b, BLOCK, name, "2".into()).is_err());
    assert_eq!(reference(&b, BLOCK, r#""prior""#).unwrap().as_deref(), Some("1"));
}

#[test]
fn plan_text_controls_compact_fields_still_choose_the_first_visible_style() {
    let mut b = Builder::new();
    b.shared.on = true;
    let mut text = expr::chosen(&b.shared, "Show", "A", "");
    text.push(BREAK);
    text.push_str("Room");
    for i in 0..7 {
        text.push_str(&expr::chosen(&b.shared, &format!("Flag{i}"), "1", "2"));
    }
    let mut fields = Choices::default();
    let rows = versions(&b, &text, &mut fields).unwrap();
    assert!(rows.iter().any(|(_, s)| s.starts_with(BREAK)), "{rows:?}");
    assert!(rows.iter().any(|(_, s)| s.starts_with('A')));
    assert!(fields.names.len() <= 7);
}

#[test]
fn plan_text_controls_first_visible_run_supplies_the_font_size_and_pen() {
    let entry = Entry {
        path: "Note.gsm".into(),
        part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
        ..Entry::default()
    };
    let mut own = source::Scripts::default();
    own.scalar("show", "yesno", 1.).unwrap();
    own.scalar("size", "number", 3.).unwrap();
    own.scalar("face", "integer", 2.).unwrap();
    own.constant("ink".into(), "8".into()).unwrap();
    own.pens.insert("ink".into());
    own.by_role.insert(
        "2DSC".into(),
        r#"define style{2} "number" "Arial",2,0
        define style{2} "name" "Georgia",size,face
        if show then prefix = "A" else prefix = ""
        if prefix = "" then gap = "" else gap = " "
        paragraph "line" 1,0,0,0,1
            style "number"
            pen 3
            prefix
            gap
            style "name"
            pen ink
            "Room"
        endparagraph
        textblock "block" 0,1,0,1,1,1,"line"
        richtext2 0,0,"block""#
            .into(),
    );
    let (result, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((own, None)));
    let def = result.definition.unwrap();
    let marks = def["symbols"].as_array().unwrap();
    let find = |text: &str| marks.iter().find(|m| m["text"]["value"] == text).unwrap_or_else(|| panic!("{def}"));
    let both = find("A Room");
    assert_eq!(both["pen"], 3);
    assert_eq!(both["text"]["runs"][0]["font"], "Georgia");
    assert_eq!(both["text"]["runs"][0]["binding"], 0);
    let params = &both["text"]["overrides"]["run_styles"][0];
    assert_eq!(params["pen"], "Input_ink");
    assert_eq!(params["size"], "Input_size");
    for name in ["bold", "italic", "underline"] {
        assert!(params[name].is_string());
    }
    let name = find("Room");
    assert_eq!(name["pen"], "Input_ink", "{def}");
    assert_eq!(name["text"]["height"], "Input_size");
    assert!(name["text"]["overrides"]["italic"].is_string());
    assert_eq!(def["text_types"][name["text"]["text_type"].as_str().unwrap()]["font"], "Georgia");
}
