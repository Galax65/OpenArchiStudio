//! Native data and a bounded reader for the original .oas construction notation.
use super::*;

pub(super) fn compile(source: &str, legacy: bool) -> Result<Value> {
    if legacy || source.trim_start().starts_with('{') {
        let v: Value = serde_json::from_str(source).map_err(|e| e.to_string())?;
        if !legacy {
            return openarchistudio_oas::decode(v);
        }
        if !v["name"].is_string() {
            return Err("missing object name".into());
        }
        return Ok(v);
    }
    let mut b = Builder::new();
    let lines =
        source.lines().enumerate().filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#')).take(8193).collect::<Vec<_>>();
    if lines.len() > 8192 {
        return Err("line limit".into());
    }
    block(&mut b, &lines, 0)?;
    b.finish()
}

fn block(b: &mut Builder, lines: &[(usize, &str)], depth: u8) -> Result<()> {
    if depth > 16 || lines.is_empty() {
        return Err("missing or deeply nested block".into());
    }
    let indent = |s: &str| s.len() - s.trim_start().len();
    let margin = indent(lines[0].1);
    let mut i = 0;
    while i < lines.len() {
        b.step()?;
        let (n, raw) = lines[i];
        if raw.len() > 4096 || indent(raw) != margin {
            return Err(format!("line {}: indentation or length", n + 1));
        }
        let line = raw.trim();
        i += 1;
        if let Some(head) = line.strip_prefix("for ").and_then(|s| s.strip_suffix(':')) {
            let (name, range) = head.split_once(" in range(").ok_or("expected range loop")?;
            if !identifier(name) || b.vars.contains_key(name) {
                return Err("invalid or reused loop variable".into());
            }
            let limits = arguments(range.strip_suffix(')').ok_or("incomplete range")?)?
                .into_iter()
                .map(|s| s.parse::<i32>().map_err(|_| "integer loop bounds required"))
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let (mut value, end, step) = match limits.as_slice() {
                [end] => (0, *end, 1),
                [start, end] => (*start, *end, 1),
                [start, end, step] if *step != 0 => (*start, *end, *step),
                _ => return Err("invalid range".into()),
            };
            let start = i;
            while i < lines.len() && indent(lines[i].1) > margin {
                i += 1
            }
            if start == i {
                return Err("loop without a body".into());
            }
            while if step > 0 { value < end } else { value > end } {
                b.vars.insert(name.to_string(), value.to_string());
                block(b, &lines[start..i], depth + 1)?;
                value = value.checked_add(step).ok_or("loop overflow")?;
            }
            b.vars.remove(name);
        } else {
            statement(b, line).map_err(|e| format!("line {}: {e}", n + 1))?;
        }
    }
    Ok(())
}

fn identifier(s: &str) -> bool {
    s.len() <= 128 && s.starts_with(|c: char| c.is_alphabetic() || c == '_') && s.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn statement(b: &mut Builder, line: &str) -> Result<()> {
    if let Some((name, expression)) = line.split_once('=').filter(|(k, _)| identifier(k.trim())) {
        let name = name.trim();
        let expression = expression.trim();
        if let Some((kind, value)) =
            expression.split_once('(').filter(|(k, _)| matches!(*k, "length" | "material" | "number" | "angle" | "integer"))
        {
            let value = value.strip_suffix(')').ok_or("missing closing parenthesis")?.trim();
            let field = if name == "Sill" && b.data["category"] == "window" { "Sill Height" } else { name };
            let default = if kind == "material" { json!(string(value)?) } else { json!(number(value.trim_end_matches("mm"))?) };
            b.input(field, kind, default)?;
            b.vars.insert(name.to_owned(), field.to_string());
        } else {
            let value = b.expr(expression)?;
            b.vars.insert(name.to_string(), value);
        }
        return Ok(());
    }
    let (op, body) = line.split_once('(').ok_or("operation expected")?;
    let args = arguments(body.strip_suffix(')').ok_or("closing parenthesis expected")?)?;
    match (op, args.as_slice()) {
        ("object", [name, category]) if b.data.get("name").is_none() => {
            let name = string(name)?;
            let category = string(category)?;
            if matches!(category.as_str(), "door" | "window") {
                b.vars.insert("Wall".into(), "Wall Thickness".into());
                b.data["operation"] = json!(if category == "door" { "swing" } else { "fixed" });
            }
            b.data["category"] = json!(category);
            b.data["name"] = json!(name);
        }
        ("library_id", [key]) if b.data.get("library_id").is_none() => b.data["library_id"] = json!(string(key)?),
        ("localized_name", [locale, value]) => {
            let locale = string(locale)?;
            if !b.data["localized_names"][&locale].is_null() {
                return Err("duplicate language".into());
            }
            b.data["localized_names"][locale] = json!(string(value)?);
        }
        ("surface", [value]) => {
            b.surface = match b.vars.get(*value) {
                Some(name) => name.clone(),
                None => string(value)?,
            };
        }
        ("variant", [name, rest @ ..]) => {
            let name = string(name)?;
            if name.trim().is_empty() || b.data["types"].get(&name).is_some() {
                return Err("duplicate or empty variant".into());
            }
            let mut settings = json!({});
            for arg in rest {
                let (input, value) = arg.split_once('=').ok_or("variant input expected")?;
                let key = b.vars.get(input.trim()).ok_or("unknown variant input")?;
                settings[key] = if let Ok(v) = number(value) { json!(v) } else { json!(string(value.trim())?) };
            }
            b.data["types"][name] = settings;
        }
        _ => {
            let values = args.iter().map(|arg| b.expr(arg)).collect::<Result<Vec<_>>>()?;
            b.emit(op, &values)?;
        }
    }
    Ok(())
}
