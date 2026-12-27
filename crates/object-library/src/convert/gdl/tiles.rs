//! Image references on local surfaces. Do not invent a projection or a
//! material of the project when only a colour could be transferred.
use super::*;

pub(super) const TRACE: &str = "_picture_source";

#[derive(Default)]
pub(in crate::convert) struct Tiles {
    images: Vec<Value>,
    colours: BTreeMap<usize, Value>,
    pub(super) invalid: bool,
}

fn key(name: &str) -> String {
    format!("{}image{}", materials::PREFIX, materials::key(name))
}

/// Only plain repeat with no rotation. A number can denote an embedded
/// image and a path can denote another library. Neither is a file name.
fn image(source: &str) -> Option<Value> {
    let (_, declared) = surfaces::texture(source)?;
    let leaf = declared["picture"].as_str()?;
    if leaf.len() > 128
        || leaf != leaf.trim()
        || leaf.contains(['/', '\\', ':', '.'])
        || declared["mask"] != 0
        || declared["angle_degrees"].as_f64()? != 0.
        || declared["size_mm"].as_array()?.iter().any(|v| v.as_f64().is_none_or(|n| !(1.0..=1e6).contains(&n)))
    {
        return None;
    }
    Some(json!({"file": leaf.to_lowercase(), "size": declared["size_mm"]}))
}

pub(super) fn candidate(source: &str) -> bool {
    expr::quoted(source).and_then(|(_, tail)| expr::quoted(tail)).is_some() && image(source).is_some()
}

pub(super) fn define(b: &mut Builder, source: &str) {
    let Some(tiles) = &mut b.tiles else { return };
    // A computed name may shadow a different literal, so its prefix
    // alone is not sufficient evidence for keeping any old binding.
    let Some((name, _)) = expr::quoted(source).filter(|(s, tail)| !s.is_empty() && s.len() <= 256 && expr::quoted(tail).is_some()) else {
        tiles.invalid = true;
        return;
    };
    if tiles.images.len() >= 128 {
        tiles.invalid = true;
        return;
    }
    // A non-transferable redefinition still hides the previous image.
    tiles.images.push(image(source).unwrap_or_default());
    b.vars.insert(key(name), tiles.images.len().to_string());
}

pub(super) fn assign(b: &mut Builder, source: &str) {
    let Some(name) = surfaces::index(source.trim(), "texture") else { return };
    let Some(tiles) = &mut b.tiles else { return };
    let Some(index) = b.vars.get(&key(name)).and_then(|s| s.parse::<usize>().ok()).and_then(|n| n.checked_sub(1)) else { return };
    let Some(mut item) = tiles.images.get(index).filter(|v| v.is_object()).cloned() else { return };
    let Some([r, g, blue, a]) = b.colours.last() else { return };
    let component = |s: &str| number(s).ok().filter(|n| (0.0..=1.).contains(n)).map(|n| (255. * n).round() as u8);
    if number(a) == Ok(0.)
        && let (Some(r), Some(g), Some(blue)) = (component(r), component(g), component(blue))
    {
        item["color"] = json!([r, g, blue]);
        tiles.colours.insert(b.colours.len(), item);
    }
}

/// Preserve a single integer selector with a complete chain of direct
/// comparisons. Check its actual range after any placement relaxations.
fn palette(b: &Builder, mut key: String, forms: Vec<usize>) -> Option<Value> {
    let colours = &b.tiles.as_ref()?.colours;
    let tile = |s: &str| colours.get(&s.strip_prefix("inline:")?.parse::<usize>().ok()?).cloned();
    let mut input = String::new();
    let mut tiles = Vec::new();
    if let Some(item) = tile(&key) {
        tiles.push(item);
    } else {
        while key != "0" {
            if tiles.len() >= 32 {
                return None;
            }
            let formula = b.shared.formula(&key)?;
            let args = arguments(formula.strip_prefix("if(")?.strip_suffix(')')?).ok()?;
            let [test, yes, no] = args[..] else { return None };
            let (own, index) = test.strip_prefix('(')?.strip_suffix(')')?.split_once(")=(")?;
            if !own.starts_with("Input_") || !expr::identifier(own) || (!input.is_empty() && input != own) {
                return None;
            }
            input = own.to_owned();
            let mut item = tile(yes)?;
            item["index"] = json!(index.parse::<i32>().ok()?);
            tiles.push(item);
            key = no.to_owned();
        }
    }
    (!tiles.is_empty()).then(|| json!({"forms":forms,"input":input,"tiles":tiles}))
}

/// Throw the trace away unless *all* geometry, its order and its formulas
/// are the same as in the selected conversion. Never emit a traced form.
pub(in crate::convert) fn plan(selected: &Builder, mut traced: Builder) -> Option<Value> {
    if traced.tiles.as_ref()?.invalid || *selected.shared.list.borrow() != *traced.shared.list.borrow() {
        return None;
    }
    let mut groups = BTreeMap::<String, Vec<usize>>::new();
    for (i, form) in traced.data["forms"].as_array_mut()?.iter_mut().enumerate() {
        if let Some(Value::String(key)) = form.as_object_mut()?.remove(TRACE)
            && form["void"] != true
            && form["tint"]["rgb"].is_array()
        {
            groups.entry(key).or_default().push(i);
            if groups.len() > 32 {
                return None;
            }
        }
    }
    if traced.data != selected.data {
        return None;
    }
    let groups: Vec<_> = groups.into_iter().filter_map(|(key, forms)| palette(&traced, key, forms)).collect();
    (!groups.is_empty()).then_some(Value::Array(groups))
}
