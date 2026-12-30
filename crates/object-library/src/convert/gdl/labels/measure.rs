//! Approximate named style metrics in paper millimetres and TEXTBLOCK_INFO in the block's
//! own units (paper millimetres or model metres). The script applies GLOB_SCALE itself.
use super::*;

fn sum(s: &Shared, a: &str, b: &str) -> Result<String> {
    match (number(a), number(b)) {
        (Ok(a), Ok(b)) => Ok((a + b).to_string()),
        _ => s.keep(add(a, b)),
    }
}

fn largest(s: &Shared, a: &str, b: &str) -> Result<String> {
    if a == b || b == "0" {
        return Ok(a.into());
    }
    if a == "0" {
        return Ok(b.into());
    }
    match (number(a), number(b)) {
        (Ok(a), Ok(b)) => Ok(a.max(b).to_string()),
        _ => s.keep(format!("max({a},{b})")),
    }
}

fn select(s: &Shared, test: &str, yes: String, no: String) -> Result<String> {
    if yes == no { Ok(yes) } else { s.keep(format!("if({test},{yes},{no})")) }
}

/// Estimate decimal fields using the same advances as literal text. Count
/// digits after rounding in the displayed unit. A wider quantity can change
/// which row controls the frame, even when the name itself is unchanged.
fn decimal(s: &Shared, field: &str, height: &str) -> Result<String> {
    use openarchistudio_oas::number::decimal_field;
    let Some((value, spec)) = field.split_once(':').and_then(|(v, f)| decimal_field(f).map(|layout| (v, layout))) else {
        return expr::width(s, "0000", height);
    };
    let value = s.keep(value.to_owned())?;
    let scale = 10_f64.powi(spec.places as i32);
    let absolute = frame::scale(&format!("abs({value})"), spec.multiplier);
    let rounded = s.named(format!("(round(({absolute})*({scale})))/({scale})"), 0)?;
    let digits = format!("(1)+(rounddown(log(max(1,{rounded}))))");
    let mut width = s.keep(frame::product(&expr::width(s, "0", height)?, &digits))?;
    if spec.places > 0 {
        let mut tail = expr::width(s, &format!(".{}", "0".repeat(spec.places)), height)?;
        if spec.trim_integers {
            tail = select(s, &format!("({rounded})>(rounddown({rounded}))"), tail, "0".into())?;
        }
        width = sum(s, &width, &tail)?;
    }
    let negative = format!("and(({value})<(0),({rounded})>(0))");
    sum(s, &width, &select(s, &negative, expr::width(s, "-", height)?, "0".into())?)
}

fn line_width(s: &Shared, line: &str, height: &str) -> Result<String> {
    if !line.contains(expr::FOLLOWS) {
        return expr::width(s, line, height);
    }
    let mut width = "0".to_owned();
    for (i, part) in line.split(expr::FOLLOWS).enumerate() {
        let piece = if i % 2 == 0 { expr::width(s, part, height)? } else { decimal(s, part, height)? };
        width = sum(s, &width, &piece)?;
    }
    Ok(width)
}

/// Estimate total height, descent and leading from the same layout as the native plan label.
/// A cap occupies one unit. The text cell extends 0.2 above it and 0.3 below its baseline,
/// leaving 0.1 between cells at the usual pitch. Never substitute the active style for a
/// missing named one, including on just one arm of a choice.
pub(in crate::convert::gdl) fn style_metrics(b: &Builder, name: &str) -> Result<[String; 3]> {
    let selector = reference(b, FACE, &json!(name).to_string())?.ok_or("missing style")?;
    let mut height = None;
    for (guard, id) in selections(b, &b.guard, &selector)?.into_iter().rev() {
        let style = id.and_then(|id| b.lettering.styles.get(id)).ok_or("missing style")?;
        if cases::settled(&b.shared, &guard, &style.height).is_some_and(|h| h <= 0.) {
            return Err("invalid style height".into());
        }
        height = Some(if let Some(other) = height {
            let test = guard.ok_or("incomplete style selection")?;
            select(&b.shared, &test, style.height.clone(), other)?
        } else {
            style.height.clone()
        });
    }
    let height = height.ok_or("empty style selection")?;
    Ok([LINE_PITCH, 0.3, 0.1].map(|factor| frame::scale(&height, factor)))
}

struct Layout<'a> {
    shared: &'a Shared,
    limit: &'a str,
    stretch: String,
    remaining: usize,
}

/// Completed lines and the line still receiving spans. Styles on empty alternatives must
/// contribute neither width nor height.
#[derive(Clone)]
struct Lines {
    width: String,
    height: String,
    line: String,
    pitch: String,
}

impl Lines {
    fn empty() -> Self {
        Self { width: "0".into(), height: "0".into(), line: "0".into(), pitch: "0".into() }
    }
}

impl Layout<'_> {
    fn finish(&self, out: &mut Lines) -> Result<()> {
        let s = self.shared;
        let mut line = std::mem::replace(&mut out.line, "0".into());
        let mut pitch = std::mem::replace(&mut out.pitch, "0".into());
        if line != "0" && self.limit != "0" {
            // The estimate wraps by the number of characters that fit, without word breaking.
            let limit = self.limit;
            if let (Ok(limit), Ok(length)) = (number(limit), number(&line)) {
                if limit > 0. {
                    line = limit.to_string();
                    pitch = s.keep(frame::scale(&pitch, (length / limit).ceil().max(1.)))?;
                }
            } else {
                let rows = s.keep(format!("if(({limit})>0,max(1,0-rounddown((0-({line}))/max(0.000000001,{limit}))),1)"))?;
                pitch = s.keep(frame::product(&pitch, &rows))?;
                line = s.keep(format!("if(and(({limit})>0,({line})>0),{limit},{line})"))?;
            }
        }
        out.width = largest(s, &out.width, &line)?;
        out.height = sum(s, &out.height, &pitch)?;
        Ok(())
    }

    fn append(&mut self, out: &mut Lines, text: &str, height: &str, pitch: &str, depth: u8) -> Result<()> {
        if depth > 16 {
            return Err("text measurement depth limit".into());
        }
        self.remaining = self.remaining.checked_sub(text.len() + 1).ok_or("text measurement length limit")?;
        let s = self.shared;
        let mut pieces = text.split(expr::CHOSEN);
        while let Some(words) = pieces.next() {
            for (i, line) in words.split('\n').enumerate() {
                if i > 0 {
                    self.finish(out)?;
                }
                if !line.is_empty() {
                    let width = line_width(s, line, height)?;
                    out.line = sum(s, &out.line, &s.keep(frame::product(&width, &self.stretch))?)?;
                    out.pitch = largest(s, &out.pitch, pitch)?;
                }
            }
            let Some(id) = pieces.next() else { break };
            let index = id.parse::<usize>().map_err(|_| "invalid text choice")?;
            let [test, yes, no] = s.strings.borrow().get(index).cloned().ok_or("unresolved text choice")?;
            let mut other = out.clone();
            self.append(out, &yes, height, pitch, depth + 1)?;
            self.append(&mut other, &no, height, pitch, depth + 1)?;
            out.width = select(s, &test, std::mem::take(&mut out.width), other.width)?;
            out.height = select(s, &test, std::mem::take(&mut out.height), other.height)?;
            out.line = select(s, &test, std::mem::take(&mut out.line), other.line)?;
            out.pitch = select(s, &test, std::mem::take(&mut out.pitch), other.pitch)?;
        }
        Ok(())
    }
}

/// STW can control the position and visibility of the very string it measures.
/// Keep its choices and formatted numbers in the same units as TEXTBLOCK_INFO,
/// without applying a block's wrapping, stretch or interline spacing.
pub(in crate::convert::gdl) fn string_width(s: &Shared, text: &str, height: &str) -> Result<String> {
    if !s.on || s.structural || !text.contains([expr::CHOSEN, expr::FOLLOWS]) {
        return expr::width(s, text, height);
    }
    let start = s.list.borrow().len();
    let mut layout = Layout { shared: s, limit: "0", stretch: "1".into(), remaining: 32_768 };
    let mut out = Lines::empty();
    let width = layout.append(&mut out, text, height, "0", 0).and_then(|()| largest(s, &out.width, &out.line));
    if let Ok(width) = width {
        return Ok(width);
    }
    // Exceeding a measurement limit must not consume the drawing's formula
    // budget. The layout only appends local expressions through Shared::named.
    // A later expression can reuse one of the removed local numbers.
    s.choice_answers.take();
    let mut names = s.names.borrow_mut();
    for (_, formula) in s.list.borrow_mut().drain(start..) {
        names.remove(&formula);
    }
    drop(names);
    expr::width(s, text, height)
}

fn block_size(s: &Shared, group: &Block) -> Result<[String; 2]> {
    let (rich, runs) = formatted(group)?;
    let wide = group.attrs.get("width_factor").cloned().unwrap_or_else(|| group.wide.to_string());
    let tracking = group.attrs.get("tracking").cloned().unwrap_or_else(|| group.tracking.to_string());
    let stretch = s.keep(frame::product(&wide, &tracking))?;
    let mut layout = Layout { shared: s, limit: &group.width, stretch, remaining: 32_768 };
    let mut out = Lines::empty();
    for (text, run) in rich.split(BREAK).zip(runs) {
        let height = &run.style.height;
        let spacing = run.row.attrs.get("line_spacing").cloned().unwrap_or_else(|| (LINE_PITCH * run.row.spacing).to_string());
        let pitch = s.keep(frame::product(height, &spacing))?;
        layout.append(&mut out, text, height, &pitch, 0)?;
    }
    layout.finish(&mut out)?;
    Ok([out.width, out.height])
}

/// A block defined conditionally may use different styles and wrapping on each branch.
pub(in crate::convert::gdl) fn size(b: &Builder, name: &str) -> Result<[String; 2]> {
    let selector = reference(b, BLOCK, &json!(name).to_string())?.ok_or("missing block")?;
    let mut result: Option<[String; 2]> = None;
    for (guard, id) in selections(b, &b.guard, &selector)?.into_iter().rev() {
        let group = id.and_then(|id| b.lettering.blocks.get(id)).ok_or("missing block")?;
        let [w, h] = block_size(&b.shared, group)?;
        result = Some(if let Some([ow, oh]) = result {
            let test = guard.ok_or("incomplete text selection")?;
            [select(&b.shared, &test, w, ow)?, select(&b.shared, &test, h, oh)?]
        } else {
            [w, h]
        });
    }
    result.ok_or_else(|| "empty text selection".into())
}
