//! Native, read-only library sources. No vendor application or interpreter is invoked.
//! Keep this crate independent of the model so that an archive can be inspected
//! and its dependency graph resolved without opening or changing a project.
#[cfg(feature = "archicad")]
mod binary;
#[cfg(feature = "archicad")]
mod container;
#[cfg(feature = "archicad")]
mod placed;
#[cfg(feature = "archicad")]
pub use binary::view_parameters;
#[cfg(feature = "archicad")]
pub use container::{library_assets, tile_names};
#[cfg(feature = "archicad")]
pub use openarchistudio_oas::LibraryWatch;
#[cfg(feature = "archicad")]
pub use placed::{join_reveals, placed_parts};
mod convert;
#[cfg(feature = "archicad")]
mod drawing;
#[cfg(feature = "archicad")]
mod libpack;
mod package;
mod preview;
pub use package::package_preview_bytes;
#[cfg(feature = "archicad")]
mod solid;
mod source;
mod visit;
#[cfg(feature = "archicad")]
pub use visit::visit_pictured_sources;
pub use visit::visit_sources;
#[cfg(feature = "archicad")]
mod sources;
pub use convert::{Conversion, convert};
#[cfg(feature = "archicad")]
pub use sources::discover;
#[cfg(not(feature = "archicad"))]
pub fn discover(_: Option<u16>) -> Result<serde_json::Value> {
    Err("Archicad sources are disabled in this build".into())
}

use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufReader, Read};
#[cfg(feature = "archicad")]
use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, String>;
const MAX_ITEMS: usize = 100_000;
const MAX_INPUT: usize = 128 << 20;
const MAX_REFS: usize = 500_000;
const MAX_PATH: usize = 4096;

#[derive(Debug, Clone, Serialize)]
pub struct Dependency {
    pub name: String,
    pub guid: String,
    pub revision: String,
}

/// Numeric context supplied by the PLN reader only for an exact library
/// revision. Optional values are deliberately absent for conflicting hosts.
#[cfg(feature = "archicad")]
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Opening {
    /// Every element represented by this placement has a non-null identifier.
    /// A preview has no such proof, even with a complete wall description.
    #[serde(skip)]
    assigned: bool,
    kind: Option<OpeningKind>,
    width_mm: Option<f64>,
    height_mm: Option<f64>,
    wall_thickness_mm: Option<f64>,
    wall_height_mm: Option<f64>,
    frame_depth_mm: Option<f64>,
    sill_mm: Option<f64>,
    /// How deep it sits, from the face it opens to or, with `reveal_side`, from the other.
    reveal_mm: Option<f64>,
    reveal_side: Option<bool>,
    built_in_reveal: Option<BuiltInReveal>,
    flip_hand: Option<bool>,
    building_material: Option<u32>,
    base_surface: Option<u32>,
}

#[cfg(feature = "archicad")]
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BuiltInReveal {
    enabled: bool,
    head_mm: f64,
    sill_mm: f64,
    left_mm: f64,
    right_mm: f64,
}

#[cfg(feature = "archicad")]
impl Opening {
    /// Globals in script units. The same values distinguish translations
    /// when a program reads them, even for equal widths and wall depths.
    fn reveal_globals(host: Option<&Self>) -> [(&'static str, Option<f64>); 5] {
        let r = host.and_then(|o| o.built_in_reveal.as_ref());
        // Disabled openings retain their last settings. The script sees the
        // dimensions of the active jambs, including when it reads them
        // without checking the switch. Unknown settings stay unknown.
        let depth = |mm: fn(&BuiltInReveal) -> f64| r.map(|x| if x.enabled { mm(x) / 1000. } else { 0. });
        [
            ("wido_reveal_on", r.map(|x| f64::from(u8::from(x.enabled)))),
            ("wido_head_depth", depth(|x| x.head_mm)),
            ("wido_thres_depth", depth(|x| x.sill_mm)),
            ("wido_left_jamb", depth(|x| x.left_mm)),
            ("wido_right_jamb", depth(|x| x.right_mm)),
        ]
    }
}

#[cfg(feature = "archicad")]
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum OpeningKind {
    Door,
    Window,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Part {
    pub version: u16,
    pub signature: String,
    pub guid: String,
    pub revision: String,
    pub placeable: bool,
    pub sections: Vec<String>,
    pub parameters: Option<u32>,
    pub sizes_mm: BTreeMap<String, f64>,
    pub dependencies: Vec<Dependency>,
    pub warnings: Vec<String>,
    #[serde(skip)]
    #[cfg(feature = "archicad")]
    scripts: BTreeMap<String, (u64, usize)>,
    #[serde(skip)]
    #[cfg(feature = "archicad")]
    params: Option<(u64, usize)>,
    #[serde(skip)]
    #[cfg(feature = "archicad")]
    body_section: Option<(u64, usize)>,
    #[serde(skip)]
    #[cfg(feature = "archicad")]
    drawing_section: Option<(u64, usize)>,
    /// GDLP sub-identifiers are local to the part. GIFF is its preview (zero).
    #[serde(skip)]
    #[cfg(feature = "archicad")]
    pictures: BTreeMap<u32, Option<(u64, usize)>>,
    #[serde(skip)]
    #[cfg(feature = "archicad")]
    opening: Option<Opening>,
}

impl Part {
    fn is_opening(&self) -> bool {
        #[cfg(feature = "archicad")]
        if self.opening.is_some() {
            return true;
        }
        matches!(self.signature.as_str(), "DSYM" | "WSYM")
    }
}

/// A compressed library package owns one shared buffer. A project already
/// owns the decoded records for the entire lifetime of its placement workers.
#[cfg(feature = "archicad")]
#[derive(Debug, Clone)]
enum Embedded<'a> {
    Package(std::sync::Arc<[u8]>),
    Project(&'a [u8]),
}

#[cfg(feature = "archicad")]
impl AsRef<[u8]> for Embedded<'_> {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Package(data) => data,
            Self::Project(data) => data,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Entry<'a> {
    #[serde(skip)]
    source: PathBuf,
    #[serde(skip)]
    #[cfg(feature = "archicad")]
    embedded: Option<Embedded<'a>>,
    #[serde(skip)]
    #[cfg(not(feature = "archicad"))]
    _project: std::marker::PhantomData<&'a [u8]>,
    pub path: String,
    pub offset: u64,
    pub length: u64,
    #[serde(flatten)]
    pub part: Option<Part>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct Catalog<'a> {
    #[cfg(feature = "archicad")]
    #[serde(skip)]
    model_options: BTreeMap<&'static str, BTreeMap<String, placed::ModelOptions>>,
    #[cfg(feature = "archicad")]
    #[serde(skip)]
    model_fields: placed::ModelFields,
    #[cfg(feature = "archicad")]
    #[serde(skip)]
    picture_sources: BTreeSet<PathBuf>,
    #[cfg(feature = "archicad")]
    #[serde(skip)]
    trace_pictures: bool,
    /// View scale denominator for scripts which explicitly depend on the view.
    #[serde(skip)]
    pub drawing_scale: Option<std::num::NonZeroU32>,
    #[serde(skip)]
    native: BTreeMap<String, serde_json::Value>,
    /// Exact identities from the open project, including conflicting copies that
    /// must not be silently replaced by an installed library.
    #[cfg(feature = "archicad")]
    #[serde(skip)]
    project: BTreeSet<(String, String)>,
    /// A filtered scan retains the complete dependency index. Only the
    /// requested parts need their dimensions before conversion.
    #[serde(skip)]
    selection: Option<BTreeSet<String>>,
    #[serde(skip)]
    materials: BTreeMap<String, serde_json::Value>,
    /// A packaging pass can keep two incompatible source palettes apart.
    /// An ordinary import into a single project must still reject conflicts.
    #[serde(skip)]
    palettes: Option<BTreeMap<String, serde_json::Value>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub packages: BTreeMap<String, serde_json::Value>,
    pub entries: Vec<Entry<'a>>,
    pub resources: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct Summary {
    pub objects: usize,
    pub placeable: usize,
    pub dependencies: usize,
    pub linked: usize,
    pub exact_revisions: usize,
    pub ambiguous: BTreeMap<String, usize>,
    pub revision_mismatches: BTreeMap<String, usize>,
    pub unresolved: BTreeMap<String, usize>,
    pub placeable_with_macros: usize,
    pub resources: usize,
    pub failed: usize,
    pub warnings: usize,
    pub parameter_tables: usize,
    pub versions: BTreeMap<u16, usize>,
    pub signatures: BTreeMap<String, usize>,
    pub sections: BTreeMap<String, usize>,
    pub problems: BTreeMap<String, usize>,
}

impl Catalog<'_> {
    /// A scale applies to a whole selection. Role and dimensions apply only
    /// to one free-standing script, never to its library of macros.
    pub fn configure(&mut self, settings: &serde_json::Value) -> Result<()> {
        if settings.is_null() {
            return Ok(());
        }
        let options = settings.as_object().ok_or("expected an import settings object")?;
        if let Some(key) = options.keys().find(|k| !matches!(k.as_str(), "scale" | "role" | "sizes_mm")) {
            return Err(format!("unknown import setting {key}"));
        }
        let scale = options
            .get("scale")
            .map(|v| {
                v.as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .and_then(std::num::NonZeroU32::new)
                    .ok_or("expected a positive scale denominator")
            })
            .transpose()?;
        if options.contains_key("role") || options.contains_key("sizes_mm") {
            let mut candidates = self.entries.iter_mut().filter_map(|e| e.part.as_mut()).filter(|p| p.signature == "GDL");
            let part = candidates.next().ok_or("role and sizes_mm need one GDL source")?;
            if candidates.next().is_some() {
                return Err("select only one GDL script when supplying role or sizes_mm".into());
            }
            let role = match options.get("role").map(|s| s.as_str()) {
                Some(Some("2d")) => Some("2DSC"),
                Some(Some("3d")) => Some("3DSC"),
                None => None,
                _ => return Err("expected role 2d or 3d".into()),
            };
            let mut sizes = BTreeMap::new();
            if let Some(values) = options.get("sizes_mm") {
                for (k, v) in values.as_object().ok_or("sizes_mm must be an object")? {
                    if !matches!(k.as_str(), "A" | "B" | "ZZYZX") {
                        return Err(format!("unknown size {k}"));
                    }
                    sizes.insert(k.to_owned(), v.as_f64().filter(|x| x.is_finite() && *x > 0.).ok_or("positive size in mm expected")?);
                }
            }
            part.sizes_mm.extend(sizes);
            if let Some(role) = role {
                part.sections = vec![role.to_owned()];
            }
        }
        self.drawing_scale = scale;
        Ok(())
    }

    pub fn summary(&self) -> Summary {
        let mut result = Summary { objects: self.entries.len(), resources: self.resources, ..Default::default() };
        let mut known = BTreeMap::new();
        let mut versions = BTreeMap::new();
        for p in self.entries.iter().filter_map(|e| e.part.as_ref()).filter(|p| !p.guid.is_empty()) {
            *known.entry(&p.guid).or_insert(0usize) += 1;
            *versions.entry((&p.guid, &p.revision)).or_insert(0usize) += 1;
        }
        for entry in &self.entries {
            if let Some(part) = &entry.part {
                result.placeable += usize::from(part.placeable);
                result.placeable_with_macros += usize::from(part.placeable && !part.dependencies.is_empty());
                result.dependencies += part.dependencies.len();
                for d in &part.dependencies {
                    let Some(&candidates) = known.get(&d.guid) else {
                        *result.unresolved.entry(d.name.clone()).or_default() += 1;
                        continue;
                    };
                    let exact = versions.get(&(&d.guid, &d.revision)).copied().unwrap_or_default();
                    if d.revision.is_empty() && candidates > 1 || !d.revision.is_empty() && exact > 1 {
                        *result.ambiguous.entry(d.name.clone()).or_default() += 1;
                    } else if !d.revision.is_empty() && exact == 0 {
                        *result.revision_mismatches.entry(d.name.clone()).or_default() += 1;
                    } else {
                        result.linked += 1;
                        result.exact_revisions += usize::from(!d.revision.is_empty());
                    }
                }
                result.warnings += part.warnings.len();
                result.parameter_tables += usize::from(part.parameters.is_some());
                *result.versions.entry(part.version).or_default() += 1;
                *result.signatures.entry(part.signature.clone()).or_default() += 1;
                for tag in &part.sections {
                    *result.sections.entry(tag.clone()).or_default() += 1;
                }
                for issue in &part.warnings {
                    *result.problems.entry(issue.clone()).or_default() += 1;
                }
            }
            if let Some(error) = &entry.error {
                result.failed += 1;
                *result.problems.entry(error.clone()).or_default() += 1;
            }
        }
        result
    }

    /// Keep offsets, never extracted files. A bad object does not hide its siblings.
    #[cfg(feature = "archicad")]
    fn add(&mut self, r: &mut (impl Read + Seek), path: String, offset: u64, length: u64, budget: &mut Budget) -> Result<()> {
        if self.entries.len() >= MAX_ITEMS || path.len() > MAX_PATH {
            return Err("library index limit".into());
        }
        budget.take(path.len())?;
        let (part, error) = match binary::part(r, offset, length, budget, self.selection.as_ref()) {
            Ok(p) => (Some(p), None),
            Err(e) if !budget.exhausted => (None, Some(e)),
            Err(e) => return Err(e),
        };
        self.entries.push(Entry { source: PathBuf::new(), embedded: None, path, offset, length, part, error });
        Ok(())
    }
}

struct Budget {
    bytes: usize,
    refs: usize,
    exhausted: bool,
    items: usize,
}

impl Budget {
    fn take(&mut self, n: usize) -> Result<()> {
        if n > self.bytes || self.refs > MAX_REFS || self.items > MAX_ITEMS {
            self.exhausted = true;
            return Err("library metadata budget exceeded".into());
        }
        self.bytes -= n;
        Ok(())
    }
}

#[cfg(feature = "archicad")]
fn read_at(r: &mut (impl Read + Seek), offset: u64, n: usize) -> Result<Vec<u8>> {
    if n > MAX_INPUT {
        return Err("section too large".into());
    }
    let mut bytes = vec![0; n];
    r.seek(SeekFrom::Start(offset)).and_then(|_| r.read_exact(&mut bytes)).map_err(|e| format!("reading at {offset}: {e}"))?;
    Ok(bytes)
}

#[cfg(feature = "archicad")]
fn array<const N: usize>(data: &[u8], at: usize) -> Result<[u8; N]> {
    data.get(at..).and_then(|s| s.first_chunk()).copied().ok_or_else(|| "truncated data".to_owned())
}

/// A failed archive may already have contributed a prefix of apparently good
/// parts. Discard that prefix before moving on. Materials and manifests are
/// committed only after each reader has finished validating its input.
fn scan_item(
    path: &Path,
    relative: &Path,
    index: &mut Catalog,
    budget: &mut Budget,
    depth: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<()> {
    let first = index.entries.len();
    let resources = index.resources;
    if let Err(message) = scan(path, relative, index, budget, depth, cancelled) {
        if budget.exhausted || cancelled() || message == "cancelled" || first >= MAX_ITEMS || depth > 64 {
            budget.exhausted = true;
            return Err(message);
        }
        let name = relative.to_string_lossy().replace('\\', "/");
        if name.len() > MAX_PATH {
            return Err("library index limit".into());
        }
        budget.take(name.len() + message.len())?;
        index.entries.truncate(first);
        index.resources = resources;
        index.entries.push(Entry { path: name, error: Some(message), ..Default::default() });
    }
    Ok(())
}

fn scan(path: &Path, relative: &Path, index: &mut Catalog, budget: &mut Budget, depth: usize, cancelled: &dyn Fn() -> bool) -> Result<()> {
    if depth > 64 {
        return Err("folder nesting limit".into());
    }
    if cancelled() {
        return Err("cancelled".into());
    }
    budget.items += 1;
    budget.take(0)?;
    let meta = path.symlink_metadata().map_err(|e| e.to_string())?;
    if meta.is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        #[cfg(feature = "archicad")]
        if path.join("package.info").is_file() {
            return libpack::index(path, relative, true, index, budget, cancelled);
        }
        if source::is_hsf(path) {
            return source::index(path, relative, "hsf", index, budget);
        }
        for child in path.read_dir().map_err(|e| e.to_string())? {
            let child = child.map_err(|e| {
                budget.exhausted = true;
                e.to_string()
            })?;
            scan_item(&child.path(), &relative.join(child.file_name()), index, budget, depth + 1, cancelled)?;
        }
        return Ok(());
    }
    if !meta.is_file() {
        return Ok(());
    }
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    let name = relative.to_string_lossy().replace('\\', "/");
    #[cfg(feature = "archicad")]
    if matches!(extension.as_str(), "lcf" | "libpack") {
        index.picture_sources.insert(path.to_path_buf());
    }
    #[cfg(feature = "archicad")]
    if extension == "libpack" {
        return libpack::index(path, relative, false, index, budget, cancelled);
    }
    if extension == "oaslib" {
        return package::index(path, &name, index, budget, cancelled);
    }
    if extension == "oas" || cfg!(feature = "archicad") && matches!(extension.as_str(), "xml" | "gdl") {
        return source::index(path, relative, &extension, index, budget);
    }
    if !cfg!(feature = "archicad") || !matches!(extension.as_str(), "gsm" | "lcf") {
        if depth == 0 {
            if !cfg!(feature = "archicad") {
                return Err("expected OAS, OASLIB or a directory".into());
            }
            return Err("expected GSM, LCF, XML, HSF, GDL, LIBPACK, OAS, OASLIB or a directory".into());
        }
        index.resources += 1;
        return Ok(());
    }
    #[cfg(feature = "archicad")]
    {
        let mut r = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
        let first = index.entries.len();
        match extension.as_str() {
            "gsm" => index.add(&mut r, name, 0, meta.len(), budget),
            _ => container::catalogue(&mut r, 0..meta.len(), if depth == 0 { "" } else { &name }, index, budget, cancelled),
        }?;
        for entry in &mut index.entries[first..] {
            budget.take(path.as_os_str().len())?;
            entry.source = path.to_owned();
        }
    }
    Ok(())
}

pub fn inspect(path: &Path, cancelled: &dyn Fn() -> bool) -> Result<Catalog<'static>> {
    inspect_all(&[path], cancelled)
}

pub fn inspect_all(paths: &[&Path], cancelled: &dyn Fn() -> bool) -> Result<Catalog<'static>> {
    inspect_selected(paths, cancelled, None)
}

fn inspect_selected(paths: &[&Path], cancelled: &dyn Fn() -> bool, selection: Option<BTreeSet<String>>) -> Result<Catalog<'static>> {
    inspect_into(paths, cancelled, Catalog { selection, ..Default::default() })
}

fn inspect_into(paths: &[&Path], cancelled: &dyn Fn() -> bool, catalog: Catalog<'static>) -> Result<Catalog<'static>> {
    let mut budget = Budget { bytes: MAX_INPUT, refs: 0, items: 0, exhausted: false };
    inspect_budgeted(paths, cancelled, catalog, &mut budget)
}

fn inspect_budgeted<'a>(
    paths: &[&Path],
    cancelled: &dyn Fn() -> bool,
    mut catalog: Catalog<'a>,
    budget: &mut Budget,
) -> Result<Catalog<'a>> {
    for (i, path) in paths.iter().enumerate() {
        let distinct;
        let root = if catalog.palettes.is_some() && paths.iter().filter(|p| p.file_name() == path.file_name()).nth(1).is_some() {
            distinct = PathBuf::from((i + 1).to_string()).join(path.file_name().unwrap_or_default());
            distinct.as_path()
        } else if paths.len() == 1 && path.is_dir() && !source::is_hsf(path) {
            Path::new("")
        } else {
            Path::new(path.file_name().unwrap_or_default())
        };
        if paths.len() == 1 {
            scan(path, root, &mut catalog, budget, 0, cancelled)?;
        } else {
            scan_item(path, root, &mut catalog, budget, 0, cancelled)?;
        }
    }
    #[cfg(feature = "archicad")]
    libpack::link(&mut catalog);
    catalog.entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(catalog)
}

/// Common read-only import preview for desktop, command line and MCP.
/// Selection and the final transaction are the project engine's responsibility.
pub fn read_sources(paths: &[PathBuf], settings: &serde_json::Value, cancelled: &dyn Fn() -> bool) -> Result<serde_json::Value> {
    read_catalog(paths, settings, cancelled, None)
}

/// Resolve local surface illustrations only from the same user-selected
/// containers. Binary data stays out of the inspection report.
#[cfg(feature = "archicad")]
pub fn read_pictured_sources(
    paths: &[PathBuf],
    settings: &serde_json::Value,
    cancelled: &dyn Fn() -> bool,
    pictures: &mut BTreeMap<String, Vec<u8>>,
) -> Result<serde_json::Value> {
    read_catalog(paths, settings, cancelled, Some(pictures))
}

fn selected_guids(options: &mut serde_json::Value) -> Result<Option<BTreeSet<String>>> {
    options
        .as_object_mut()
        .and_then(|m| m.remove("guids"))
        .map(|v| {
            let mut ids = BTreeSet::new();
            for id in v.as_array().ok_or("expected an array of GUIDs")? {
                let id = id.as_str().ok_or("expected a GUID string")?;
                if id.len() != 36
                    || !id.bytes().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() })
                {
                    return Err("invalid library GUID");
                }
                ids.insert(id.to_ascii_lowercase());
            }
            Ok(ids)
        })
        .transpose()
        .map_err(String::from)
}

fn read_catalog(
    paths: &[PathBuf],
    settings: &serde_json::Value,
    cancelled: &dyn Fn() -> bool,
    _pictures: Option<&mut BTreeMap<String, Vec<u8>>>,
) -> Result<serde_json::Value> {
    use serde_json::json;
    if paths.is_empty() || paths.len() > 256 {
        return Err("select 1 to 256 source files or folders".into());
    }
    // Restrict conversion, not the index. A placed object may call a macro
    // from any of the selected containers, including one absent from the PLN.
    let mut options = settings.clone();
    let selection = selected_guids(&mut options)?;
    // A list of what may be placed reads no script and no table of parameters, so it holds a library of any size.
    let index = match options.as_object_mut().and_then(|m| m.remove("index")) {
        None => false,
        Some(serde_json::Value::Bool(index)) => index,
        Some(_) => return Err("`index` is true or false".into()),
    };
    if index && selection.is_some() {
        return Err("ask for the index or for chosen GUIDs, not both".into());
    }
    let selection = if index { Some(BTreeSet::new()) } else { selection };
    let mut catalog = inspect_selected(&paths.iter().map(|p| p.as_path()).collect::<Vec<_>>(), cancelled, selection)?;
    #[cfg(feature = "archicad")]
    if let Some(data) = options.as_object_mut().and_then(|m| m.remove("pln_openings")) {
        let inputs: BTreeMap<String, Opening> = serde_json::from_value(data).map_err(|e| format!("invalid opening defaults: {e}"))?;
        for entry in &mut catalog.entries {
            let Some(part) = entry.part.as_mut().filter(|p| p.placeable && !p.guid.is_empty() && !p.revision.is_empty()) else { continue };
            let Some(opening) = inputs.get(&format!("{}/{}", part.guid, part.revision).to_ascii_lowercase()) else { continue };
            if opening.kind.is_none() {
                continue;
            }
            for (name, size) in [("A", opening.width_mm), ("B", opening.height_mm)] {
                if let Some(size) = size.filter(|n| n.is_finite() && *n > 0.) {
                    part.sizes_mm.insert(name.into(), size);
                }
            }
            part.opening = Some(opening.clone());
        }
    }
    catalog.configure(&options)?;
    let mut totals = BTreeMap::new();
    let mut entries = Vec::new();
    for entry in catalog.entries.iter().filter(|_| index) {
        let part = entry.part.as_ref();
        if part.is_some_and(|p| !p.placeable) {
            continue;
        }
        let status = if part.is_some() { "listed" } else { "unsupported" };
        *totals.entry(status).or_insert(0usize) += 1;
        entries.push(json!({"path":entry.path,"status":status,"issues":entry.error.iter().collect::<Vec<_>>(),
            "guid":part.map(|p| &p.guid),"revision":part.map(|p| &p.revision),
            "kind":part.map(|p| &p.signature),"source_version":part.map(|p| p.version)}));
    }
    if !index {
        #[cfg(feature = "archicad")]
        {
            catalog.trace_pictures = _pictures.is_some();
        }
        entries = preview::parts(&catalog, cancelled, &mut totals)?;
        #[cfg(feature = "archicad")]
        if catalog.trace_pictures
            && let Some(pictures) = _pictures
        {
            let sources = Vec::from_iter(catalog.picture_sources.iter().cloned());
            *pictures = container::tile_pictures(&catalog, &sources, entries.iter().filter_map(|row| row.get("features")), cancelled)?;
        }
    }
    let mut report = json!({"summary":catalog.summary(),"totals":totals});
    if !catalog.materials.is_empty() {
        report["materials"] = serde_json::to_value(catalog.materials).map_err(|e| e.to_string())?;
    }
    if !catalog.packages.is_empty() {
        report["packages"] = serde_json::to_value(catalog.packages).map_err(|e| e.to_string())?;
    }
    report["entries"] = serde_json::Value::Array(entries);
    Ok(report)
}
