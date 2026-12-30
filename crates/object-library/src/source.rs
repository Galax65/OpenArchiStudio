//! Text sources and lazy loading of script bodies for selected GSMs.
use super::*;

const LIMIT: usize = 16 << 20;

/// Named fields and the individual cells of their arrays have separate budgets.
#[cfg(feature = "archicad")]
pub(super) const MAX_SOURCE_FIELDS: usize = 8192;
/// One full index range, shared by binary defaults, placed values and PUT/GET.
/// This is a bound, not a reservation for each object.
#[cfg(feature = "archicad")]
pub(super) const MAX_ARRAY_CELLS: usize = 65_536;
#[cfg(feature = "archicad")]
const ROLES: [(&str, &str, &str); 9] = [
    ("1DSC", "Script_1D", "1d.gdl"),
    ("2DSC", "Script_2D", "2d.gdl"),
    ("3DSC", "Script_3D", "3d.gdl"),
    ("UISC", "Script_UI", "ui.gdl"),
    ("VLSC", "Script_VL", "vl.gdl"),
    ("PRSC", "Script_PR", "pr.gdl"),
    ("FMSC", "Script_FWM", "fwm.gdl"),
    ("BMSC", "Script_BWM", "bwm.gdl"),
    ("FMSC", "Script_FM", "fm.gdl"),
];

/// The kinds of the inputs that name a surface, a line type and a fill.
#[cfg(feature = "archicad")]
pub(super) const MATERIAL: &str = "material";
#[cfg(feature = "archicad")]
pub(super) const LINE_STYLE: &str = "linestyle";
#[cfg(feature = "archicad")]
pub(super) const FILL_PATTERN: &str = "fillpattern";

#[derive(Clone, Default)]
pub(super) struct Scripts {
    #[cfg(feature = "archicad")]
    pub(super) by_role: BTreeMap<String, String>,
    pub(super) native: Option<String>,
    #[cfg(feature = "archicad")]
    pub(super) fields: BTreeMap<String, (&'static str, f64)>,
    /// Literal defaults that cannot yet be exposed as editable scalar controls.
    #[cfg(feature = "archicad")]
    pub(super) constants: BTreeMap<String, String>,
    /// Those of the constants that number a surface, a line type or a fill of the source project, each with the kind of the input
    /// that names one of the user's instead.
    #[cfg(feature = "archicad")]
    pub(super) named: BTreeMap<String, &'static str>,
    /// Those of them that number a pen.
    #[cfg(feature = "archicad")]
    pub(super) pens: std::collections::BTreeSet<String>,
    /// Every parameter the source lists, whether or not its value was read.
    #[cfg(feature = "archicad")]
    pub(super) names: std::collections::BTreeSet<String>,
    /// What the source calls its parameters, in the language of the library.
    #[cfg(feature = "archicad")]
    pub(super) titles: BTreeMap<String, Title>,
}

/// A parameter's title and the heading it is listed under, either of them maybe empty. A hidden one is the scripts' own.
#[cfg(feature = "archicad")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Title {
    pub(super) text: String,
    pub(super) heading: String,
    pub(super) hidden: bool,
}

/// A title or a word on one line, as an object may have it.
#[cfg(feature = "archicad")]
pub(super) fn line(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    words.join(" ").chars().filter(|c| !c.is_control()).take(200).collect()
}

#[cfg(feature = "archicad")]
impl Scripts {
    pub(super) fn constant(&mut self, name: String, value: String) -> Result<()> {
        if self.constants.len() >= MAX_SOURCE_FIELDS + MAX_ARRAY_CELLS || value.len() > 4096 || self.constants.insert(name, value).is_some()
        {
            return Err("duplicate or oversized constant".into());
        }
        Ok(())
    }

    pub(super) fn scalar(&mut self, name: &str, kind: &'static str, value: f64) -> Result<()> {
        if !value.is_finite() {
            return Err("non-finite parameter".into());
        }
        let name = name.to_lowercase();
        if name.is_empty() || name.len() > 96 || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return Ok(());
        }
        if self.fields.len() >= MAX_SOURCE_FIELDS {
            return Err("parameter limit".into());
        }
        if self.fields.insert(name, (kind, value)).is_some() {
            return Err("duplicate input parameter".into());
        }
        Ok(())
    }
}

fn text(path: &Path, remaining: &mut usize) -> Result<String> {
    let meta = path.symlink_metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > (*remaining as u64) {
        return Err("not a regular file or over size limit".into());
    }
    let mut buffer = String::new();
    File::open(path).and_then(|f| f.take(*remaining as u64 + 1).read_to_string(&mut buffer)).map_err(|e| e.to_string())?;
    *remaining = remaining.checked_sub(buffer.len()).ok_or("source size limit")?;
    if buffer.starts_with('\u{feff}') {
        buffer.remove(0);
    }
    Ok(buffer)
}

pub(super) fn is_hsf(path: &Path) -> bool {
    cfg!(feature = "archicad") && path.join("libpartdata.xml").is_file() && path.join("paramlist.xml").is_file()
}

#[cfg(feature = "archicad")]
fn parse_xml(data: &str, part: &mut Part, scripts: &mut Scripts, hsf: bool) -> Result<()> {
    let options = roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: 250_000, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(data, options).map_err(|e| format!("XML {}: invalid source", e.pos()))?;
    let root = doc.root_element();
    if !hsf && !root.has_tag_name("Symbol") {
        return Err("not a library part XML".into());
    }
    if root.has_tag_name("LibpartData")
        || root.has_tag_name("Symbol")
        || root.attribute("MainGUID").is_some()
        || root.attribute("UNID").is_some()
    {
        part.version = root.attribute("Version").and_then(|v| v.parse().ok()).unwrap_or_default();
        part.placeable = root.attribute("IsPlaceable").is_none_or(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let id = root.attribute("UNID").or_else(|| root.attribute("MainGUID")).unwrap_or_default().trim_matches(['{', '}']);
        let (main, revision) = id.split_once("}-{").unwrap_or((id, ""));
        part.guid = main.to_lowercase();
        part.revision = revision.to_lowercase();
        if let Some(id) = root.children().find(|n| n.has_tag_name("Identification")) {
            let field = |key: &str| id.children().find(|n| n.has_tag_name(key)).and_then(|v| v.text()).map(str::trim);
            if let Some(guid) = field("MainGUID") {
                part.guid = guid.trim_matches(['{', '}']).to_lowercase();
            }
            if let Some(rev) = field("RevGUID") {
                part.revision = rev.trim_matches(['{', '}']).to_lowercase();
            }
            if let Some(enabled) = field("IsPlaceable") {
                part.placeable = enabled == "1" || enabled.eq_ignore_ascii_case("true");
            }
        }
        if let Some(sig) = root.attribute("Signature").and_then(|v| v.parse::<u32>().ok()) {
            part.signature = String::from_utf8_lossy(&sig.to_be_bytes()).into_owned();
        }
    }
    for node in root.descendants().filter(|n| n.is_element()) {
        let field = |tag: &str| node.children().find(|n| n.has_tag_name(tag)).and_then(|n| n.text()).unwrap_or_default().trim();
        if node.has_tag_name("Parameters") {
            part.parameters = Some(node.children().filter(|n| n.is_element()).count() as u32);
            for input in node.children().filter(|n| n.is_element()) {
                let key = input.attribute("Name").unwrap_or_default().to_ascii_uppercase();
                scripts.names.insert(key.to_lowercase());
                if matches!(input.tag_name().name(), "String" | "Text") && !key.is_empty() {
                    if let Some(value) = input.children().find(|n| n.has_tag_name("Value")) {
                        scripts.constant(format!("string:{}", key.to_lowercase()), value.text().unwrap_or("").into())?;
                    }
                    continue;
                }
                let kind = match input.tag_name().name() {
                    "Length" => "length",
                    "Angle" => "angle",
                    "Integer" => "integer",
                    "RealNum" | "Real" => "number",
                    "Boolean" => "yesno",
                    "Material" | "LineType" | "FillPattern" | "PenColor" | "BuildingMaterial" | "Profile" => "",
                    _ => continue,
                };
                let Some(raw) = input.children().find(|n| n.has_tag_name("Value")).and_then(|n| n.text()) else { continue };
                if kind.is_empty() {
                    // The number of an attribute of the source project.
                    let index = raw.trim().parse::<i32>().map_err(|_| "invalid attribute input")?;
                    scripts.constant(key.to_lowercase(), index.to_string())?;
                    match input.tag_name().name() {
                        "Material" => drop(scripts.named.insert(key.to_lowercase(), MATERIAL)),
                        "LineType" => drop(scripts.named.insert(key.to_lowercase(), LINE_STYLE)),
                        "FillPattern" => drop(scripts.named.insert(key.to_lowercase(), FILL_PATTERN)),
                        "PenColor" => drop(scripts.pens.insert(key.to_lowercase())),
                        _ => {}
                    }
                    continue;
                }
                let value = match raw.trim() {
                    "true" if kind == "yesno" => 1.,
                    "false" if kind == "yesno" => 0.,
                    v => v.parse::<f64>().map_err(|_| "invalid numeric input")?,
                } * if kind == "length" { 1000. } else { 1. };
                scripts.scalar(&key, kind, value)?;
                if kind == "length" && matches!(key.as_str(), "A" | "B" | "ZZYZX") {
                    part.sizes_mm.insert(key, value);
                }
            }
        }
        if node.has_tag_name("Macro") {
            if part.dependencies.len() >= 16384 {
                return Err("macro limit".into());
            }
            part.dependencies.push(Dependency {
                name: field("MName").trim_matches('"').to_owned(),
                guid: field("MainGUID").trim_matches(['{', '}']).to_lowercase(),
                revision: field("RevGUID").trim_matches(['{', '}']).to_lowercase(),
            });
        }
        if !hsf && let Some((role, _, _)) = ROLES.iter().find(|(_, xml, _)| node.has_tag_name(*xml)) {
            if scripts.by_role.contains_key(*role) {
                return Err("duplicate script section".into());
            }
            part.sections.push(role.to_string());
            scripts.by_role.insert(role.to_string(), node.children().filter(|x| x.is_text()).filter_map(|x| x.text()).collect());
        }
    }
    Ok(())
}

fn read(path: &Path, extension: &str) -> Result<(Part, Scripts, usize)> {
    let part = Part { signature: extension.to_ascii_uppercase(), placeable: true, ..Default::default() };
    #[cfg(feature = "archicad")]
    let mut part = part;
    let mut scripts = Scripts::default();
    // Standalone native objects share the byte budget of their exporter.
    // Script sources keep their own, smaller aggregate limit.
    let capacity = if extension == "oas" { openarchistudio_oas::MAX_PACKAGE } else { LIMIT };
    let mut remaining = capacity;
    match extension {
        #[cfg(feature = "archicad")]
        "xml" => parse_xml(&text(path, &mut remaining)?, &mut part, &mut scripts, false)?,
        #[cfg(feature = "archicad")]
        "hsf" => {
            for file in ["libpartdata.xml", "paramlist.xml", "calledmacros.xml"] {
                let p = path.join(file);
                if file == "calledmacros.xml" && !p.exists() {
                    continue;
                }
                parse_xml(&text(&p, &mut remaining)?, &mut part, &mut scripts, true)?;
            }
            if path.join("parammapping.xml").exists() {
                part.warnings.push("localization parameter mappings require review".into())
            }
            let nested = path.join("scripts");
            let root = if nested.exists() {
                if !nested.symlink_metadata().map_err(|e| e.to_string())?.is_dir() {
                    return Err("invalid HSF scripts directory".into());
                }
                nested.as_path()
            } else {
                path
            };
            for (role, _, file) in ROLES {
                let p = root.join(file);
                if p.exists() {
                    if scripts.by_role.contains_key(role) {
                        return Err("duplicate HSF role".into());
                    }
                    scripts.by_role.insert(role.into(), text(&p, &mut remaining)?);
                    part.sections.push(role.into());
                }
            }
        }
        #[cfg(feature = "archicad")]
        "gdl" => {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            let role = ROLES.iter().find(|(_, _, name)| file.eq_ignore_ascii_case(name)).map_or("3DSC", |r| r.0);
            scripts.by_role.insert(role.to_owned(), text(path, &mut remaining)?);
            part.sections.push(role.to_owned());
        }
        "oas" => scripts.native = Some(text(path, &mut remaining)?),
        _ => return Err("unsupported source".into()),
    }
    Ok((part, scripts, capacity - remaining))
}

pub(super) fn index(path: &Path, relative: &Path, ext: &str, catalog: &mut Catalog, budget: &mut Budget) -> Result<()> {
    let label = relative.to_string_lossy().replace('\\', "/");
    let (part, length, error) = match read(path, ext) {
        Ok((part, _, bytes)) => {
            budget.refs += part.dependencies.len();
            budget
                .take(bytes.min(1024) + part.dependencies.iter().map(|d| d.name.len() + d.guid.len() + d.revision.len()).sum::<usize>())?;
            (Some(part), bytes as u64, None)
        }
        Err(e) => (None, 0, Some(e)),
    };
    budget.take(label.len() + path.as_os_str().len())?;
    catalog.entries.push(Entry { source: path.to_owned(), path: label, length, part, error, ..Default::default() });
    Ok(())
}

pub(super) fn load(entry: &Entry) -> Result<Scripts> {
    #[cfg(feature = "archicad")]
    let part = entry.part.as_ref().ok_or("object unavailable")?;
    #[cfg(feature = "archicad")]
    if let Some(data) = &entry.embedded {
        return binary_scripts(std::io::Cursor::new(data.as_ref()), part);
    }
    let ext = entry.source.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    if entry.source.is_dir() {
        return Ok(read(&entry.source, "hsf")?.1);
    }
    #[cfg(feature = "archicad")]
    if ext == "gdl"
        && let [role] = part.sections.as_slice()
    {
        let mut scripts = Scripts::default();
        let mut remaining = LIMIT;
        scripts.by_role.insert(role.clone(), text(&entry.source, &mut remaining)?);
        return Ok(scripts);
    }
    if !matches!(ext.as_str(), "gsm" | "lcf" | "libpack") {
        return Ok(read(&entry.source, &ext)?.1);
    }
    #[cfg(feature = "archicad")]
    {
        binary_scripts(BufReader::new(File::open(&entry.source).map_err(|e| e.to_string())?), part)
    }
    #[cfg(not(feature = "archicad"))]
    {
        Err("Archicad sources are disabled in this build".into())
    }
}
#[cfg(feature = "archicad")]
pub(super) fn placed_forms(entry: &Entry, part: &Part, scripts: &Scripts) -> Result<Vec<serde_json::Value>> {
    let mut budget = Budget { bytes: MAX_INPUT, refs: 0, items: 0, exhausted: false };
    if let Some(data) = &entry.embedded {
        read_forms(&mut std::io::Cursor::new(data.as_ref()), part, scripts, &mut budget)
    } else {
        read_forms(&mut File::open(&entry.source).map_err(|e| e.to_string())?, part, scripts, &mut budget)
    }
}

/// A control character cannot occur in a library file name. Keep a script's
/// private picture index separate from similarly named images in the project.
#[cfg(feature = "archicad")]
pub(super) fn picture_key(part: &Part, id: u32) -> String {
    format!("\0gsm:{}:{}:{id}", part.guid, part.revision)
}

#[cfg(feature = "archicad")]
pub(super) fn picture(entry: &Entry, id: u32, left: usize) -> Option<Vec<u8>> {
    let (at, len) = (*entry.part.as_ref()?.pictures.get(&id)?)?;
    if len < 26 || len - 26 > left {
        return None;
    }
    let mut bytes = match &entry.embedded {
        Some(data) => read_at(&mut std::io::Cursor::new(data.as_ref()), at, len),
        None => read_at(&mut File::open(&entry.source).ok()?, at, len),
    }
    .ok()?;
    let tag = if id == 0 { b"FFIG" } else { b"PLDG" };
    if &bytes[..4] != tag || u32::from_le_bytes(array(&bytes, 8).ok()?) as usize != len || u32::from_le_bytes(array(&bytes, 12).ok()?) != id
    {
        return None;
    }
    let skip = if bytes[16..].starts_with(b"image/png\0\x89PNG\r\n\x1a\n") {
        26
    } else if bytes[16..].starts_with(b"image/jpeg\0\xff\xd8\xff") {
        27
    } else {
        return None;
    };
    bytes.drain(..skip);
    Some(bytes)
}

/// The part's stored plan drawing.
#[cfg(feature = "archicad")]
pub(super) fn drawing(entry: &Entry) -> Result<drawing::Drawing> {
    let (at, len) = entry.part.as_ref().and_then(|part| part.drawing_section).ok_or("no stored drawing")?;
    if len > 16 << 20 {
        return Err("stored drawing size limit".into());
    }
    let data = match &entry.embedded {
        Some(data) => read_at(&mut std::io::Cursor::new(data.as_ref()), at, len)?,
        None => read_at(&mut File::open(&entry.source).map_err(|e| e.to_string())?, at, len)?,
    };
    drawing::read(&data)
}

/// The part's stored solids, in their own millimetres.
#[cfg(feature = "archicad")]
pub(super) fn stored_bodies(entry: &Entry) -> Result<Vec<solid::Body>> {
    let part = entry.part.as_ref().ok_or("missing part")?;
    if let Some(data) = &entry.embedded {
        read_bodies(&mut std::io::Cursor::new(data.as_ref()), part)
    } else {
        read_bodies(&mut File::open(&entry.source).map_err(|e| e.to_string())?, part)
    }
}

#[cfg(feature = "archicad")]
fn read_bodies(reader: &mut (impl Read + Seek), part: &Part) -> Result<Vec<solid::Body>> {
    let (at, len) = part.body_section.ok_or("no binary geometry")?;
    if len > 16 << 20 {
        return Err("binary geometry size limit".into());
    }
    solid::bodies(&read_at(reader, at, len)?)
}

#[cfg(feature = "archicad")]
pub(super) fn read_forms(
    reader: &mut (impl Read + Seek),
    part: &Part,
    scripts: &Scripts,
    budget: &mut Budget,
) -> Result<Vec<serde_json::Value>> {
    budget.take(part.body_section.map_or(0, |(_, len)| len))?;
    let script = scripts.by_role.get("3DSC").ok_or("no placement information")?;
    let bodies = read_bodies(reader, part)?;
    convert::placements(script, &bodies, budget)
}

#[cfg(feature = "archicad")]
pub(super) fn binary_scripts(mut reader: impl Read + Seek, part: &Part) -> Result<Scripts> {
    let mut remaining = LIMIT;
    let mut scripts = Scripts::default();
    if let Some((at, len)) = part.params {
        remaining = remaining.checked_sub(len).ok_or("parameter size limit")?;
        binary::inputs(&read_at(&mut reader, at, len)?, &mut scripts)?;
    }
    for (role, &(offset, len)) in &part.scripts {
        remaining = remaining.checked_sub(len).ok_or("script size limit")?;
        let bytes = read_at(&mut reader, offset, len)?;
        if len < 16 || !bytes[..4].iter().copied().rev().eq(role.bytes()) || u32::from_le_bytes(array(&bytes, 8)?) as usize != len {
            return Err("invalid or modified script section".into());
        }
        let source = std::str::from_utf8(&bytes[16..])
            .map_err(|_| "unreadable script encoding")?
            .trim_start_matches('\u{feff}')
            .trim_end_matches('\0');
        scripts.by_role.insert(role.clone(), source.to_string());
    }
    Ok(scripts)
}
