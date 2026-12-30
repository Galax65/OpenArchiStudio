//! Image references on local surfaces. Do not invent a projection or a
//! material of the project when only a colour could be transferred.
use super::*;

pub(super) const TRACE: &str = "_picture_source";
pub(super) const DISTANCES: &str = "_picture_coordinates";

/// PGON{2} wrapping mode 6. The four points are an origin and three
/// endpoints, all in the coordinates of the face. Distances are in mm.
pub(super) fn plane<'a>(axes: &[String], points: impl Iterator<Item = &'a [String; 3]>) -> Option<Vec<[String; 2]>> {
    let values = axes.iter().map(|s| number(s)).collect::<Result<Vec<_>>>().ok()?;
    let [origin, x, y, z] = values.as_chunks::<3>().0 else { return None };
    let direction = |p: &[f64; 3]| {
        let d = [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]];
        let len = d[0].hypot(d[1]).hypot(d[2]);
        (len > 1e-10).then(|| d.map(|c| c / len))
    };
    let (u, v, n) = (direction(x)?, direction(y)?, direction(z)?);
    let dot = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    if [dot(u, v), dot(u, n), dot(v, n)].iter().any(|d| d.abs() > 1e-9) {
        return None;
    }
    let coordinate = |p: &[String; 3], axis: [f64; 3]| {
        (0..3)
            .filter(|&i| axis[i] != 0.)
            .map(|i| format!("(({})-({}))*({})", p[i], origin[i] * 1000., axis[i]))
            .collect::<Vec<_>>()
            .join("+")
    };
    Some(points.map(|p| [coordinate(p, u), coordinate(p, v)]).collect())
}

#[derive(Default)]
pub(in crate::convert) struct Tiles {
    images: Vec<Value>,
    colours: BTreeMap<usize, Value>,
    pub(super) invalid: bool,
}

fn key(name: &str) -> String {
    format!("{}image{}", materials::PREFIX, materials::key(name))
}

/// A filename never denotes a numeric section ID, even if it is all digits.
fn image(source: &str) -> Option<Value> {
    let (_, declared) = surfaces::texture(source)?;
    let leaf = declared["picture"].as_str()?;
    if leaf.len() > 128
        || leaf != leaf.trim()
        || leaf.contains(['/', '\\', ':', '.'])
        || !matches!(declared["mask"].as_u64()?, 0 | 1)
        || declared["angle_degrees"].as_f64()? != 0.
        || declared["size_mm"].as_array()?.iter().any(|v| v.as_f64().is_none_or(|n| !(1.0..=1e6).contains(&n)))
    {
        return None;
    }
    let mut tile = json!({"file": leaf.to_lowercase(), "size": declared["size_mm"]});
    if declared["mask"] == 1 {
        tile["use_alpha"] = json!(true);
    }
    Some(tile)
}

pub(super) fn candidate(source: &str) -> bool {
    expr::quoted(source).is_some_and(|(_, tail)| expr::quoted(tail).is_none() || image(source).is_some())
}

fn indexed(b: &Builder, entry: &Entry, tail: &str) -> Option<Value> {
    let part = entry.part.as_ref().filter(|part| !part.pictures.is_empty())?;
    let fields = arguments(tail.trim_start().trim_start_matches(',')).ok()?;
    let [picture, x, y, mask, angle] = fields.as_slice() else { return None };
    let alpha = match mask.trim() {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    if number(angle.trim()).ok()? != 0. {
        return None;
    }
    let picture = expr::expr(b, picture).ok()?;
    let size = [mm(&expr::expr(b, x).ok()?), mm(&expr::expr(b, y).ok()?)];
    Some(json!({"part":source::picture_key(part,0),"picture":picture,"logical":size,"use_alpha":alpha}))
}

pub(super) fn define(b: &mut Builder, entry: &Entry, source: &str) {
    let tile = image(source).or_else(|| indexed(b, entry, expr::quoted(source)?.1));
    let Some(tiles) = &mut b.tiles else { return };
    // A computed name may shadow a different literal, so its prefix
    // alone is not sufficient evidence for keeping any old binding.
    let Some((name, _)) = expr::quoted(source).filter(|(s, _)| !s.is_empty() && s.len() <= 256) else {
        tiles.invalid = true;
        return;
    };
    if tiles.images.len() >= 128 {
        tiles.invalid = true;
        return;
    }
    // A non-transferable redefinition still hides the previous image.
    tiles.images.push(tile.unwrap_or_default());
    b.vars.insert(key(name), tiles.images.len().to_string());
}

pub(super) fn assign(b: &mut Builder, source: &str) {
    let Some(name) = surfaces::index(source.trim(), "texture") else { return };
    let Some(tiles) = &mut b.tiles else { return };
    let Some(index) = b.vars.get(&key(name)).and_then(|s| s.parse::<usize>().ok()).and_then(|n| n.checked_sub(1)) else { return };
    let Some(mut item) = tiles.images.get(index).filter(|v| v.is_object()).cloned() else { return };
    let Some([r, g, blue, a]) = b.colours.last() else { return };
    let component = |s: &str| number(s).ok().filter(|n| (0.0..=1.).contains(n)).map(|n| (255. * n).round() as u8);
    if (number(a) == Ok(0.) || item["use_alpha"] == true)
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

/// Retain only the scalar dependencies of a picture selection while the
/// rest of the conversion decides which inputs are editable.
struct Selection {
    index: String,
    defaults: BTreeMap<String, f64>,
    locals: Vec<(String, String)>,
    inputs: BTreeSet<String>,
}

impl Selection {
    fn new(b: &Builder, index: &str, size: &[String; 2]) -> Option<Self> {
        let inputs = b.shared.reads(vec![index]);
        let all = b.shared.reads(vec![index, &size[0], &size[1]]);
        if all.len() > 512 {
            return None;
        }
        let mut defaults = BTreeMap::new();
        for field in b.data["parameters"].as_array().into_iter().flatten() {
            let name = field["name"].as_str()?;
            if all.contains(name) {
                let v = &field["value"];
                defaults.insert(name.to_owned(), v.as_f64().or_else(|| v.as_bool().map(f64::from))?);
            }
        }
        let locals = b.shared.list.borrow().iter().filter(|(k, _)| all.contains(k)).cloned().collect();
        Some(Self { index: index.into(), defaults, locals, inputs })
    }

    fn evaluate(&self, expression: &str, input: Option<(&str, f64)>) -> Option<f64> {
        use openarchistudio_oas::formula::eval;
        let mut values = self.defaults.clone();
        if let Some((name, value)) = input {
            values.insert(name.into(), value);
        }
        for (name, formula) in &self.locals {
            if let Ok(value) = eval(formula, &mut |key| values.get(key).copied().ok_or_else(String::new)) {
                values.insert(name.clone(), value);
            }
        }
        eval(expression, &mut |key| values.get(key).copied().ok_or_else(String::new)).ok()
    }

    fn resolve(self, mut group: Value, def: &Value) -> Option<Value> {
        let mut tile = group["tiles"][0].take();
        let key = tile.as_object_mut()?.remove("part")?;
        let prefix = key.as_str()?.strip_suffix('0')?;
        let mut selectors =
            def["parameters"].as_array().into_iter().flatten().filter(|p| p["name"].as_str().is_some_and(|s| self.inputs.contains(s)));
        let resolve = |choice: Option<(&str, f64)>| {
            let n = self.evaluate(&self.index, choice)?;
            if n.fract() != 0. || !(0. ..=u32::MAX as f64).contains(&n) {
                return None;
            }
            let mut selected = tile.clone();
            selected["file"] = json!(format!("{prefix}{}", n as u32));
            if let Some((_, value)) = choice {
                selected["index"] = json!(value as i32);
            }
            Some(selected)
        };
        if let Some(field) = selectors.next() {
            let input = field["name"].as_str()?;
            let choices = field["input"]["choices"].as_array()?;
            if selectors.next().is_some() || field["kind"] != "integer" || !(1..=32).contains(&choices.len()) {
                return None;
            }
            let mut items = Vec::new();
            for value in choices {
                let n = value.as_f64()?;
                if f64::from(n as i32) != n {
                    return None;
                }
                items.push(resolve(Some((input, n)))?);
            }
            group["input"] = json!(input);
            group["tiles"] = Value::Array(items);
        } else {
            group["tiles"][0] = resolve(None)?;
        }
        Some(group)
    }
}

pub(in crate::convert) struct Plan(Vec<(Value, Option<Selection>)>);

impl Plan {
    pub(in crate::convert) fn resolve(self, def: &Value) -> Option<Value> {
        let groups: Vec<_> = self
            .0
            .into_iter()
            .filter_map(|(group, selection)| match selection {
                Some(selection) => selection.resolve(group, def),
                None => Some(group),
            })
            .collect();
        (!groups.is_empty()).then_some(Value::Array(groups))
    }
}

fn projected(b: &Builder, mut group: Value, maps: &BTreeMap<usize, Value>) -> Option<(Value, Option<Selection>)> {
    let rows = group["tiles"].as_array_mut()?;
    let (logical, selection) = if rows.iter().any(|tile| tile["part"].is_string()) {
        let [tile] = rows.as_mut_slice() else { return None };
        let logical: [String; 2] = serde_json::from_value(tile.as_object_mut()?.remove("logical")?).ok()?;
        let picture = tile.as_object_mut()?.remove("picture")?;
        let selection = Selection::new(b, picture.as_str()?, &logical)?;
        let size = [selection.evaluate(&logical[0], None)?, selection.evaluate(&logical[1], None)?];
        if size.iter().any(|n| !(1. ..=1e6).contains(n)) {
            return None;
        }
        tile["size"] = json!(size);
        (logical, Some(selection))
    } else {
        if maps.is_empty() || !rows.iter().all(|t| t["size"] == rows[0]["size"]) {
            return Some((group, None));
        }
        let size: [f64; 2] = serde_json::from_value(rows.first()?["size"].clone()).ok()?;
        (size.map(|n| n.to_string()), None)
    };
    let locals = b.shared.list.borrow();
    let mut expanded = [String::new(), String::new()];
    for (out, length) in expanded.iter_mut().zip(&logical) {
        access::expand(&locals, length, locals.len(), 0, out).ok()?;
    }
    let mut coordinates = Vec::new();
    for form in group["forms"].as_array()? {
        let Some(mut map) = maps.get(&(form.as_u64()? as usize)).cloned() else {
            if logical.iter().all(|length| number(length).is_ok()) {
                coordinates.push(Value::Null);
                continue;
            }
            return None;
        };
        for pair in map["uv"].as_array_mut()? {
            for (i, length) in expanded.iter().enumerate() {
                let mut value = String::new();
                access::expand(&locals, pair[i].as_str()?, locals.len(), 0, &mut value).ok()?;
                pair[i] = json!(format!("({value})/({length})"));
            }
        }
        coordinates.push(map);
    }
    group["coordinates"] = Value::Array(coordinates);
    Some((group, selection))
}

/// Throw the trace away unless *all* geometry, its order and its formulas
/// are the same as in the selected conversion. Never emit a traced form.
pub(in crate::convert) fn plan(selected: &Builder, mut traced: Builder) -> Option<Plan> {
    if traced.tiles.as_ref()?.invalid || *selected.shared.list.borrow() != *traced.shared.list.borrow() {
        return None;
    }
    let mut groups = BTreeMap::<String, Vec<usize>>::new();
    let mut maps = BTreeMap::new();
    for (i, form) in traced.data["forms"].as_array_mut()?.iter_mut().enumerate() {
        if let Some(map) = form.as_object_mut()?.remove(DISTANCES) {
            maps.insert(i, map);
        }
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
    let groups: Vec<_> = groups.into_iter().filter_map(|(key, forms)| projected(&traced, palette(&traced, key, forms)?, &maps)).collect();
    (!groups.is_empty()).then_some(Plan(groups))
}

#[cfg(test)]
fn notice(turn: &str, shift: &str, origin: &str) -> (Entry<'static>, crate::Conversion) {
    let entry = Entry {
        path: "Notice.gsm".into(),
        part: Some(Part {
            signature: "GSYM".into(),
            placeable: true,
            guid: "panel".into(),
            revision: "blue".into(),
            pictures: BTreeMap::from([(8, Some((100, 50))), (12, Some((200, 50)))]),
            ..Part::default()
        }),
        ..Entry::default()
    };
    let mut scripts = source::Scripts::default();
    scripts.scalar("panel_code", "integer", 3.).unwrap();
    scripts.scalar("panel_width", "length", 1300.).unwrap();
    scripts.scalar("clearance", "number", 0.15).unwrap();
    scripts.by_role.insert("VLSC".into(), "values 'panel_code' 3, 5".into());
    scripts.by_role.insert(
        "3DSC".into(),
        r#"
        image_id = 8
        if panel_code = 5 then image_id = 12
        h = 2
        if panel_code = 5 then h = 1
        define texture "Graphic" image_id, panel_width, h, 1, 0
        define material "Paint" 20, 0,0,0, 0.6,0.2,0,clearance, 0,0,1,1,1,0,0,0,0,-1,-1,ind(texture,"Graphic")
        material "Paint"
        @turn
        vert 0,0,0
        vert panel_width,0,0
        vert panel_width,0,h
        vert 0,0,h
        edge 1,2,0,0,0
        edge 2,3,0,0,0
        edge 3,4,0,0,0
        edge 4,1,0,0,0
        @shift
        pgon{2} 4,0,0,6,@x,0,0,1,0,0,@x,0,1,@x,1,0,1,2,3,4
        body 1
    "#
        .replace("@turn", turn)
        .replace("@shift", shift)
        .replace("@x", origin),
    );
    let made = crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None))).0;
    (entry, made)
}

#[test]
fn part_picture_keeps_numeric_sections_and_logical_plane_dimensions() {
    let (entry, made) = notice("", "", "0");
    let group = &made.features["surface_tiles"][0];
    assert_eq!(group["input"], "Input_panel_code", "{:?}", made.issues);
    for (i, code, id) in [(0, 3, 8), (1, 5, 12)] {
        let tile = &group["tiles"][i];
        assert_eq!(tile["index"], code);
        assert_eq!(tile["file"], source::picture_key(entry.part.as_ref().unwrap(), id));
        assert_eq!(tile["use_alpha"], true);
    }
    let uv = group["coordinates"][0]["uv"].as_array().unwrap();
    assert_eq!(uv.len(), 4);
    let corner = |width: f64| {
        openarchistudio_oas::formula::eval(uv[1][0].as_str().unwrap(), &mut |name| {
            if name == "Input_panel_width" { Ok(width) } else { Err(name.into()) }
        })
        .unwrap()
    };
    assert_eq!((corner(1300.), corner(2400.)), (1., 1.));
    assert!(made.definition.unwrap()["forms"][0][DISTANCES].is_null());
}

#[test]
fn part_picture_keeps_local_coordinates_only_when_projection_paths_match_the_vertices() {
    let turn = "if panel_code = 5 then\nrotx 90\nelse\nrotx 180\nendif\nstart_x = 0";
    for origin in ["0", "start_x"] {
        let (_, rotated) = notice(turn, "", origin);
        let group = &rotated.features["surface_tiles"][0];
        assert_eq!(group["input"], "Input_panel_code", "{:?}", rotated.issues);
        assert_eq!(group["coordinates"][0]["uv"].as_array().unwrap().len(), 4);
        assert_eq!(group["tiles"][0]["use_alpha"], true);
        let (_, changed) = notice(turn, "if panel_code = 5 then addz 0.4", origin);
        assert!(changed.definition.is_some());
        assert!(changed.features["surface_tiles"].is_null());
    }
}
