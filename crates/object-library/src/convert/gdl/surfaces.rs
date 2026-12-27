//! Literal catalog declarations. A .GPS can also be a property program.
//! Keep the references and unrounded source values separate from any
//! decision to install a material, choose a file or render extra channels.
use super::*;

fn field<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    let (word, rest) = s.split_once(char::is_whitespace)?;
    word.eq_ignore_ascii_case(key).then(|| rest.trim_start())
}

fn literal(s: &str) -> Option<(&str, &str)> {
    let (name, rest) = expr::quoted(s)?;
    (!name.trim().is_empty() && name.len() <= 1024 && !name.chars().any(char::is_control)).then(|| (name, rest.trim_start()))
}

fn name(s: &str) -> Option<&str> {
    let (value, rest) = literal(s)?;
    rest.is_empty().then_some(value)
}

pub(super) fn index<'a>(s: &'a str, kind: &str) -> Option<&'a str> {
    let (op, rest) = s.strip_suffix(')')?.split_once('(')?;
    let (what, key) = rest.split_once(',')?;
    if !op.trim_end().eq_ignore_ascii_case("ind") || !what.trim().eq_ignore_ascii_case(kind) {
        return None;
    }
    name(key)
}

fn finite(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|x| x.is_finite())
}

pub(super) fn texture(s: &str) -> Option<(&str, Value)> {
    let (key, values) = literal(s)?;
    let fields = arguments(values).ok()?;
    let [picture, x, y, mask, angle] = fields.as_slice() else { return None };
    let size = [finite(x)? * 1000., finite(y)? * 1000.];
    if size.iter().any(|v| !v.is_finite() || *v <= 0.) {
        return None;
    }
    let mask = mask.parse::<u32>().ok()?;
    Some((key, json!({"name":key,"picture":name(picture)?,"size_mm":size,"mask":mask,"angle_degrees":finite(angle)?})))
}

/// Skip only explicit triples of constants in the render channel preamble.
/// No branching, calculated dimensions or assignments to other variables.
fn triple<'a>(s: &str, lines: &mut impl Iterator<Item = &'a str>) -> Option<()> {
    let var = s.strip_suffix("[3]")?;
    if !expr::identifier(var) {
        return None;
    }
    for i in 1..=3 {
        let (target, value) = lines.next()?.split_once('=')?;
        if target.trim() != format!("{var}[{i}]") {
            return None;
        }
        finite(value.trim())?;
    }
    Some(())
}

pub(in crate::convert) fn declared(part: &Part, scripts: &source::Scripts) -> Option<Value> {
    if part.signature != ".GPS"
        || !part.placeable
        || !part.warnings.is_empty()
        || part.body_section.is_some()
        || part.drawing_section.is_some()
        || scripts.by_role.len() != 1
    {
        return None;
    }
    let [dependency] = part.dependencies.as_slice() else { return None };
    let script = scripts.by_role.get("1DSC")?;
    if script.len() > 1 << 18 {
        return None;
    }
    let rows = flow::lines(script).ok()?;
    let mut lines = rows.iter().map(|(_, line)| line.as_str());
    if name(field(lines.next()?, "call")?)? != dependency.name {
        return None;
    }
    let mut current = lines.next()?;
    while let Some(array) = field(current, "dim") {
        triple(array, &mut lines)?;
        current = lines.next()?;
    }
    let mut define = field(current, "define")?;
    let picture = if let Some(values) = field(define, "texture") {
        define = field(lines.next()?, "define")?;
        Some(texture(values)?)
    } else {
        None
    };
    let (title, declaration) = literal(field(define, "material")?)?;
    let (base, additional) = flow::attribute_fields(declaration);
    let args = arguments(base).ok()?;
    if args.len() != 20 || args[0] != "20" {
        return None;
    }
    let mut p = [0.; 16];
    for (i, v) in p.iter_mut().enumerate() {
        *v = finite(args[i + 1])?;
        let limit = match i {
            7 => 100.,
            8 => 4.,
            // Some catalog files exceed the published emission range.
            // Report the literal value, never clamp it to a render default.
            15 => f64::MAX,
            _ => 1.,
        };
        if !(0.0..=limit).contains(v) {
            return None;
        }
    }
    let fill = index(args[17], "fill")?;
    let pen = args[18].parse::<i32>().ok()?;
    let tile = match picture {
        Some((key, tile)) if index(args[19], "texture")? == key => tile,
        None if args[19] == "0" => Value::Null,
        _ => return None,
    };
    let mut files = Vec::new();
    for row in lines {
        if files.len() == 64 {
            return None;
        }
        files.push(name(field(row, "file_dependence")?)?);
    }
    Some(json!({
        "name":title,"type":20,"rgb":p[..3],"ambient":p[3],"diffuse":p[4],"specular":p[5],
        "transparency_coefficient":p[6],"shining":p[7],"transparency_attenuation":p[8],
        "specular_rgb":p[9..12],"emission_rgb":p[12..15],"emission_attenuation":p[15],
        "fill":{"name":fill,"pen":pen},"macro":dependency,"texture":tile,
        "additional_data":additional,"file_dependencies":files
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "call 'Stone lines.gsm'\ndim tone[3]\ntone[1]=0\ntone[2]=0.5\ntone[3]=1\n";
    const MATERIAL: &str = "define material 'Stone, smooth' 20,\n\
        0.125, 0.25, 1, 0.4, 0.6, 0.3, 0.75, 12, 4, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 78,\n\
        ind(fill, 'Grid, small'), -2, ";
    const TEXTURE: &str = "define texture 'Map' 'Stone tile', 1.25, 0.5, 562, 90\n";

    fn inputs(source: &str, role: &str, signature: &str) -> (Part, source::Scripts) {
        let part = Part {
            placeable: true,
            signature: signature.into(),
            dependencies: vec![Dependency { name: "Stone lines.gsm".into(), guid: "one".into(), revision: "two".into() }],
            ..Part::default()
        };
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert(role.into(), source.into());
        (part, scripts)
    }

    fn read(source: &str, role: &str, signature: &str) -> Option<Value> {
        let (part, scripts) = inputs(source, role, signature);
        declared(&part, &scripts)
    }

    #[test]
    fn catalog_surface_inventory_keeps_a_resource_out_of_object_definitions() {
        let (mut part, mut scripts) = inputs(&format!("{START}{MATERIAL}0"), "1DSC", ".GPS");
        scripts.by_role.insert("PRSC".into(), String::new());
        assert!(declared(&part, &scripts).is_none());
        scripts.by_role.remove("PRSC");
        part.drawing_section = Some((0, 64));
        assert!(declared(&part, &scripts).is_none());
        part.drawing_section = None;
        let entry = Entry { path: "Swatch.gsm".into(), part: Some(part), ..Entry::default() };
        let row = crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None))).0;
        assert_eq!(row.features["surface"]["name"], "Stone, smooth");
        assert_eq!(row.features["model"]["forms"], 0);
        assert!(row.definition.is_none());
        assert_eq!(row.status, "unsupported");
    }

    #[test]
    fn catalog_surface_keeps_fill_texture_channels_and_dependencies() {
        let source = format!("{START}{TEXTURE}{MATERIAL}ind(texture, 'Map') ADDITIONAL_DATA Channel=tone\nfile_dependence 'Stone bump'");
        let surface = read(&source, "1DSC", ".GPS").unwrap_or_default();
        assert_eq!(surface["name"], "Stone, smooth");
        assert_eq!(surface["rgb"], json!([0.125, 0.25, 1.0]));
        assert_eq!(surface["transparency_coefficient"], 0.75);
        assert_eq!(surface["emission_attenuation"], 78.0);
        assert_eq!(surface["fill"], json!({"name":"Grid, small","pen":-2}));
        assert_eq!(surface["macro"]["revision"], "two");
        assert_eq!(
            surface["texture"],
            json!({"name":"Map","picture":"Stone tile","size_mm":[1250.0,500.0],"mask":562,"angle_degrees":90.0})
        );
        assert_eq!(surface["file_dependencies"], json!(["Stone bump"]));
        assert_eq!(surface["additional_data"], true);
        let plain = read(&format!("{START}{MATERIAL}0"), "1DSC", ".GPS").unwrap_or_default();
        assert_eq!(plain["name"], "Stone, smooth");
        assert!(plain["texture"].is_null());
        assert_eq!(plain["additional_data"], false);
    }

    #[test]
    fn catalog_surface_rejects_programs_conflicts_unknown_indices_and_nonfinite_data() {
        let source = format!("{START}{TEXTURE}{MATERIAL}ind(texture, 'Map')");
        assert!(read(&source, "PRSC", ".GPS").is_none());
        assert!(read(&source, "1DSC", "GSYM").is_none());
        for bad in [
            format!("if enabled then\n{source}\nendif"),
            format!("{source}\n{MATERIAL}0"),
            format!("{source}\nfile_dependence path"),
            source.replace("tone[2]", "tone[3]"),
            source.replace("Stone lines.gsm", "Elsewhere.gsm"),
            source.replace("texture, 'Map'", "texture, 'Other'"),
            source.replace("0.125", "NaN"),
            source.replace("0.125", "width"),
            source.replace("1.25", "1e308"),
            source.replace("ind(fill, 'Grid, small')", "17"),
            source.replace("562", "-1"),
        ] {
            assert!(read(&bad, "1DSC", ".GPS").is_none(), "{bad}");
        }
    }
}
