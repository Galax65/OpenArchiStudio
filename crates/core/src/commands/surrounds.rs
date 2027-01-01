//! Opening surrounds: which door and window types have which (`openarchistudio_core::surround`). One of its own is a door's or a
//! window's `surround`, and a surround itself a `type` of category `opening surround`.

use super::*;
use crate::surround::SurroundOf;

pub(super) fn opening_surround(s: &mut Session, p: &Value) -> R {
    let c = "opening_surround";
    only(c, p, &["category", "type", "object", "variant", "surround"])?;
    let m = &s.model;
    let surround = match p.get("surround") {
        Some(Value::Null) => None,
        Some(Value::String(n)) if m.types.opening_surround.contains_key(n) => Some(n.clone()),
        Some(Value::String(n)) => {
            return Err(bad(c, format!("there is no opening surround `{n}`{}", known_names(&m.type_names("openingsurround")))));
        }
        _ => return Err(bad(c, "`surround` is required: an opening surround's name, or null for none")),
    };
    let (category, object, variants) = match entry_of(c, m, p)? {
        (LibKind::Type(category), name) => (category, None, vec![name]),
        (kind, name) => {
            let (object, variant) = match (&kind, name.split_once(": ")) {
                (LibKind::ObjectVariant, Some((object, variant))) => (object.to_owned(), Some(variant.to_owned())),
                _ => (name, None),
            };
            let of = m.objects.get(&object).ok_or_else(|| bad(c, format!("there is no object `{object}`")))?;
            let category = match of.category {
                crate::object::Category::Door => "door",
                crate::object::Category::Window => "window",
                _ => "",
            };
            let variants = variant.map_or_else(|| of.types.keys().cloned().collect(), |v| vec![v]);
            (category.to_owned(), Some(object), variants)
        }
    };
    if !matches!(category.as_str(), "door" | "window") {
        return Err(bad(c, "only a door's or a window's type has an opening surround"));
    }
    let types = &mut s.model_mut().types;
    types.surround_of.retain(|of| !(of.category == category && of.object == object && variants.contains(&of.variant)));
    if let Some(surround) = &surround {
        types.surround_of.extend(variants.iter().map(|variant| SurroundOf {
            category: category.clone(),
            object: object.clone(),
            variant: variant.clone(),
            surround: surround.clone(),
        }));
    }
    Ok(json!({"category": category, "object": object, "types": variants, "surround": surround}))
}
