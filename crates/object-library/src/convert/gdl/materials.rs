//! Surface references of 3D bodies. Keep the project's indices separate from
//! the negative references to colours defined in the part and its macros.
use super::*;

pub(super) const PREFIX: &str = "\u{2}localColour";
const INLINE: &str = "inline:";
const MATTE: &str = "inline:pen";

pub(super) fn key(name: &str) -> String {
    // No field or dictionary separators in a key joined as a scalar.
    let mut key = String::from(PREFIX);
    for byte in name.to_lowercase().bytes() {
        use std::fmt::Write;
        let _ = write!(key, "{byte:02x}");
    }
    key
}

/// The RGB components and the transparency coefficient of DEFINE MATERIAL.
/// Return whether its surface model has additional effects that need review.
pub(super) fn define(b: &mut Builder, source: &str) -> Result<bool> {
    let (source, additional) = flow::attribute_fields(source);
    let (name, tail) = expr::prefix(b, source.trim(), 4)?;
    let name = string(&name)?;
    if name.trim().is_empty() || name.len() > 256 || b.colours.len() >= 1024 {
        return Err("invalid name or local surface limit".into());
    }
    let args = arguments(tail.trim_start().trim_start_matches(','))?;
    let kind = expr::expr(b, args.first().ok_or("missing type")?)?.parse::<usize>().map_err(|_| "dynamic type")?;
    let base = match kind % 10 {
        0 => 16,
        1 => 9,
        2..=7 => 3,
        _ => return Err("unknown type".into()),
    };
    let extra = match kind / 10 {
        0 => 0,
        1 => 1,
        2 => 3,
        _ => return Err("unknown type".into()),
    };
    if args.len() != 1 + base + extra {
        return Err("wrong parameter count".into());
    }
    let read = |i: usize| {
        let value = expr::expr(b, args[i])?;
        if number(&value).is_ok_and(|x| !(0.0..=1.0).contains(&x)) {
            return Err("colour or transparency outside 0..1".to_owned());
        }
        b.shared.keep(value)
    };
    let colour = [read(1)?, read(2)?, read(3)?, if base >= 9 { read(7)? } else { "0".into() }];
    b.colours.push(colour);
    if kind / 10 == 2
        && b.tiles.is_some()
        && let Some(last) = args.last()
    {
        tiles::assign(b, last);
    }
    b.vars.insert(key(&name), format!("-{}", b.colours.len()));
    Ok(kind != 2 || additional)
}

/// A straight-line placement in a stored binary assembly keeps either the
/// name of the source parameter or an explicit project index.
pub(in crate::convert) fn stored(b: &mut Builder, raw: &str) -> Option<String> {
    let input = format!("Input_{raw}");
    if b.named.get(&input).is_some_and(|(kind, _)| *kind == source::MATERIAL) {
        return Some(input);
    }
    let index = raw.parse::<u32>().ok().filter(|n| *n > 0)?;
    read(b, Binding::Number(index.to_string()))
}

fn local(b: &Builder, index: i32) -> Option<String> {
    let n = index.unsigned_abs() as usize;
    (index < 0 && n <= b.colours.len()).then(|| format!("{INLINE}{n}"))
}

struct Selection {
    paint: String,
    /// An empty initial name followed by tests of one integer parameter.
    choices: Option<(String, Vec<i32>)>,
}

pub(in crate::convert) fn covered(def: &Value, lists: &BTreeSet<(String, Vec<i32>)>) -> bool {
    lists.iter().all(|(input, indices)| {
        let Some(p) = def["parameters"].as_array().into_iter().flatten().find(|p| p["name"] == input.as_str()) else { return false };
        let known = |v: &Value| v.as_f64().is_some_and(|n| indices.iter().any(|i| f64::from(*i) == n));
        p["kind"] == "integer"
            && p["formula"].is_null()
            && known(&p["value"])
            && p["input"]["choices"].as_array().is_some_and(|items| !items.is_empty() && items.iter().all(known))
    })
}

/// A conditional string can select a complete local name. Keep the same
/// test as the string, while leaving any unresolved project name for review.
/// Charge every visit, even when both branches refer to the same earlier text.
fn chosen(b: &Builder, guard: &Option<String>, name: &str, parent: usize, left: &mut usize) -> Option<Selection> {
    *left = left.checked_sub(1)?;
    let Some(id) = name.strip_prefix(expr::CHOSEN).and_then(|s| s.strip_suffix(expr::CHOSEN)) else {
        if name.is_empty() {
            return Some(Selection { paint: String::new(), choices: Some(Default::default()) });
        }
        if name.len() > 256 || name.contains([expr::CHOSEN, expr::FOLLOWS]) {
            return None;
        }
        // DEFINE MATERIAL may be guarded by the same test as the name.
        // The definition must exist throughout this arm, not just at the defaults.
        let index = cases::settled(&b.shared, guard, b.vars.get(&key(name))?)?;
        if index.fract() != 0. {
            return None;
        }
        return Some(Selection { paint: local(b, index as i32)?, choices: None });
    };
    let id = id.parse::<usize>().ok().filter(|i| *i < parent)?;
    let strings = b.shared.strings.borrow();
    let [test, yes, no] = strings.get(id)?;
    if let Some(answer) = cases::settled(&b.shared, guard, test) {
        return chosen(b, guard, if answer == 0. { no } else { yes }, id, left);
    }
    let yes = chosen(b, &flow::guard(&b.shared, guard, test).ok()?, yes, id, left)?;
    if yes.choices.is_some() {
        return None;
    }
    let mut no = chosen(b, &flow::guard(&b.shared, guard, &flow::negated(test)).ok()?, no, id, left)?;
    if let Some((input, indices)) = &mut no.choices {
        // Prove only direct comparisons. An arithmetic expression or a second
        // selector is not evidence that the final empty arm is impossible.
        let (key, value) = test.strip_prefix('(')?.strip_suffix(')')?.split_once(")=(")?;
        if !key.starts_with("Input_") || !expr::identifier(key) || (!input.is_empty() && input.as_str() != key) {
            return None;
        }
        *input = key.to_owned();
        indices.push(value.parse().ok()?);
    }
    let paint = b.shared.tint(test, yes.paint, no.paint);
    (!paint.is_empty()).then_some(Selection { paint, choices: no.choices })
}

/// The source may transmit a surface by an editable input, a project index
/// or a local name. Equal indices on two genuine inputs do not make them one.
pub(super) fn read(b: &mut Builder, binding: Binding) -> Option<String> {
    let index = match binding {
        Binding::Surface(_, value) if b.names(source::MATERIAL, &value) => return Some(b.shared.paint(value)),
        Binding::Text(name) if name.starts_with(expr::CHOSEN) => {
            let selection = chosen(b, &b.guard, &name, usize::MAX, &mut 32)?;
            if selection.paint.is_empty() {
                return None;
            }
            if let Some(choices) = selection.choices {
                if b.material_lists.len() >= MAX_INPUTS && !b.material_lists.contains(&choices) {
                    return None;
                }
                b.material_lists.insert(choices);
            }
            return Some(selection.paint);
        }
        Binding::Text(name) if name.len() <= 256 => b.vars.get(&key(&name))?.clone(),
        Binding::Number(index) => index,
        _ => return None,
    };
    let i = index.parse::<i32>().ok()?;
    if i < 0 {
        return local(b, i);
    }
    if i == 0 {
        let pen = b.vars.get(PEN)?;
        if number(pen).is_ok_and(|p| p != -1. && (!(1.0..=255.0).contains(&p) || p.fract() != 0.)) {
            return None;
        }
        return Some(MATTE.into());
    }
    let name = format!("Input_Surface_{i}");
    if !b.named.contains_key(&name) && b.named.len() >= 4096 {
        return None;
    }
    b.named.insert(name.clone(), (source::MATERIAL, index));
    Some(name)
}

/// A material choice and its local fallback. When both arms contain an
/// ordinary material, leave the original choice and all its formulas intact.
#[derive(Clone, Default)]
struct Paint {
    material: String,
    enabled: String,
    pen: Option<String>,
    rgb: Option<[String; 4]>,
}

impl Paint {
    fn plain(name: &str) -> Self {
        Self { material: if name == "0" { String::new() } else { name.into() }, enabled: "0".into(), ..Self::default() }
    }

    fn join(self, b: &Builder, test: &str, no: Self) -> Result<Self> {
        let choose = |a: &str, c: &str| if a == c { Ok(a.to_owned()) } else { b.shared.keep(format!("if({test},{a},{c})")) };
        let rgb = match (self.rgb, no.rgb) {
            (Some(a), Some(c)) => Some([choose(&a[0], &c[0])?, choose(&a[1], &c[1])?, choose(&a[2], &c[2])?, choose(&a[3], &c[3])?]),
            (a, c) => a.or(c),
        };
        let pen = match (self.pen, no.pen) {
            (None, None) => None,
            // A disabled tint never reads the pen. Only a choice with
            // another active tint (e.g. RGB) needs a zero in that arm.
            (a, c) if self.enabled == "0" || no.enabled == "0" => a.or(c),
            (a, c) => Some(choose(a.as_deref().unwrap_or("0"), c.as_deref().unwrap_or("0"))?),
        };
        Ok(Self { material: b.shared.tint(test, self.material, no.material), enabled: choose(&self.enabled, &no.enabled)?, pen, rgb })
    }
}

fn coat(b: &Builder, name: &str, mixed: &BTreeMap<String, Paint>) -> Result<Paint> {
    if name == MATTE {
        return Ok(Paint { enabled: "1".into(), pen: b.vars.get(PEN).cloned(), ..Paint::default() });
    }
    if let Some(id) = name.strip_prefix(INLINE) {
        let rgb = id.parse::<usize>().ok().and_then(|n| b.colours.get(n.checked_sub(1)?)).ok_or("unknown local surface")?;
        return Ok(Paint { enabled: "1".into(), rgb: Some(rgb.clone()), ..Paint::default() });
    }
    Ok(mixed.get(name).cloned().unwrap_or_else(|| Paint::plain(name)))
}

/// Follow only the two material arms of a choice, never the number in its
/// condition. Named results refer to earlier results. Visit each once and
/// combine them in definition order, without recursion on long trusses.
fn resolve(b: &Builder, name: &str) -> Result<Paint> {
    let mut plain = b.shared.plain_surfaces.borrow_mut();
    let mut pending = BTreeSet::new();
    let mut choices = BTreeMap::new();
    let mut mixed = BTreeMap::new();
    let index = |s: &str| s.strip_prefix("Value_").and_then(|i| i.parse::<usize>().ok());
    if let Some(id) = index(name) {
        pending.insert((id, name.to_owned()));
    }
    while let Some((id, key)) = pending.pop_last() {
        if plain.contains(&key) {
            continue;
        }
        let formula = b.shared.formula(&key).ok_or("missing surface choice")?;
        let Some(arms) = formula.strip_prefix("if(").and_then(|s| s.strip_suffix(')')) else { continue };
        let [test, yes, no] = arguments(arms)?[..] else { return Err("invalid surface choice".into()) };
        for arm in [yes, no] {
            if let Some(child) = index(arm) {
                if child >= id {
                    return Err("invalid surface dependency".into());
                }
                pending.insert((child, arm.to_owned()));
            }
        }
        choices.insert(id, (key, test.to_owned(), yes.to_owned(), no.to_owned()));
    }
    for (key, test, yes, no) in choices.into_values() {
        if [yes.as_str(), no.as_str()].iter().all(|s| !s.starts_with(INLINE) && !mixed.contains_key(*s)) {
            plain.insert(key);
        } else {
            let paint = coat(b, &yes, &mixed)?.join(b, &test, coat(b, &no, &mixed)?)?;
            mixed.insert(key, paint);
        }
    }
    coat(b, name, &mixed)
}

pub(in crate::convert) fn finish(b: &Builder, form: &mut Value) -> Result<()> {
    let Some(raw) = form["material"].as_str() else { return Ok(()) };
    if !raw.starts_with(INLINE) && (!raw.starts_with("Value_") || (b.colours.is_empty() && !b.vars.contains_key(PEN))) {
        return Ok(());
    }
    let paint = resolve(b, raw)?;
    if paint.enabled == "0" {
        return Ok(());
    }
    let source = (b.tiles.is_some() && paint.material.is_empty() && paint.rgb.is_some()).then(|| raw.to_owned());
    form["material"] = json!(paint.material);
    if let Some(source) = source {
        form[tiles::TRACE] = json!(source);
    }
    let value = |s: String| number(&s).map_or_else(|_| json!(s), |n| json!(n));
    let mut tint = json!({});
    if paint.enabled != "1" {
        tint["enabled"] = value(paint.enabled)
    }
    if let Some(pen) = paint.pen {
        tint["pen"] = value(pen)
    }
    if let Some([r, g, blue, clear]) = paint.rgb {
        tint["rgb"] = json!([value(r), value(g), value(blue)]);
        if clear != "0" {
            tint["transparency"] = value(clear)
        }
    }
    if !tint.as_object().is_some_and(|o| o.is_empty()) {
        form["tint"] = tint
    }
    Ok(())
}
